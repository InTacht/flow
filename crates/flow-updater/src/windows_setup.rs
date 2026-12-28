//! Shared `FLOWSTP1` self-extracting Windows `Setup.exe` trailer format,
//! verification, archive packing/unpacking, install planning, and `.lnk`
//! encoding used by both `flow package` and `flow-windows-app`.

use std::{
    fs::File,
    io::{Cursor, Read as _, Seek as _, SeekFrom},
    path::Path,
};

use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Footer magic, 8 bytes, at the end of `Setup.exe`.
pub const MAGIC: &[u8; 8] = b"FLOWSTP1";
/// This trailer's version.
pub const VERSION: u32 = 1;
/// The footer is this many bytes, always.
pub const FOOTER_LEN: usize = 160;
/// Bit 0 of the footer flags: an Ed25519 signature covers the digest.
pub const FLAG_SIGNED: u32 = 1;
/// Domain separator for the signature, so it is not a signature of anything else.
pub const SIGN_CONTEXT: &[u8] = b"flow.setup.exe.v1";
/// `ceiling: 512 MiB uncompressed payload, revisit: a real app larger than that.`
pub const MAX_PAYLOAD: u64 = 512 * 1024 * 1024;

/// The JSON stored in the trailer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupManifest {
    /// Trailer manifest version. `1`.
    pub format: u32,
    /// The app id.
    pub id: String,
    /// The display name.
    pub name: String,
    /// The app version.
    pub version: String,
    /// `"user"` or `"machine"`.
    pub default_scope: String,
    /// The setup may offer a per-machine install.
    pub allow_machine_scope: bool,
    /// Shortcuts to create.
    pub shortcuts: SetupShortcuts,
    /// Command-line registration.
    pub cli: SetupCli,
    /// Programs beside the app.
    pub companions: Vec<SetupCompanion>,
    /// Commands the plan records. The plan does not run them.
    pub hooks: SetupHooks,
    /// Windows data directories, still containing `%APPDATA%` and the like.
    pub user_data_dirs: Vec<String>,
    /// The app executable's file name inside the install directory.
    pub exe: String,
    /// `"default"`, or the app's `installer.desktop.windows.entry`.
    pub ui: String,
    /// The per-user install directory with environment strings still in it.
    #[serde(default)]
    pub default_install_dir: String,
}

/// Shortcut flags in the trailer manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupShortcuts {
    /// A Start menu `.lnk`.
    pub start_menu: bool,
    /// A desktop `.lnk`.
    pub desktop: bool,
}

/// CLI registration in the trailer manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupCli {
    /// The command name, when the app has one.
    pub name: Option<String>,
    /// Add the install directory to the user `PATH`.
    pub register_path: bool,
    /// Shells that receive a completion script.
    pub completions: Vec<String>,
}

/// A companion recorded in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupCompanion {
    /// Its name.
    pub name: String,
    /// Its path inside the payload archive.
    pub bin: String,
    /// Register a per-user Windows background task.
    pub windows_background_task: bool,
}

/// Hook command lines.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupHooks {
    /// After install or repair.
    pub post_install: Option<String>,
    /// Before a native update.
    pub pre_update: Option<String>,
    /// Before uninstall.
    pub pre_uninstall: Option<String>,
}

/// A verified payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedSetup {
    /// The PE host, icon included, trailer excluded.
    pub host: Vec<u8>,
    /// Archive members, paths as they were packed.
    pub files: Vec<(String, Vec<u8>)>,
    /// The manifest.
    pub manifest: SetupManifest,
    /// The signature checked.
    pub signed: bool,
}

/// What the setup is about to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupAction {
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
pub struct UserLayout {
    /// `%LOCALAPPDATA%`.
    pub local_app_data: String,
    /// `%APPDATA%`.
    pub roaming_app_data: String,
    /// `%USERPROFILE%`.
    pub profile: String,
    /// `%ProgramFiles%`.
    pub program_files: String,
}

impl UserLayout {
    /// Placeholder environment variable layout used when building the setup manifest.
    pub fn templates() -> Self {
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
pub enum Planned {
    /// Write a payload file.
    Write {
        /// Target path on disk.
        path: String,
    },
    /// Delete a file or a directory tree.
    Remove {
        /// Target path on disk.
        path: String,
    },
    /// Leave this data directory alone.
    Preserve {
        /// Target path on disk.
        path: String,
    },
    /// Write a `.lnk` whose target is the app.
    Shortcut {
        /// `.lnk` path.
        path: String,
        /// Executable target path.
        target: String,
    },
    /// Add `dir` to the user `PATH` if it is not already there.
    PathAdd {
        /// Directory to add.
        dir: String,
    },
    /// Remove `dir` from the user `PATH`.
    PathRemove {
        /// Directory to remove.
        dir: String,
    },
    /// Create or replace the uninstall registration.
    UninstallKey {
        /// Registry key path.
        key: String,
    },
    /// Delete the uninstall registration.
    RemoveUninstallKey {
        /// Registry key path.
        key: String,
    },
    /// A hook command. Recorded, not executed.
    Hook {
        /// Lifecycle phase (`postInstall`, `preUninstall`, etc.).
        when: String,
        /// Command line.
        command: String,
    },
    /// A companion binary. Its background task is recorded, not registered.
    /// `ceiling: Windows background task registration, revisit: a task scheduler API.`
    Companion {
        /// Companion name.
        name: String,
        /// Target path on disk.
        path: String,
    },
}

/// The result of [`plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    /// `"user"` or `"machine"`.
    pub scope: String,
    /// Where the app executable is installed.
    pub install_dir: String,
    /// Display name for the uninstall key.
    pub display_name: String,
    /// Display version for the uninstall key.
    pub version: String,
    /// Steps, in order.
    pub steps: Vec<Planned>,
}

/// Returns `true` when `path` ends with a `FLOWSTP1` setup trailer footer.
pub fn has_setup_trailer(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    if len < (FOOTER_LEN + 2) as u64 {
        return false;
    }
    if file.seek(SeekFrom::End(-(FOOTER_LEN as i64))).is_err() {
        return false;
    }
    let mut footer = [0u8; FOOTER_LEN];
    if file.read_exact(&mut footer).is_err() {
        return false;
    }
    &footer[..8] == MAGIC.as_slice()
}

/// Reads the trailer at EOF, checks SHA-256 and the signature, and unpacks
/// the archive.
pub fn open_setup(bytes: &[u8]) -> Result<OpenedSetup, String> {
    if bytes.len() < FOOTER_LEN + 2 {
        return Err("Setup.exe is too small to carry a payload".to_owned());
    }
    let footer = &bytes[bytes.len() - FOOTER_LEN..];
    if &footer[..8] != MAGIC.as_slice() {
        return Err("Setup.exe has no payload footer (expected FLOWSTP1 at EOF)".to_owned());
    }
    let version = u32::from_le_bytes(footer[8..12].try_into().unwrap());
    if version != VERSION {
        return Err(format!("unsupported Setup.exe payload version {version}"));
    }
    let flags = u32::from_le_bytes(footer[12..16].try_into().unwrap());
    let payload_len = u64::from_le_bytes(footer[16..24].try_into().unwrap());
    let manifest_len = u64::from_le_bytes(footer[24..32].try_into().unwrap());
    let stored = &footer[32..64];
    let signature = &footer[64..128];
    let public = &footer[128..160];
    let body = payload_len
        .checked_add(manifest_len)
        .ok_or_else(|| "Setup.exe payload size overflows".to_owned())?;
    if body > MAX_PAYLOAD {
        return Err(format!(
            "Setup.exe payload is larger than {MAX_PAYLOAD} bytes"
        ));
    }
    let body = usize::try_from(body)
        .map_err(|_| "Setup.exe payload does not fit this process".to_owned())?;
    if bytes.len() < FOOTER_LEN + body {
        return Err("Setup.exe payload lengths point outside the file".to_owned());
    }
    let start = bytes.len() - FOOTER_LEN - body;
    let payload_len = usize::try_from(payload_len).unwrap();
    let payload = &bytes[start..start + payload_len];
    let manifest_bytes = &bytes[start + payload_len..start + body];
    let digest = digest_of(payload, manifest_bytes);
    if stored != digest.as_slice() {
        return Err("Setup.exe payload failed SHA-256 verification".to_owned());
    }
    let signed = flags & FLAG_SIGNED != 0;
    if signed {
        let key_bytes: [u8; 32] = public
            .try_into()
            .map_err(|_| "Setup.exe public key is not 32 bytes".to_owned())?;
        let key = VerifyingKey::from_bytes(&key_bytes)
            .map_err(|e| format!("Setup.exe public key is not Ed25519: {e}"))?;
        let sig = Signature::from_slice(signature)
            .map_err(|_| "Setup.exe signature is not 64 bytes".to_owned())?;
        key.verify_strict(&sign_message(&digest), &sig)
            .map_err(|e| format!("Setup.exe payload failed Ed25519 verification: {e}"))?;
    } else if !(signature.iter().all(|b| *b == 0) && public.iter().all(|b| *b == 0)) {
        return Err("Setup.exe is unsigned but its signature bytes are not empty".to_owned());
    }
    let manifest: SetupManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("Setup.exe manifest is not JSON: {e}"))?;
    if manifest.format != VERSION {
        return Err(format!(
            "unsupported Setup.exe manifest version {}",
            manifest.format
        ));
    }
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
pub fn plan(
    manifest: &SetupManifest,
    action: SetupAction,
    layout: &UserLayout,
    files: &[String],
    scope: Option<&str>,
) -> Result<InstallPlan, String> {
    let scope = scope.unwrap_or(manifest.default_scope.as_str());
    match scope {
        "user" => {}
        "machine" if manifest.allow_machine_scope => {}
        "machine" => {
            return Err(
                "machine scope is not allowed (installer.desktop.windows.allowMachineScope)"
                    .to_owned(),
            );
        }
        other => {
            return Err(format!(
                "installer scope: expected \"user\" or \"machine\", got {other:?}"
            ));
        }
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
pub fn apply_path(path: &str, steps: &[Planned]) -> String {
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

/// Shortcut `.lnk` path for `layout`.
pub fn shortcut_path(layout: &UserLayout, scope: &str, stem: &str, desktop: bool) -> String {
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
pub fn install_dir_name(name: &str) -> String {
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

/// Packs `files` into a deterministic zstd-compressed tar payload.
pub fn pack_files(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut ordered: Vec<&(String, Vec<u8>)> = files.iter().collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut seen = std::collections::BTreeSet::new();
    let mut raw = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut raw);
        for (name, bytes) in ordered {
            let name = name.replace('\\', "/");
            if name.is_empty()
                || name.starts_with('/')
                || name.split('/').any(|part| part.is_empty() || part == "..")
            {
                return Err(format!("payload path {name:?} leaves the archive"));
            }
            if !seen.insert(name.clone()) {
                return Err(format!("payload path {name:?} is repeated"));
            }
            let mut header = tar::Header::new_gnu();
            header
                .set_path(&name)
                .map_err(|e| format!("invalid archive path {name:?}: {e}"))?;
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder
                .append(&header, &bytes[..])
                .map_err(|e| format!("append {name:?} to tar: {e}"))?;
        }
        builder
            .finish()
            .map_err(|e| format!("finish setup tar: {e}"))?;
    }
    zstd::stream::encode_all(Cursor::new(raw), 3)
        .map_err(|e| format!("compress the setup payload: {e}"))
}

/// Unpacks a zstd-compressed tar payload, validating member paths.
pub fn unpack_files(payload: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let raw = zstd::stream::decode_all(Cursor::new(payload))
        .map_err(|e| format!("decompress the setup payload: {e}"))?;
    if raw.len() as u64 > MAX_PAYLOAD {
        return Err(format!(
            "Setup.exe payload expands past {MAX_PAYLOAD} bytes"
        ));
    }
    let mut archive = tar::Archive::new(Cursor::new(raw));
    let mut files = Vec::new();
    for entry in archive
        .entries()
        .map_err(|e| format!("read setup tar entries: {e}"))?
    {
        let mut entry = entry.map_err(|e| format!("read setup tar entry: {e}"))?;
        let path = entry
            .path()
            .map_err(|e| format!("a setup payload path is not Unicode: {e}"))?
            .into_owned();
        let name = path.to_string_lossy().replace('\\', "/");
        if name.is_empty()
            || name.starts_with('/')
            || name.split('/').any(|part| part.is_empty() || part == "..")
        {
            return Err(format!("payload path {name:?} leaves the archive"));
        }
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes)
            .map_err(|e| format!("read {name:?} from setup tar: {e}"))?;
        files.push((name, bytes));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// SHA-256 of the compressed payload followed by the JSON manifest.
pub fn digest_of(payload: &[u8], manifest: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(payload);
    hasher.update(manifest);
    hasher.finalize().into()
}

/// Domain-separated message signed by Ed25519 keys.
pub fn sign_message(digest: &[u8; 32]) -> Vec<u8> {
    let mut message = Vec::with_capacity(SIGN_CONTEXT.len() + 1 + 32);
    message.extend_from_slice(SIGN_CONTEXT);
    message.push(0);
    message.extend_from_slice(digest);
    message
}

/// Fixed-size 160-byte `FLOWSTP1` footer.
pub fn footer(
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

/// Encodes a `.lnk` shortcut pointing to `target`.
pub fn encode_lnk(target: &str) -> Result<Vec<u8>, String> {
    let target = target.replace('/', "\\");
    let units: Vec<u16> = target.encode_utf16().collect();
    if units.len() >= 260 {
        return Err("shortcut target is longer than 259 characters".to_owned());
    }
    let mut out = Vec::with_capacity(76 + target.len() + 8 + 788);
    out.extend_from_slice(&0x4Cu32.to_le_bytes());
    out.extend_from_slice(&[
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_setup_trailer_detects_footer() {
        let dir = std::env::temp_dir().join(format!("flow-setup-trailer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("plain.exe");
        std::fs::write(&plain, b"MZplain-executable").unwrap();
        assert!(!has_setup_trailer(&plain));

        let with_footer = dir.join("setup.exe");
        let mut bytes = b"MZ".to_vec();
        bytes.extend_from_slice(&footer(0, 0, 0, &[0u8; 32], &[0u8; 64], &[0u8; 32]));
        std::fs::write(&with_footer, bytes).unwrap();
        assert!(has_setup_trailer(&with_footer));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
