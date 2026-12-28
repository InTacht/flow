//! Runtime for self-extracting Windows `Setup.exe` installers (`FLOWSTP1`).
//!
//! When `flow-windows-app` starts, [`maybe_run_setup`] checks whether the
//! running executable ends with a `FLOWSTP1` footer. If so, it verifies the
//! SHA-256 digest (and optional Ed25519 signature), then either runs headlessly
//! (`--silent`) or opens the bundled setup TSX UI backed by
//! `@intacht/flow/setup`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::Mutex,
};

use flow_kernel::runtime::setup::{SetupBackend, SetupInfo, SetupResult, SetupRunOptions};
use flow_platform_windows::{AppOptions, AppSource, Appearance, Bundle, Limits, run_app};
use flow_updater::windows_setup::{
    OpenedSetup, Planned, SetupAction, UserLayout, apply_path, encode_lnk, has_setup_trailer,
    open_setup, plan,
};

/// Checks if the current executable carries a `FLOWSTP1` setup trailer and
/// runs the setup flow if present. Returns `None` for normal installed apps.
pub(crate) fn maybe_run_setup() -> Option<ExitCode> {
    let exe = std::env::current_exe().ok()?;
    if !has_setup_trailer(&exe) {
        return None;
    }
    Some(run_setup(&exe))
}

fn run_setup(exe: &Path) -> ExitCode {
    let bytes = match fs::read(exe) {
        Ok(bytes) => bytes,
        Err(err) => {
            flow_platform_windows::fatal_error(&format!(
                "Cannot read setup executable {}: {err}",
                exe.display()
            ));
            return ExitCode::FAILURE;
        }
    };
    let opened = match open_setup(&bytes) {
        Ok(opened) => opened,
        Err(err) => {
            flow_platform_windows::fatal_error(&format!("Invalid setup package: {err}"));
            return ExitCode::FAILURE;
        }
    };

    let cli = parse_args();
    let mode_uninstall = cli.uninstall || cli.uninstall_clean || is_uninstaller_exe(exe);

    if cli.silent {
        let action = if cli.uninstall_clean {
            SetupAction::UninstallClean
        } else if mode_uninstall {
            SetupAction::UninstallKeepData
        } else if cli.repair {
            SetupAction::Repair
        } else {
            SetupAction::Install
        };
        let backend = WindowsSetupBackend::new(exe.to_path_buf(), opened, mode_uninstall);
        let opts = SetupRunOptions {
            action: action_name(action).to_owned(),
            install_dir: cli.dir,
            start_menu: None,
            desktop: None,
            register_path: None,
        };
        return match backend.run(opts) {
            Ok(res) if res.ok => ExitCode::SUCCESS,
            Ok(res) => {
                flow_platform_windows::fatal_error(&res.message);
                ExitCode::FAILURE
            }
            Err(err) => {
                flow_platform_windows::fatal_error(&err);
                ExitCode::FAILURE
            }
        };
    }

    let setup_bundle = opened
        .files
        .iter()
        .find(|(name, _)| name == "flow/setup/bundle.flowc")
        .map(|(_, bytes)| bytes.clone());

    let Some(bytecode) = setup_bundle else {
        flow_platform_windows::fatal_error(
            "This setup package is missing flow/setup/bundle.flowc.",
        );
        return ExitCode::FAILURE;
    };

    let title = format!("{} Setup", opened.manifest.name);
    let app_id = format!("{}.setup", opened.manifest.id);
    let icon_path = write_temp_icon(&opened);

    flow_kernel::runtime::setup::set_backend(Box::new(WindowsSetupBackend::new(
        exe.to_path_buf(),
        opened,
        mode_uninstall,
    )));

    // SAFETY: `flow/setup/bundle.flowc` was verified by `open_setup` SHA-256
    // (and optional Ed25519 signature) from our own EOF payload.
    let bundle = match unsafe { Bundle::bytecode(bytecode) } {
        Ok(bundle) => bundle,
        Err(err) => {
            flow_platform_windows::fatal_error(&format!("Cannot load setup UI: {err}"));
            return ExitCode::FAILURE;
        }
    };

    let options = AppOptions {
        app_id,
        title,
        icon: icon_path,
        size: (560, 480),
        appearance: Appearance::Dark,
        limits: Limits::standalone(),
        login_item: false,
        ..AppOptions::default()
    };

    run_app(AppSource::Bundle(bundle), options)
}

#[derive(Default)]
struct CliFlags {
    silent: bool,
    uninstall: bool,
    uninstall_clean: bool,
    repair: bool,
    dir: Option<String>,
}

fn parse_args() -> CliFlags {
    let mut flags = CliFlags::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--silent" | "/S" => flags.silent = true,
            "--uninstall" => flags.uninstall = true,
            "--uninstall-clean" => flags.uninstall_clean = true,
            "--repair" => flags.repair = true,
            "--dir" => flags.dir = args.next(),
            _ => {}
        }
    }
    flags
}

fn is_uninstaller_exe(exe: &Path) -> bool {
    exe.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("uninstall.exe"))
}

fn write_temp_icon(opened: &OpenedSetup) -> Option<PathBuf> {
    let (_, bytes) = opened
        .files
        .iter()
        .find(|(name, _)| name == "flow/icon.ico")?;
    let path = std::env::temp_dir().join(format!("flow-setup-{}.ico", std::process::id()));
    fs::write(&path, bytes).ok()?;
    Some(path)
}

fn action_name(action: SetupAction) -> &'static str {
    match action {
        SetupAction::Install => "install",
        SetupAction::Repair => "repair",
        SetupAction::UninstallKeepData => "uninstallKeepData",
        SetupAction::UninstallClean => "uninstallClean",
    }
}

fn parse_action(raw: &str) -> Result<SetupAction, String> {
    match raw {
        "install" => Ok(SetupAction::Install),
        "repair" => Ok(SetupAction::Repair),
        "uninstallKeepData" => Ok(SetupAction::UninstallKeepData),
        "uninstallClean" => Ok(SetupAction::UninstallClean),
        other => Err(format!("unknown setup action: {other:?}")),
    }
}

fn host_user_layout() -> UserLayout {
    let profile = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\Default".to_owned());
    let local_app_data =
        std::env::var("LOCALAPPDATA").unwrap_or_else(|_| format!(r"{profile}\AppData\Local"));
    let roaming_app_data =
        std::env::var("APPDATA").unwrap_or_else(|_| format!(r"{profile}\AppData\Roaming"));
    let program_files =
        std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_owned());
    UserLayout {
        local_app_data,
        roaming_app_data,
        profile,
        program_files,
    }
}

struct WindowsSetupBackend {
    self_exe: PathBuf,
    opened: OpenedSetup,
    mode_uninstall: bool,
    last_exe_path: Mutex<Option<PathBuf>>,
}

impl WindowsSetupBackend {
    fn new(self_exe: PathBuf, opened: OpenedSetup, mode_uninstall: bool) -> Self {
        Self {
            self_exe,
            opened,
            mode_uninstall,
            last_exe_path: Mutex::new(None),
        }
    }

    fn uninstall_subkey(&self) -> String {
        format!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
            self.opened.manifest.id
        )
    }
}

impl SetupBackend for WindowsSetupBackend {
    fn info(&self) -> Result<SetupInfo, String> {
        let layout = host_user_layout();
        let file_names: Vec<String> = self
            .opened
            .files
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        let preview = plan(
            &self.opened.manifest,
            SetupAction::Install,
            &layout,
            &file_names,
            Some("user"),
        )?;
        let installed_version = read_hkcu_string(&self.uninstall_subkey(), "DisplayVersion")
            .ok()
            .flatten()
            .unwrap_or_default();
        let installed_loc = read_hkcu_string(&self.uninstall_subkey(), "InstallLocation")
            .ok()
            .flatten()
            .unwrap_or_default();
        let installed = !installed_version.is_empty() || !installed_loc.is_empty();
        let default_install_dir = if !installed_loc.is_empty() {
            installed_loc
        } else {
            preview.install_dir
        };
        Ok(SetupInfo {
            name: self.opened.manifest.name.clone(),
            id: self.opened.manifest.id.clone(),
            version: self.opened.manifest.version.clone(),
            default_install_dir,
            installed,
            installed_version,
            start_menu: self.opened.manifest.shortcuts.start_menu,
            desktop: self.opened.manifest.shortcuts.desktop,
            cli_name: self.opened.manifest.cli.name.clone().unwrap_or_default(),
            register_path: self.opened.manifest.cli.register_path,
            signed: self.opened.signed,
            mode: if self.mode_uninstall {
                "uninstall".to_owned()
            } else {
                "install".to_owned()
            },
        })
    }

    fn run(&self, options: SetupRunOptions) -> Result<SetupResult, String> {
        let action = parse_action(&options.action)?;
        let layout = host_user_layout();
        let mut manifest = self.opened.manifest.clone();
        if let Some(start_menu) = options.start_menu {
            manifest.shortcuts.start_menu = start_menu;
        }
        if let Some(desktop) = options.desktop {
            manifest.shortcuts.desktop = desktop;
        }
        if let Some(register_path) = options.register_path {
            manifest.cli.register_path = register_path;
        }

        let payload_files: Vec<&(String, Vec<u8>)> = self
            .opened
            .files
            .iter()
            .filter(|(name, _)| !name.starts_with("flow/setup/"))
            .collect();
        let names: Vec<String> = payload_files.iter().map(|(n, _)| n.clone()).collect();
        let mut install_plan = plan(&manifest, action, &layout, &names, Some("user"))?;
        if let Some(custom_dir) = options
            .install_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            override_install_dir(&mut install_plan, &manifest, custom_dir);
        }

        let install_dir = PathBuf::from(&install_plan.install_dir);
        let removing = matches!(
            action,
            SetupAction::UninstallKeepData | SetupAction::UninstallClean
        );

        if removing {
            for step in &install_plan.steps {
                match step {
                    Planned::Shortcut { path, .. } => {
                        let _ = fs::remove_file(path);
                    }
                    Planned::RemoveUninstallKey { key } => {
                        delete_hkcu_tree(key.trim_start_matches("HKCU\\"))?;
                    }
                    Planned::Remove { path } => {
                        if Path::new(path) == install_dir {
                            let _ = remove_dir_except_self(&install_dir, &self.self_exe);
                        } else {
                            let _ = fs::remove_dir_all(path).or_else(|_| fs::remove_file(path));
                        }
                    }
                    _ => {}
                }
            }
            update_user_path(&install_plan.steps)?;
            return Ok(SetupResult {
                ok: true,
                action: options.action,
                install_dir: install_plan.install_dir,
                exe_path: String::new(),
                message: format!("{} has been uninstalled.", manifest.name),
            });
        }

        fs::create_dir_all(&install_dir)
            .map_err(|e| format!("create install directory {}: {e}", install_dir.display()))?;

        for (rel, bytes) in payload_files {
            let dest = safe_join(&install_dir, rel)?;
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create directory {}: {e}", parent.display()))?;
            }
            fs::write(&dest, bytes).map_err(|e| format!("write {}: {e}", dest.display()))?;
        }

        let uninstaller = install_dir.join("uninstall.exe");
        if !same_exe(&self.self_exe, &uninstaller) {
            let _ = fs::copy(&self.self_exe, &uninstaller);
        }

        let exe_path = install_dir.join(&manifest.exe);
        for step in &install_plan.steps {
            match step {
                Planned::Shortcut { path, target } => {
                    if let Some(parent) = Path::new(path).parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("create shortcut folder: {e}"))?;
                    }
                    let lnk = encode_lnk(target)?;
                    fs::write(path, lnk).map_err(|e| format!("write shortcut {path}: {e}"))?;
                }
                Planned::UninstallKey { key } => {
                    let subkey = key.trim_start_matches("HKCU\\");
                    let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller.display());
                    let exe_str = exe_path.to_string_lossy().into_owned();
                    write_hkcu_values(
                        subkey,
                        &[
                            ("DisplayName", manifest.name.as_str()),
                            ("DisplayVersion", manifest.version.as_str()),
                            ("DisplayIcon", exe_str.as_str()),
                            ("InstallLocation", install_plan.install_dir.as_str()),
                            ("UninstallString", uninstall_cmd.as_str()),
                        ],
                    )?;
                }
                _ => {}
            }
        }
        update_user_path(&install_plan.steps)?;

        if let Ok(mut guard) = self.last_exe_path.lock() {
            *guard = Some(exe_path.clone());
        }

        Ok(SetupResult {
            ok: true,
            action: options.action,
            install_dir: install_plan.install_dir,
            exe_path: exe_path.to_string_lossy().into_owned(),
            message: format!(
                "{} {} installed to {}",
                manifest.name,
                manifest.version,
                install_dir.display()
            ),
        })
    }

    fn launch(&self) -> Result<(), String> {
        let exe = self
            .last_exe_path
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| "application is not installed yet".to_owned())?;
        let dir = exe.parent().unwrap_or_else(|| Path::new("."));
        Command::new(&exe)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("launch {}: {e}", exe.display()))?;
        std::process::exit(0);
    }

    fn close(&self) -> Result<(), String> {
        std::process::exit(0);
    }
}

fn override_install_dir(
    install_plan: &mut flow_updater::windows_setup::InstallPlan,
    manifest: &flow_updater::windows_setup::SetupManifest,
    custom_dir: &str,
) {
    let old_dir = install_plan.install_dir.clone();
    install_plan.install_dir = custom_dir.to_owned();
    let new_exe = format!("{custom_dir}\\{}", manifest.exe);
    for step in &mut install_plan.steps {
        match step {
            Planned::Write { path } | Planned::Remove { path } => {
                if let Some(rest) = path.strip_prefix(&old_dir) {
                    *path = format!("{custom_dir}{rest}");
                }
            }
            Planned::Shortcut { target, .. } => {
                *target = new_exe.clone();
            }
            Planned::PathAdd { dir } | Planned::PathRemove { dir } => {
                if dir == &old_dir {
                    *dir = custom_dir.to_owned();
                }
            }
            _ => {}
        }
    }
}

fn safe_join(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(format!("unsafe payload path {rel:?}"));
    }
    Ok(base.join(rel))
}

fn same_exe(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

fn remove_dir_except_self(dir: &Path, self_exe: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if same_exe(&path, self_exe) {
            continue;
        }
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn update_user_path(steps: &[Planned]) -> Result<(), String> {
    if !steps
        .iter()
        .any(|s| matches!(s, Planned::PathAdd { .. } | Planned::PathRemove { .. }))
    {
        return Ok(());
    }
    let current = read_hkcu_string("Environment", "Path")?.unwrap_or_default();
    let next = apply_path(&current, steps);
    if next != current {
        write_hkcu_expand("Environment", "Path", &next)?;
        broadcast_env_change();
    }
    Ok(())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn write_hkcu_values(subkey: &str, values: &[(&str, &str)]) -> Result<(), String> {
    use windows::{
        Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
            RegCreateKeyExW, RegSetValueExW,
        },
        core::PCWSTR,
    };
    let subkey_w = wide(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `subkey_w` is NUL-terminated and `hkey` receives the opened handle.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if status.0 != 0 {
        return Err(format!("create HKCU\\{subkey} failed ({})", status.0));
    }
    for (name, value) in values {
        let name_w = wide(name);
        let data_w = wide(value);
        let bytes =
            // SAFETY: `data_w` is a valid UTF-16 slice of `len * 2` bytes.
            unsafe { std::slice::from_raw_parts(data_w.as_ptr().cast::<u8>(), data_w.len() * 2) };
        // SAFETY: `hkey` is open and `name_w` is NUL-terminated.
        let code =
            unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), Some(0), REG_SZ, Some(bytes)) };
        if code.0 != 0 {
            // SAFETY: `hkey` was opened above.
            let _ = unsafe { RegCloseKey(hkey) };
            return Err(format!("write HKCU\\{subkey} {name} failed ({})", code.0));
        }
    }
    // SAFETY: `hkey` was opened above.
    let _ = unsafe { RegCloseKey(hkey) };
    Ok(())
}

fn write_hkcu_expand(subkey: &str, name: &str, value: &str) -> Result<(), String> {
    use windows::{
        Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
            RegCloseKey, RegCreateKeyExW, RegSetValueExW,
        },
        core::PCWSTR,
    };
    let subkey_w = wide(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `subkey_w` is NUL-terminated.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if status.0 != 0 {
        return Err(format!("open HKCU\\{subkey} failed ({})", status.0));
    }
    let name_w = wide(name);
    let data_w = wide(value);
    let bytes =
        // SAFETY: `data_w` is a valid UTF-16 slice of `len * 2` bytes.
        unsafe { std::slice::from_raw_parts(data_w.as_ptr().cast::<u8>(), data_w.len() * 2) };
    // SAFETY: `hkey` is open and `name_w` is NUL-terminated.
    let code = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            Some(0),
            REG_EXPAND_SZ,
            Some(bytes),
        )
    };
    // SAFETY: `hkey` was opened above.
    let _ = unsafe { RegCloseKey(hkey) };
    if code.0 != 0 {
        return Err(format!("write HKCU Path failed ({})", code.0));
    }
    Ok(())
}

fn read_hkcu_string(subkey: &str, name: &str) -> Result<Option<String>, String> {
    use windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA},
            System::Registry::{
                HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
            },
        },
        core::PCWSTR,
    };
    let subkey_w = wide(subkey);
    let name_w = wide(name);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let mut size = 0u32;
    // SAFETY: size query passes `None` buffer.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(name_w.as_ptr()),
            flags,
            None,
            None,
            Some(&mut size),
        )
    };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if code.0 != 0 && code != ERROR_MORE_DATA {
        return Err(format!("reading HKCU {name} failed ({})", code.0));
    }
    let mut data = vec![0u16; (size as usize / 2).max(1)];
    // SAFETY: `data` has capacity `size` bytes.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(name_w.as_ptr()),
            flags,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if code.0 != 0 {
        return Err(format!("reading HKCU {name} failed ({})", code.0));
    }
    let len = data.iter().position(|u| *u == 0).unwrap_or(data.len());
    Ok(Some(String::from_utf16_lossy(&data[..len])))
}

fn delete_hkcu_tree(subkey: &str) -> Result<(), String> {
    use windows::{
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW},
        },
        core::PCWSTR,
    };
    let subkey_w = wide(subkey);
    // SAFETY: `subkey_w` is NUL-terminated.
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr())) };
    if code.0 != 0 && code != ERROR_FILE_NOT_FOUND {
        return Err(format!("deleting HKCU uninstall key failed ({})", code.0));
    }
    Ok(())
}

fn broadcast_env_change() {
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        },
    };
    let env_w = wide("Environment");
    // SAFETY: `env_w` is NUL-terminated and lives across `SendMessageTimeoutW`.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(env_w.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}
