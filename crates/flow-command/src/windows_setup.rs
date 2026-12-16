//! Self-extracting Windows `Setup.exe`.
//!
//! The file is a PE host (the setup program, with the app's icon already
//! written by [`crate::pe_icon`]) and a trailer appended after it. The
//! trailer holds a zstd-compressed tar of the app, a JSON setup manifest,
//! the SHA-256 of those two, an optional Ed25519 signature, and a
//! fixed-size footer. The footer sits at EOF, so the host finds the
//! payload with one seek and does not parse the PE to do it.
//!
//! Inno Setup remains the packager when `installer.desktop.windows.format`
//! is omitted or `"inno"`.

use std::io::{Cursor, Read as _};

use anyhow::{Context as _, bail, ensure};
use ed25519_dalek::{Signature, Signer as _, SigningKey, Verifier as _, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::installer::{InstallerConfig, windows_user_data_dirs};

/// Footer magic, 8 bytes, at the end of `Setup.exe`.
const MAGIC: &[u8; 8] = b"FLOWSTP1";
/// This trailer's version.
const VERSION: u32 = 1;
/// The footer is this many bytes, always.
const FOOTER_LEN: usize = 160;
/// Bit 0 of the footer flags: an Ed25519 signature covers the digest.
const FLAG_SIGNED: u32 = 1;
/// Domain separator for the signature, so it is not a signature of anything else.
const SIGN_CONTEXT: &[u8] = b"flow.setup.exe.v1";
/// `ceiling: 512 MiB uncompressed payload, revisit: a real app larger than that.`
const MAX_PAYLOAD: u64 = 512 * 1024 * 1024;

/// The built-in setup screen. An app replaces it with
/// `installer.desktop.windows.entry`.
pub(crate) const DEFAULT_SETUP_TSX: &str = r#"// Built-in Flow setup. The app replaces this file with
// installer.desktop.windows.entry.
export const actions = ["install", "repair", "uninstallKeepData", "uninstallClean"] as const;

export default function FlowSetup() {
  return null;
}
"#;

/// What [`build_setup_exe`] appends to the host.
pub(crate) struct SetupParts<'a> {
    /// The PE host, before the icon is embedded.
    pub(crate) host: &'a [u8],
    /// The app's `.ico`. Embedded before the trailer.
    pub(crate) ico: Option<&'a [u8]>,
    /// Archive members: a relative path and its bytes.
    pub(crate) files: &'a [(String, Vec<u8>)],
    /// The setup manifest. `default_install_dir` is filled while building.
    pub(crate) manifest: &'a SetupManifest,
    /// Signs the payload digest. Absent: the trailer carries only SHA-256.
    pub(crate) key: Option<&'a SigningKey>,
}

/// The JSON stored in the trailer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupManifest {
    /// Trailer manifest version. `1`.
    pub(crate) format: u32,
    /// The app id.
    pub(crate) id: String,
    /// The display name.
    pub(crate) name: String,
    /// The app version.
    pub(crate) version: String,
    /// `"user"` or `"machine"`.
    pub(crate) default_scope: String,
    /// The setup may offer a per-machine install.
    pub(crate) allow_machine_scope: bool,
    /// Shortcuts to create.
    pub(crate) shortcuts: SetupShortcuts,
    /// Command-line registration.
    pub(crate) cli: SetupCli,
    /// Programs beside the app.
    pub(crate) companions: Vec<SetupCompanion>,
    /// Commands the plan records. The plan does not run them.
    pub(crate) hooks: SetupHooks,
    /// Windows data directories, still containing `%APPDATA%` and the like.
    pub(crate) user_data_dirs: Vec<String>,
    /// The app executable's file name inside the install directory.
    pub(crate) exe: String,
    /// `"default"`, or the app's `installer.desktop.windows.entry`.
    pub(crate) ui: String,
    /// The per-user install directory with environment strings still in it.
    /// [`build_setup_exe`] writes this.
    #[serde(default)]
    pub(crate) default_install_dir: String,
}

/// Shortcut flags in the trailer manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupShortcuts {
    /// A Start menu `.lnk`.
    pub(crate) start_menu: bool,
    /// A desktop `.lnk`.
    pub(crate) desktop: bool,
}

/// CLI registration in the trailer manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupCli {
    /// The command name, when the app has one.
    pub(crate) name: Option<String>,
    /// Add the install directory to the user `PATH`.
    pub(crate) register_path: bool,
    /// Shells that receive a completion script.
    pub(crate) completions: Vec<String>,
}

/// A companion recorded in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupCompanion {
    /// Its name.
    pub(crate) name: String,
    /// Its path inside the payload archive.
    pub(crate) bin: String,
    /// Register a per-user Windows background task.
    pub(crate) windows_background_task: bool,
}

/// Hook command lines.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SetupHooks {
    /// After install or repair.
    pub(crate) post_install: Option<String>,
    /// Before a native update.
    pub(crate) pre_update: Option<String>,
    /// Before uninstall.
    pub(crate) pre_uninstall: Option<String>,
}

/// A verified payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenedSetup {
    /// The PE host, icon included, trailer excluded.
    pub(crate) host: Vec<u8>,
    /// Archive members, paths as they were packed.
    pub(crate) files: Vec<(String, Vec<u8>)>,
    /// The manifest.
    pub(crate) manifest: SetupManifest,
    /// The signature checked.
    pub(crate) signed: bool,
}

/// What the setup is about to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupAction {
    /// Copy the app into place.
    Install,
    /// Copy the app again. Data directories stay.
    Repair,
    /// Remove the app, its shortcuts, and its `PATH` entry. Data stays.
    UninstallKeepData,
    /// [`Self::UninstallKeepData`], then the data directories too.
    UninstallClean,
}

/// The directories a per-user plan substitutes for environment variables.
#[derive(Debug, Clone)]
pub(crate) struct UserLayout {
    /// `%LOCALAPPDATA%`.
    pub(crate) local_app_data: String,
    /// `%APPDATA%`.
    pub(crate) roaming_app_data: String,
    /// `%USERPROFILE%`.
    pub(crate) profile: String,
    /// `%ProgramFiles%`.
    pub(crate) program_files: String,
}

impl UserLayout {
    fn templates() -> Self {
        Self {
            local_app_data: "%LOCALAPPDATA%".to_owned(),
            roaming_app_data: "%APPDATA%".to_owned(),
            profile: "%USERPROFILE%".to_owned(),
            program_files: "%ProgramFiles%".to_owned(),
        }
    }
}

/// One step of an install, repair, or uninstall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Planned {
    /// Write a payload file.
    Write { path: String },
    /// Delete a file or a directory tree.
    Remove { path: String },
    /// Leave this data directory alone.
    Preserve { path: String },
    /// Write a `.lnk` whose target is the app.
    Shortcut { path: String, target: String },
    /// Add `dir` to the user `PATH` if it is not already there.
    PathAdd { dir: String },
    /// Remove `dir` from the user `PATH`.
    PathRemove { dir: String },
    /// Create or replace the uninstall registration.
    UninstallKey { key: String },
    /// Delete the uninstall registration.
    RemoveUninstallKey { key: String },
    /// A hook command. Recorded, not executed.
    Hook { when: String, command: String },
    /// A companion binary. Its background task is recorded, not registered.
    /// `ceiling: Windows background task registration, revisit: a task scheduler API.`
    Companion { name: String, path: String },
}

/// The result of [`plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallPlan {
    /// `"user"` or `"machine"`.
    pub(crate) scope: String,
    /// Where the app executable is installed.
    pub(crate) install_dir: String,
    /// Display name for the uninstall key.
    pub(crate) display_name: String,
    /// Display version for the uninstall key.
    pub(crate) version: String,
    /// Steps, in order.
    pub(crate) steps: Vec<Planned>,
}

/// The setup manifest an app asks for. Shortcut flags default to on when
/// `installer.desktop.windows.shortcuts` is omitted.
pub(crate) fn manifest_for(
    name: &str,
    id: &str,
    version: &str,
    exe: &str,
    ui: &str,
    installer: Option<&InstallerConfig>,
) -> SetupManifest {
    let windows = installer.and_then(|installer| installer.desktop.windows.as_ref());
    let shortcuts = windows.and_then(|windows| windows.shortcuts.as_ref());
    let cli = installer.and_then(|installer| installer.desktop.cli.as_ref());
    let hooks = installer.and_then(|installer| installer.desktop.hooks.as_ref());
    let companions = installer
        .map(|installer| {
            installer
                .desktop
                .companions
                .iter()
                .map(|companion| SetupCompanion {
                    name: companion.name.clone(),
                    bin: companion.bin.replace('\\', "/"),
                    windows_background_task: companion.service.windows_background_task,
                })
                .collect()
        })
        .unwrap_or_default();
    SetupManifest {
        format: VERSION,
        id: id.to_owned(),
        name: name.to_owned(),
        version: version.to_owned(),
        default_scope: windows
            .and_then(|windows| windows.default_scope.clone())
            .unwrap_or_else(|| "user".to_owned()),
        allow_machine_scope: windows.is_some_and(|windows| windows.allow_machine_scope),
        shortcuts: SetupShortcuts {
            start_menu: shortcuts.is_none_or(|shortcuts| shortcuts.start_menu),
            desktop: shortcuts.is_none_or(|shortcuts| shortcuts.desktop),
        },
        cli: SetupCli {
            name: cli.and_then(|cli| cli.name.clone()),
            register_path: cli.is_some_and(|cli| cli.register_path),
            completions: cli.map(|cli| cli.completions.clone()).unwrap_or_default(),
        },
        companions,
        hooks: SetupHooks {
            post_install: hooks.and_then(|hooks| hooks.post_install.clone()),
            pre_update: hooks.and_then(|hooks| hooks.pre_update.clone()),
            pre_uninstall: hooks.and_then(|hooks| hooks.pre_uninstall.clone()),
        },
        user_data_dirs: installer.map(windows_user_data_dirs).unwrap_or_default(),
        exe: exe.to_owned(),
        ui: ui.to_owned(),
        default_install_dir: String::new(),
    }
}

/// The archive member for the setup screen, and the manifest's `ui` value.
pub(crate) fn setup_ui(
    app_dir: &std::path::Path,
    entry: Option<&str>,
) -> anyhow::Result<(String, Vec<u8>, String)> {
    match entry {
        None => Ok((
            "flow/setup/default.tsx".to_owned(),
            DEFAULT_SETUP_TSX.as_bytes().to_vec(),
            "default".to_owned(),
        )),
        Some(entry) => {
            crate::installer::check_windows_entry(entry)?;
            let path = app_dir.join(entry.replace('\\', "/"));
            let bytes = std::fs::read(&path)
                .with_context(|| format!("read installer entry {}", path.display()))?;
            let name = std::path::Path::new(entry)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("entry.tsx");
            Ok((
                format!("flow/setup/{name}"),
                bytes,
                entry.replace('\\', "/"),
            ))
        }
    }
}

/// Embeds `ico` (when present) and appends a trailer. The returned bytes
/// start with the icon-bearing PE.
pub(crate) fn build_setup_exe(parts: &SetupParts<'_>) -> anyhow::Result<Vec<u8>> {
    ensure!(
        parts.host.starts_with(b"MZ"),
        "Setup.exe host is not a Windows executable"
    );
    let host = match parts.ico {
        Some(ico) => crate::pe_icon::embed_ico_in_pe(parts.host, ico)
            .context("embed the app icon in Setup.exe")?,
        None => parts.host.to_vec(),
    };
    let mut manifest = parts.manifest.clone();
    let names: Vec<String> = parts.files.iter().map(|(name, _)| name.clone()).collect();
    let preview = plan(
        &manifest,
        SetupAction::Install,
        &UserLayout::templates(),
        &names,
        None,
    )?;
    let path = apply_path("%PATH%", &preview.steps);
    if manifest.cli.register_path {
        ensure!(
            path.split(';').any(|entry| entry == preview.install_dir),
            "PATH registration dropped the install directory"
        );
    }
    manifest.default_install_dir = preview.install_dir;
    let payload = pack_files(parts.files)?;
    let manifest_bytes = serde_json::to_vec(&manifest)?;
    let digest = digest_of(&payload, &manifest_bytes);
    let (flags, signature, public) = match parts.key {
        Some(key) => (
            FLAG_SIGNED,
            key.sign(&sign_message(&digest)).to_bytes(),
            key.verifying_key().to_bytes(),
        ),
        None => (0, [0u8; 64], [0u8; 32]),
    };
    let mut out = host;
    out.extend_from_slice(&payload);
    out.extend_from_slice(&manifest_bytes);
    out.extend_from_slice(&footer(
        flags,
        payload.len() as u64,
        manifest_bytes.len() as u64,
        &digest,
        &signature,
        &public,
    ));
    let opened = open_setup(&out).context("the trailer did not survive the icon")?;
    ensure!(
        opened.host.len() + payload.len() + manifest_bytes.len() + FOOTER_LEN == out.len(),
        "Setup.exe trailer lengths do not add up"
    );
    Ok(out)
}

/// Reads the trailer at EOF, checks SHA-256 and the signature, and unpacks
/// the archive.
pub(crate) fn open_setup(bytes: &[u8]) -> anyhow::Result<OpenedSetup> {
    ensure!(
        bytes.len() >= FOOTER_LEN + 2,
        "Setup.exe is too small to carry a payload"
    );
    let footer = &bytes[bytes.len() - FOOTER_LEN..];
    ensure!(
        &footer[..8] == MAGIC.as_slice(),
        "Setup.exe has no payload footer (expected FLOWSTP1 at EOF)"
    );
    let version = u32::from_le_bytes(footer[8..12].try_into().unwrap());
    ensure!(
        version == VERSION,
        "unsupported Setup.exe payload version {version}"
    );
    let flags = u32::from_le_bytes(footer[12..16].try_into().unwrap());
    let payload_len = u64::from_le_bytes(footer[16..24].try_into().unwrap());
    let manifest_len = u64::from_le_bytes(footer[24..32].try_into().unwrap());
    let stored = &footer[32..64];
    let signature = &footer[64..128];
    let public = &footer[128..160];
    let body = payload_len
        .checked_add(manifest_len)
        .context("Setup.exe payload size overflows")?;
    ensure!(
        body <= MAX_PAYLOAD,
        "Setup.exe payload is larger than {MAX_PAYLOAD} bytes"
    );
    let body = usize::try_from(body).context("Setup.exe payload does not fit this process")?;
    ensure!(
        bytes.len() >= FOOTER_LEN + body,
        "Setup.exe payload lengths point outside the file"
    );
    let start = bytes.len() - FOOTER_LEN - body;
    let payload_len = usize::try_from(payload_len).unwrap();
    let payload = &bytes[start..start + payload_len];
    let manifest_bytes = &bytes[start + payload_len..start + body];
    let digest = digest_of(payload, manifest_bytes);
    if stored != digest.as_slice() {
        bail!("Setup.exe payload failed SHA-256 verification");
    }
    let signed = flags & FLAG_SIGNED != 0;
    if signed {
        let key_bytes: [u8; 32] = public
            .try_into()
            .context("Setup.exe public key is not 32 bytes")?;
        let key = VerifyingKey::from_bytes(&key_bytes)
            .map_err(|e| anyhow::anyhow!("Setup.exe public key is not Ed25519: {e}"))?;
        let sig = Signature::from_slice(signature)
            .map_err(|_| anyhow::anyhow!("Setup.exe signature is not 64 bytes"))?;
        key.verify_strict(&sign_message(&digest), &sig)
            .map_err(|_| anyhow::anyhow!("Setup.exe payload failed Ed25519 verification"))?;
    } else {
        ensure!(
            signature.iter().all(|b| *b == 0) && public.iter().all(|b| *b == 0),
            "Setup.exe is unsigned but its signature bytes are not empty"
        );
    }
    let manifest: SetupManifest =
        serde_json::from_slice(manifest_bytes).context("Setup.exe manifest is not JSON")?;
    ensure!(
        manifest.format == VERSION,
        "unsupported Setup.exe manifest version {}",
        manifest.format
    );
    let files = unpack_files(payload)?;
    Ok(OpenedSetup {
        host: bytes[..start].to_vec(),
        files,
        manifest,
        signed,
    })
}

/// Install, repair, or uninstall steps for `scope` (`None`: the manifest's
/// default). Paths use backslashes. Machine scope is refused unless the
/// manifest allows it.
pub(crate) fn plan(
    manifest: &SetupManifest,
    action: SetupAction,
    layout: &UserLayout,
    files: &[String],
    scope: Option<&str>,
) -> anyhow::Result<InstallPlan> {
    let scope = scope.unwrap_or(manifest.default_scope.as_str());
    match scope {
        "user" => {}
        "machine" if manifest.allow_machine_scope => {}
        "machine" => {
            bail!("machine scope is not allowed (installer.desktop.windows.allowMachineScope)")
        }
        other => bail!("installer scope: expected \"user\" or \"machine\", got {other:?}"),
    }
    let stem = install_dir_name(&manifest.name);
    let install_dir = if scope == "user" {
        format!("{}\\Programs\\{stem}", layout.local_app_data)
    } else {
        format!("{}\\{stem}", layout.program_files)
    };
    let exe = format!("{install_dir}\\{}", manifest.exe);
    let uninstall_key = format!(
        "{}\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
        if scope == "user" { "HKCU" } else { "HKLM" },
        manifest.id
    );
    let data_dirs: Vec<String> = manifest
        .user_data_dirs
        .iter()
        .map(|dir| expand_data_dir(dir, layout))
        .collect();
    let mut steps = Vec::new();
    let removing = matches!(
        action,
        SetupAction::UninstallKeepData | SetupAction::UninstallClean
    );
    if removing {
        if let Some(command) = &manifest.hooks.pre_uninstall {
            steps.push(Planned::Hook {
                when: "preUninstall".to_owned(),
                command: command.clone(),
            });
        }
        steps.push(Planned::Remove {
            path: install_dir.clone(),
        });
        for companion in &manifest.companions {
            steps.push(Planned::Remove {
                path: format!("{install_dir}\\{}", companion.bin.replace('/', "\\")),
            });
        }
        if manifest.shortcuts.start_menu {
            steps.push(Planned::Remove {
                path: shortcut_path(layout, scope, &stem, false),
            });
        }
        if manifest.shortcuts.desktop {
            steps.push(Planned::Remove {
                path: shortcut_path(layout, scope, &stem, true),
            });
        }
        if manifest.cli.register_path {
            steps.push(Planned::PathRemove {
                dir: install_dir.clone(),
            });
        }
        steps.push(Planned::RemoveUninstallKey { key: uninstall_key });
        for dir in &data_dirs {
            if action == SetupAction::UninstallClean {
                steps.push(Planned::Remove { path: dir.clone() });
            } else {
                steps.push(Planned::Preserve { path: dir.clone() });
            }
        }
    } else {
        for file in files {
            let relative = file.replace('/', "\\");
            steps.push(Planned::Write {
                path: format!("{install_dir}\\{relative}"),
            });
        }
        if manifest.shortcuts.start_menu {
            steps.push(Planned::Shortcut {
                path: shortcut_path(layout, scope, &stem, false),
                target: exe.clone(),
            });
        }
        if manifest.shortcuts.desktop {
            steps.push(Planned::Shortcut {
                path: shortcut_path(layout, scope, &stem, true),
                target: exe.clone(),
            });
        }
        if manifest.cli.register_path {
            steps.push(Planned::PathAdd {
                dir: install_dir.clone(),
            });
        }
        steps.push(Planned::UninstallKey { key: uninstall_key });
        for companion in &manifest.companions {
            steps.push(Planned::Companion {
                name: companion.name.clone(),
                path: format!("{install_dir}\\{}", companion.bin.replace('/', "\\")),
            });
        }
        for dir in &data_dirs {
            steps.push(Planned::Preserve { path: dir.clone() });
        }
        if let Some(command) = &manifest.hooks.post_install {
            steps.push(Planned::Hook {
                when: "postInstall".to_owned(),
                command: command.clone(),
            });
        }
    }
    // Building a shortcut here keeps the `.lnk` writer on the install path.
    if !removing && (manifest.shortcuts.start_menu || manifest.shortcuts.desktop) {
        let _ = encode_lnk(&exe)?;
    }
    Ok(InstallPlan {
        scope: scope.to_owned(),
        install_dir,
        display_name: manifest.name.clone(),
        version: manifest.version.clone(),
        steps,
    })
}

/// `path` with every `PathAdd` and `PathRemove` in `steps` applied, in order.
/// Adding a directory that is already present (ASCII case aside) changes
/// nothing. Removing one that is absent changes nothing.
pub(crate) fn apply_path(path: &str, steps: &[Planned]) -> String {
    let mut path = path.to_owned();
    for step in steps {
        match step {
            Planned::PathAdd { dir } => path = add_path_entry(&path, dir),
            Planned::PathRemove { dir } => path = remove_path_entry(&path, dir),
            _ => {}
        }
    }
    path
}

fn add_path_entry(path: &str, dir: &str) -> String {
    if split_path(path).iter().any(|entry| same_dir(entry, dir)) {
        return path.to_owned();
    }
    if path.is_empty() {
        dir.to_owned()
    } else {
        format!("{path};{dir}")
    }
}

fn remove_path_entry(path: &str, dir: &str) -> String {
    split_path(path)
        .into_iter()
        .filter(|entry| !same_dir(entry, dir))
        .collect::<Vec<_>>()
        .join(";")
}

fn split_path(path: &str) -> Vec<&str> {
    path.split(';').filter(|entry| !entry.is_empty()).collect()
}

fn same_dir(a: &str, b: &str) -> bool {
    a.replace('/', "\\")
        .eq_ignore_ascii_case(&b.replace('/', "\\"))
}

fn shortcut_path(layout: &UserLayout, scope: &str, stem: &str, desktop: bool) -> String {
    if desktop {
        return format!("{}\\Desktop\\{stem}.lnk", layout.profile);
    }
    let programs = if scope == "user" {
        format!(
            "{}\\Microsoft\\Windows\\Start Menu\\Programs",
            layout.roaming_app_data
        )
    } else {
        format!(
            "{}\\Microsoft\\Windows\\Start Menu\\Programs",
            layout.program_files
        )
    };
    format!("{programs}\\{stem}.lnk")
}

fn expand_data_dir(raw: &str, layout: &UserLayout) -> String {
    let mut path = raw.replace('/', "\\");
    path = path.replace("%LOCALAPPDATA%", &layout.local_app_data);
    path = path.replace("%APPDATA%", &layout.roaming_app_data);
    path = path.replace("%USERPROFILE%", &layout.profile);
    if let Some(rest) = path.strip_prefix("~\\") {
        path = format!("{}\\{rest}", layout.profile);
    } else if path == "~" {
        path = layout.profile.clone();
    }
    path
}

/// `name` without the characters Windows refuses in a directory name.
fn install_dir_name(name: &str) -> String {
    let stem: String = name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let stem = stem.trim_end_matches(['.', ' ']).trim_start();
    if stem.is_empty() {
        "App".to_owned()
    } else {
        stem.to_owned()
    }
}

fn pack_files(files: &[(String, Vec<u8>)]) -> anyhow::Result<Vec<u8>> {
    let mut ordered: Vec<&(String, Vec<u8>)> = files.iter().collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut seen = std::collections::BTreeSet::new();
    let mut raw = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut raw);
        for (name, bytes) in ordered {
            let name = name.replace('\\', "/");
            ensure!(
                !name.is_empty()
                    && !name.starts_with('/')
                    && !name.split('/').any(|part| part.is_empty() || part == ".."),
                "payload path {name:?} leaves the archive"
            );
            ensure!(
                seen.insert(name.clone()),
                "payload path {name:?} is repeated"
            );
            let mut header = tar::Header::new_gnu();
            header.set_path(&name)?;
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append(&header, &bytes[..])?;
        }
        builder.finish()?;
    }
    zstd::stream::encode_all(Cursor::new(raw), 3).context("compress the setup payload")
}

fn unpack_files(payload: &[u8]) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let raw =
        zstd::stream::decode_all(Cursor::new(payload)).context("decompress the setup payload")?;
    ensure!(
        raw.len() as u64 <= MAX_PAYLOAD,
        "Setup.exe payload expands past {MAX_PAYLOAD} bytes"
    );
    let mut archive = tar::Archive::new(Cursor::new(raw));
    let mut files = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry
            .path()
            .context("a setup payload path is not Unicode")?
            .into_owned();
        let name = path.to_string_lossy().replace('\\', "/");
        ensure!(
            !name.is_empty()
                && !name.starts_with('/')
                && !name.split('/').any(|part| part.is_empty() || part == ".."),
            "payload path {name:?} leaves the archive"
        );
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        files.push((name, bytes));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn digest_of(payload: &[u8], manifest: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(payload);
    hasher.update(manifest);
    hasher.finalize().into()
}

fn sign_message(digest: &[u8; 32]) -> Vec<u8> {
    let mut message = Vec::with_capacity(SIGN_CONTEXT.len() + 1 + 32);
    message.extend_from_slice(SIGN_CONTEXT);
    message.push(0);
    message.extend_from_slice(digest);
    message
}

fn footer(
    flags: u32,
    payload_len: u64,
    manifest_len: u64,
    digest: &[u8; 32],
    signature: &[u8; 64],
    public: &[u8; 32],
) -> [u8; FOOTER_LEN] {
    let mut out = [0u8; FOOTER_LEN];
    out[..8].copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&VERSION.to_le_bytes());
    out[12..16].copy_from_slice(&flags.to_le_bytes());
    out[16..24].copy_from_slice(&payload_len.to_le_bytes());
    out[24..32].copy_from_slice(&manifest_len.to_le_bytes());
    out[32..64].copy_from_slice(digest);
    out[64..128].copy_from_slice(signature);
    out[128..160].copy_from_slice(public);
    out
}

/// A `.lnk` whose target is `target`. The local path is stored twice: once
/// as the link-info path and once as UTF-16 in the environment-variable
/// extra block, which is where a non-ASCII name survives.
fn encode_lnk(target: &str) -> anyhow::Result<Vec<u8>> {
    let target = target.replace('/', "\\");
    let units: Vec<u16> = target.encode_utf16().collect();
    ensure!(
        units.len() < 260,
        "shortcut target is longer than 259 characters"
    );
    let mut out = Vec::with_capacity(76 + target.len() + 8 + 788);
    out.extend_from_slice(&0x4Cu32.to_le_bytes());
    out.extend_from_slice(&[
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ]);
    // HasLinkInfo | IsUnicode | HasExpString.
    out.extend_from_slice(&(0x0000_0002u32 | 0x0000_0080 | 0x0000_0200).to_le_bytes());
    out.extend_from_slice(&0x80u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 12]);
    debug_assert_eq!(out.len(), 76);

    let ansi = target.replace(|c: char| !c.is_ascii(), "_");
    let path = ansi.as_bytes();
    let volume_size = 20u32;
    let local_off = 28 + volume_size;
    let suffix_off = local_off + path.len() as u32 + 1;
    let info_size = suffix_off + 1;
    out.extend_from_slice(&info_size.to_le_bytes());
    out.extend_from_slice(&0x1Cu32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&28u32.to_le_bytes());
    out.extend_from_slice(&local_off.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&suffix_off.to_le_bytes());
    out.extend_from_slice(&volume_size.to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(path);
    out.push(0);
    out.push(0);

    let block_size = 4 + 4 + 260 + 260 * 2;
    out.extend_from_slice(&(block_size as u32).to_le_bytes());
    out.extend_from_slice(&0xA000_0001u32.to_le_bytes());
    let mut ansi_buf = [0u8; 260];
    ansi_buf[..path.len()].copy_from_slice(path);
    out.extend_from_slice(&ansi_buf);
    let mut uni = [0u16; 260];
    uni[..units.len()].copy_from_slice(&units);
    for unit in uni {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    Ok(out)
}

/// Writes the per-user uninstall key, the user `PATH`, and the `.lnk`
/// files in `plan`. Machine scope is refused: it needs elevation, and the
/// default install does not.
///
/// `ceiling: called by the Setup.exe host when it runs, revisit: that host process.`
#[cfg(windows)]
#[allow(dead_code)]
pub(crate) fn commit_user_registration(plan: &InstallPlan) -> anyhow::Result<()> {
    ensure!(
        plan.scope == "user",
        "machine scope is not applied by the per-user setup helper"
    );
    for step in &plan.steps {
        match step {
            Planned::Shortcut { path, target } => {
                if let Some(parent) = std::path::Path::new(path).parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(path, encode_lnk(target)?)?;
            }
            Planned::UninstallKey { key } => write_hkcu_values(
                key.trim_start_matches("HKCU\\"),
                &[
                    ("DisplayName", plan.display_name.as_str()),
                    ("DisplayVersion", plan.version.as_str()),
                    ("InstallLocation", plan.install_dir.as_str()),
                ],
            )?,
            Planned::RemoveUninstallKey { key } => {
                delete_hkcu_tree(key.trim_start_matches("HKCU\\"))?
            }
            Planned::PathAdd { .. } | Planned::PathRemove { .. } => {}
            _ => {}
        }
    }
    if plan
        .steps
        .iter()
        .any(|step| matches!(step, Planned::PathAdd { .. } | Planned::PathRemove { .. }))
    {
        let current = read_hkcu_string("Environment", "Path")?.unwrap_or_default();
        let next = apply_path(&current, &plan.steps);
        write_hkcu_expand("Environment", "Path", &next)?;
    }
    Ok(())
}

#[cfg(windows)]
#[allow(dead_code)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[cfg(windows)]
#[allow(dead_code)]
fn write_hkcu_values(subkey: &str, values: &[(&str, &str)]) -> anyhow::Result<()> {
    for (name, value) in values {
        write_hkcu_string(subkey, name, value)?;
    }
    Ok(())
}

#[cfg(windows)]
#[allow(dead_code)]
fn write_hkcu_string(subkey: &str, name: &str, value: &str) -> anyhow::Result<()> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let subkey_w = wide(subkey);
    let name_w = wide(name);
    let data = wide(value);
    // SAFETY: the wide strings are NUL-terminated and `data` lives for the call.
    let code = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            name_w.as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    ensure!(code == 0, "writing HKCU\\{subkey} {name} failed ({code})");
    Ok(())
}

#[cfg(windows)]
#[allow(dead_code)]
fn write_hkcu_expand(subkey: &str, name: &str, value: &str) -> anyhow::Result<()> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_EXPAND_SZ, RegSetKeyValueW};
    let subkey = wide(subkey);
    let name = wide(name);
    let data = wide(value);
    // SAFETY: the wide strings are NUL-terminated and `data` lives for the call.
    let code = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            REG_EXPAND_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    ensure!(code == 0, "writing HKCU Path failed ({code})");
    Ok(())
}

#[cfg(windows)]
#[allow(dead_code)]
fn read_hkcu_string(subkey: &str, name: &str) -> anyhow::Result<Option<String>> {
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW},
    };
    let subkey_w = wide(subkey);
    let name_w = wide(name);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let mut size = 0u32;
    // SAFETY: a size query passes a null buffer.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            name_w.as_ptr(),
            flags,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    ensure!(
        code == 0 || code == ERROR_MORE_DATA,
        "reading HKCU {name} failed ({code})"
    );
    let mut data = vec![0u16; (size as usize / 2).max(1)];
    // SAFETY: `data` holds `size` bytes.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            name_w.as_ptr(),
            flags,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    ensure!(code == 0, "reading HKCU {name} failed ({code})");
    let len = data
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(data.len());
    Ok(Some(String::from_utf16_lossy(&data[..len])))
}

#[cfg(windows)]
#[allow(dead_code)]
fn delete_hkcu_tree(subkey: &str) -> anyhow::Result<()> {
    use windows_sys::Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW},
    };
    let subkey = wide(subkey);
    // SAFETY: `subkey` is a NUL-terminated key under HKCU.
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr()) };
    ensure!(
        code == 0 || code == ERROR_FILE_NOT_FOUND,
        "deleting HKCU uninstall key failed ({code})"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> UserLayout {
        UserLayout {
            local_app_data: r"C:\Users\Ada\AppData\Local".to_owned(),
            roaming_app_data: r"C:\Users\Ada\AppData\Roaming".to_owned(),
            profile: r"C:\Users\Ada".to_owned(),
            program_files: r"C:\Program Files".to_owned(),
        }
    }

    fn manifest() -> SetupManifest {
        SetupManifest {
            format: 1,
            id: "com.example.acme".to_owned(),
            name: "Acme".to_owned(),
            version: "1.2.0".to_owned(),
            default_scope: "user".to_owned(),
            allow_machine_scope: false,
            shortcuts: SetupShortcuts {
                start_menu: true,
                desktop: true,
            },
            cli: SetupCli {
                name: Some("acme".to_owned()),
                register_path: true,
                completions: vec!["powershell".to_owned()],
            },
            companions: Vec::new(),
            hooks: SetupHooks {
                post_install: Some("acme setup".to_owned()),
                pre_update: Some("acme drain".to_owned()),
                pre_uninstall: Some("acme teardown".to_owned()),
            },
            user_data_dirs: vec![r"%APPDATA%\acme-studio".to_owned()],
            exe: "Acme.exe".to_owned(),
            ui: "default".to_owned(),
            default_install_dir: String::new(),
        }
    }

    fn files() -> Vec<String> {
        vec!["Acme.exe".to_owned(), "flow/bundle.flowc".to_owned()]
    }

    fn sample_ico() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(16, 16, image::Rgba([9, 8, 7, 255]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut file = Vec::new();
        file.extend_from_slice(&0u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&[16, 16, 0, 0]);
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&32u16.to_le_bytes());
        file.extend_from_slice(&(png.len() as u32).to_le_bytes());
        file.extend_from_slice(&22u32.to_le_bytes());
        file.extend_from_slice(&png);
        file
    }

    #[test]
    fn payload_round_trip_keeps_the_icon_and_rejects_tampering() {
        let host = crate::pe_icon::fixture_pe(true, None);
        let ico = sample_ico();
        let embedded = crate::pe_icon::embed_ico_in_pe(&host, &ico).unwrap();
        let members = vec![
            ("Acme.exe".to_owned(), b"app-bytes".to_vec()),
            ("flow/bundle.flowc".to_owned(), b"bundle".to_vec()),
            (
                "flow/setup/default.tsx".to_owned(),
                DEFAULT_SETUP_TSX.as_bytes().to_vec(),
            ),
        ];
        let key = SigningKey::from_bytes(&[9u8; 32]);
        let setup = build_setup_exe(&SetupParts {
            host: &host,
            ico: Some(&ico),
            files: &members,
            manifest: &manifest(),
            key: Some(&key),
        })
        .unwrap();
        assert!(setup.starts_with(&embedded));
        assert_eq!(
            &setup[setup.len() - FOOTER_LEN..setup.len() - FOOTER_LEN + 8],
            MAGIC.as_slice()
        );
        assert!(
            setup[..embedded.len()]
                .windows(8)
                .any(|window| window == b"\x89PNG\r\n\x1a\n")
        );
        let opened = open_setup(&setup).unwrap();
        assert!(opened.signed);
        assert_eq!(opened.files, {
            let mut expected = members.clone();
            expected.sort_by(|a, b| a.0.cmp(&b.0));
            expected
        });
        assert_eq!(opened.manifest.id, "com.example.acme");
        assert_eq!(
            opened.manifest.default_install_dir,
            r"%LOCALAPPDATA%\Programs\Acme"
        );
        assert_eq!(opened.host, embedded);

        let mut tampered = setup.clone();
        tampered[embedded.len()] ^= 0xff;
        let err = open_setup(&tampered).unwrap_err().to_string();
        assert!(err.contains("SHA-256"), "{err}");

        let mut resigned = setup.clone();
        let sig_at = resigned.len() - FOOTER_LEN + 64;
        resigned[sig_at] ^= 0xff;
        let err = open_setup(&resigned).unwrap_err().to_string();
        assert!(err.contains("Ed25519"), "{err}");
    }

    #[test]
    fn plans_cover_install_repair_and_both_uninstalls() {
        let manifest = manifest();
        let files = files();
        let install = plan(&manifest, SetupAction::Install, &layout(), &files, None).unwrap();
        assert_eq!(install.scope, "user");
        assert_eq!(
            install.install_dir,
            r"C:\Users\Ada\AppData\Local\Programs\Acme"
        );
        assert!(install.steps.iter().any(|step| matches!(
            step,
            Planned::Write { path } if path == r"C:\Users\Ada\AppData\Local\Programs\Acme\Acme.exe"
        )));
        assert!(install.steps.iter().any(|step| matches!(
            step,
            Planned::Shortcut { path, target }
                if path == r"C:\Users\Ada\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Acme.lnk"
                    && target == r"C:\Users\Ada\AppData\Local\Programs\Acme\Acme.exe"
        )));
        assert!(install.steps.iter().any(|step| matches!(
            step,
            Planned::Shortcut { path, target }
                if path == r"C:\Users\Ada\Desktop\Acme.lnk"
                    && target == r"C:\Users\Ada\AppData\Local\Programs\Acme\Acme.exe"
        )));
        assert!(install.steps.iter().any(|step| matches!(
            step,
            Planned::UninstallKey { key }
                if key == r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.example.acme"
        )));
        assert!(install.steps.iter().any(|step| matches!(
            step,
            Planned::Preserve { path } if path == r"C:\Users\Ada\AppData\Roaming\acme-studio"
        )));
        assert!(install.steps.iter().any(|step| matches!(
            step,
            Planned::Hook { when, command } if when == "postInstall" && command == "acme setup"
        )));

        let repair = plan(&manifest, SetupAction::Repair, &layout(), &files, None).unwrap();
        assert_eq!(repair.install_dir, install.install_dir);
        assert!(
            repair
                .steps
                .iter()
                .any(|step| matches!(step, Planned::Preserve { .. }))
        );
        assert!(!repair.steps.iter().any(|step| matches!(
            step,
            Planned::Remove { path } if path.contains("acme-studio")
        )));

        let keep = plan(
            &manifest,
            SetupAction::UninstallKeepData,
            &layout(),
            &files,
            None,
        )
        .unwrap();
        assert!(keep.steps.iter().any(|step| matches!(
            step,
            Planned::Remove { path } if path == r"C:\Users\Ada\AppData\Local\Programs\Acme"
        )));
        assert!(keep.steps.iter().any(|step| matches!(
            step,
            Planned::Remove { path }
                if path == r"C:\Users\Ada\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Acme.lnk"
        )));
        assert!(keep.steps.iter().any(|step| matches!(
            step,
            Planned::Remove { path } if path == r"C:\Users\Ada\Desktop\Acme.lnk"
        )));
        assert!(keep.steps.iter().any(|step| matches!(
            step,
            Planned::Preserve { path } if path == r"C:\Users\Ada\AppData\Roaming\acme-studio"
        )));
        assert!(!keep.steps.iter().any(|step| matches!(
            step,
            Planned::Remove { path } if path.contains("acme-studio")
        )));
        assert!(keep.steps.iter().any(|step| matches!(
            step,
            Planned::Hook { when, .. } if when == "preUninstall"
        )));

        let clean = plan(
            &manifest,
            SetupAction::UninstallClean,
            &layout(),
            &files,
            None,
        )
        .unwrap();
        assert!(clean.steps.iter().any(|step| matches!(
            step,
            Planned::Remove { path } if path == r"C:\Users\Ada\AppData\Roaming\acme-studio"
        )));
        assert!(
            !clean
                .steps
                .iter()
                .any(|step| matches!(step, Planned::Preserve { .. }))
        );

        let dir = install.install_dir.clone();
        let once = apply_path(r"C:\Windows", &install.steps);
        let twice = apply_path(&once, &install.steps);
        assert_eq!(once, twice);
        assert_eq!(once, format!(r"C:\Windows;{dir}"));
        let removed = apply_path(&twice, &keep.steps);
        let removed_again = apply_path(&removed, &keep.steps);
        assert_eq!(removed, r"C:\Windows");
        assert_eq!(removed_again, r"C:\Windows");

        let err = plan(
            &manifest,
            SetupAction::Install,
            &layout(),
            &files,
            Some("machine"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("allowMachineScope"), "{err}");
    }

    #[test]
    fn the_default_setup_screen_is_replaced_only_by_an_app_tsx() {
        let (path, bytes, ui) = setup_ui(std::path::Path::new("."), None).unwrap();
        assert_eq!(path, "flow/setup/default.tsx");
        assert_eq!(ui, "default");
        let needle = b"uninstallKeepData";
        assert!(bytes.windows(needle.len()).any(|window| window == needle));
        assert!(crate::installer::check_windows_entry("installer/WindowsSetupApp.tsx").is_ok());
        for bad in [
            "../outside.tsx",
            "setup.js",
            "/abs.tsx",
            r"C:\setup.tsx",
            "notes.d.ts",
        ] {
            let err = crate::installer::check_windows_entry(bad)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("installer.desktop.windows.entry"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn shortcut_bytes_carry_the_target() {
        let bytes = encode_lnk(r"C:\Users\Ada\AppData\Local\Programs\Acme\Acme.exe").unwrap();
        assert_eq!(&bytes[..4], &0x4Cu32.to_le_bytes());
        let target: Vec<u8> = "Acme.exe"
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        assert!(bytes.windows(target.len()).any(|window| window == target));
    }
}
