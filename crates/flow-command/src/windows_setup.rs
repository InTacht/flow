//! Self-extracting Windows `Setup.exe`.
//!
//! The file is a PE host (the setup program, with the app's icon already
//! written by [`crate::pe_icon`]) and a trailer appended after it. The
//! trailer holds a zstd-compressed tar of the app, a JSON setup manifest,
//! the SHA-256 of those two, an optional Ed25519 signature, and a
//! fixed-size footer. The footer sits at EOF, so the host finds the
//! payload with one seek and does not parse the PE to do it.

use anyhow::{Context as _, ensure};
use ed25519_dalek::{Signer as _, SigningKey};
#[cfg(windows)]
pub(crate) use flow_updater::windows_setup::InstallPlan;
pub(crate) use flow_updater::windows_setup::{
    FLAG_SIGNED, FOOTER_LEN, OpenedSetup, Planned, SetupAction, SetupCli, SetupHooks,
    SetupManifest, SetupShortcuts, UserLayout, VERSION, apply_path, digest_of, footer, pack_files,
    plan, sign_message,
};
#[cfg(test)]
pub(crate) use flow_updater::windows_setup::{MAGIC, encode_lnk};

use crate::installer::{InstallerConfig, windows_user_data_dirs};

/// The built-in setup screen. An app replaces it with
/// `installer.desktop.windows.entry`.
pub(crate) const DEFAULT_SETUP_TSX: &str = r#"import { mount, signal, Text, View } from "@intacht/flow";
import { Input } from "@intacht/flow/base";
import { Setup, type SetupInfo, type SetupResult } from "@intacht/flow/setup";

export const actions = ["install", "repair", "uninstallKeepData", "uninstallClean"] as const;

function FlowSetup() {
  const info = signal<SetupInfo | null>(null);
  const installDir = signal("");
  const startMenu = signal(true);
  const desktop = signal(true);
  const registerPath = signal(false);
  const busy = signal(false);
  const result = signal<SetupResult | null>(null);
  const error = signal<string | null>(null);

  void Setup.info()
    .then((data) => {
      if (data) {
        info.set(data);
        installDir.set(data.defaultInstallDir);
        startMenu.set(data.startMenu);
        desktop.set(data.desktop);
        registerPath.set(data.registerPath);
      }
    })
    .catch((e) => {
      error.set(String(e));
    });

  async function runAction(action: string) {
    if (busy()) return;
    busy.set(true);
    error.set(null);
    try {
      const res = await Setup.run({
        action,
        installDir: installDir(),
        startMenu: startMenu(),
        desktop: desktop(),
        registerPath: registerPath(),
      });
      result.set(res);
      if (!res.ok) {
        error.set(res.message);
      }
    } catch (e) {
      error.set(String(e));
    } finally {
      busy.set(false);
    }
  }

  return (
    <View class="flex-1 bg-[#141415] text-[#f4f4f5] p-6 justify-between">
      <View class="gap-3">
        <Text class="text-xl font-semibold text-[#ffffff]">
          {info() ? `${info()!.name} Setup` : "Setup"}
        </Text>
        <Text class="text-sm text-[#a1a1aa]">
          {info()
            ? `Version ${info()!.version} (${info()!.signed ? "Signed" : "Verified SHA-256"})`
            : "Loading package details..."}
        </Text>

        {!result() && info() && (
          <View class="gap-3 mt-2">
            <View class="gap-1">
              <Text class="text-xs text-[#a1a1aa]">Install location</Text>
              <Input
                value={installDir()}
                onChange={(text) => installDir.set(text)}
                class="bg-[#1c1c1e] border border-[#2c2c2e] rounded-md px-3 py-2 text-sm text-[#ffffff]"
              />
            </View>

            {info()!.mode !== "uninstall" && (
              <View class="gap-2">
                <View
                  onPress={() => startMenu.set(!startMenu())}
                  class="flex-row items-center gap-2 py-1"
                >
                  <Text class="text-sm text-[#e4e4e7]">
                    {startMenu() ? "[x]" : "[ ]"} Add Start Menu shortcut
                  </Text>
                </View>
                <View
                  onPress={() => desktop.set(!desktop())}
                  class="flex-row items-center gap-2 py-1"
                >
                  <Text class="text-sm text-[#e4e4e7]">
                    {desktop() ? "[x]" : "[ ]"} Add Desktop shortcut
                  </Text>
                </View>
                {info()!.cliName.length > 0 && (
                  <View
                    onPress={() => registerPath.set(!registerPath())}
                    class="flex-row items-center gap-2 py-1"
                  >
                    <Text class="text-sm text-[#e4e4e7]">
                      {registerPath() ? "[x]" : "[ ]"} Add {info()!.cliName} to PATH
                    </Text>
                  </View>
                )}
              </View>
            )}
          </View>
        )}

        {result() && result()!.ok && (
          <View class="bg-[#1c1c1e] border border-[#2c2c2e] rounded-md p-4 gap-1 mt-2">
            <Text class="text-sm font-medium text-[#4ade80]">Complete</Text>
            <Text class="text-sm text-[#e4e4e7]">{result()!.message}</Text>
          </View>
        )}

        {error() && (
          <View class="bg-[#2a1515] border border-[#7f1d1d] rounded-md p-3 mt-2">
            <Text class="text-sm text-[#fca5a5]">{error()}</Text>
          </View>
        )}
      </View>

      <View class="flex-row justify-end gap-2 pt-4">
        <View
          onPress={() => {
            void Setup.close();
          }}
          class="px-4 py-2 rounded-md bg-[#27272a]"
        >
          <Text class="text-sm text-[#e4e4e7]">Close</Text>
        </View>

        {!result()?.ok && info()?.mode === "uninstall" && (
          <View class="flex-row gap-2">
            <View
              onPress={() => {
                void runAction("uninstallKeepData");
              }}
              class="px-4 py-2 rounded-md bg-[#dc2626]"
            >
              <Text class="text-sm font-medium text-[#ffffff]">
                {busy() ? "Removing..." : "Uninstall"}
              </Text>
            </View>
            <View
              onPress={() => {
                void runAction("uninstallClean");
              }}
              class="px-4 py-2 rounded-md bg-[#7f1d1d]"
            >
              <Text class="text-sm font-medium text-[#ffffff]">Remove Data Too</Text>
            </View>
          </View>
        )}

        {!result()?.ok && info() && info()!.mode !== "uninstall" && (
          <View class="flex-row gap-2">
            {info()!.installed && (
              <View
                onPress={() => {
                  void runAction("repair");
                }}
                class="px-4 py-2 rounded-md bg-[#27272a]"
              >
                <Text class="text-sm font-medium text-[#ffffff]">Repair</Text>
              </View>
            )}
            <View
              onPress={() => {
                void runAction("install");
              }}
              class="px-4 py-2 rounded-md bg-[#2563eb]"
            >
              <Text class="text-sm font-medium text-[#ffffff]">
                {busy() ? "Installing..." : info()!.installed ? "Update" : "Install"}
              </Text>
            </View>
          </View>
        )}

        {result()?.ok && info()?.mode !== "uninstall" && (
          <View
            onPress={() => {
              void Setup.launch();
            }}
            class="px-4 py-2 rounded-md bg-[#2563eb]"
          >
            <Text class="text-sm font-medium text-[#ffffff]">Launch {info()?.name ?? "App"}</Text>
          </View>
        )}
      </View>
    </View>
  );
}

mount(FlowSetup);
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
                .map(|companion| flow_updater::windows_setup::SetupCompanion {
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
    )
    .map_err(anyhow::Error::msg)?;
    let path = apply_path("%PATH%", &preview.steps);
    if manifest.cli.register_path {
        ensure!(
            path.split(';').any(|entry| entry == preview.install_dir),
            "PATH registration dropped the install directory"
        );
    }
    manifest.default_install_dir = preview.install_dir;
    let payload = pack_files(parts.files).map_err(anyhow::Error::msg)?;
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
    flow_updater::windows_setup::open_setup(bytes).map_err(anyhow::Error::msg)
}

/// Writes the per-user uninstall key, the user `PATH`, and the `.lnk`
/// files in `plan`. Machine scope is refused: it needs elevation, and the
/// default install does not.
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
                std::fs::write(
                    path,
                    flow_updater::windows_setup::encode_lnk(target).map_err(anyhow::Error::msg)?,
                )?;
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
    use std::io::Cursor;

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
