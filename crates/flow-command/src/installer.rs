//! `flow.json` `"installer"`: how a packaged app is delivered and how its
//! first-run setup behaves. Every field is optional. A file that never
//! mentions `installer` parses as it did before. Invalid formats and
//! scopes are errors; a key this FLOW does not know is still a warning
//! left out by [`crate::package::read_config`].

use anyhow::bail;
use serde::Deserialize;

/// `flow.json` `"installer"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InstallerConfig {
    /// Icon for the setup program. A path inside the app.
    pub(crate) icon: Option<String>,
    /// Desktop delivery: Windows, macOS, Ubuntu, a CLI, companions, hooks.
    #[serde(default)]
    pub(crate) desktop: DesktopInstaller,
    /// Store metadata for iOS and Android.
    #[serde(default)]
    pub(crate) mobile: MobileInstaller,
    /// Web / PWA install metadata.
    #[serde(default)]
    pub(crate) web: WebInstaller,
    /// Terminal install metadata.
    #[serde(default)]
    pub(crate) tui: TuiInstaller,
}

/// `"installer.desktop"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopInstaller {
    /// Windows setup.
    pub(crate) windows: Option<WindowsInstaller>,
    /// macOS disk image and first launch.
    pub(crate) macos: Option<MacosInstaller>,
    /// Ubuntu packages and desktop integration.
    pub(crate) ubuntu: Option<UbuntuInstaller>,
    /// A command the install puts on `PATH`.
    pub(crate) cli: Option<CliInstaller>,
    /// Programs installed beside the app.
    #[serde(default)]
    pub(crate) companions: Vec<Companion>,
    /// Commands the setup runs around install and uninstall.
    pub(crate) hooks: Option<InstallerHooks>,
    /// Directories a clean uninstall removes and a keep-data uninstall leaves.
    pub(crate) user_data_dirs: Option<UserDataDirs>,
}

/// `"installer.desktop.windows"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowsInstaller {
    /// `"setup-exe"`, `"inno"`, or `"msix"`. Omitted means `"setup-exe"`.
    pub(crate) format: Option<String>,
    /// The app's setup screen, a `.ts` or `.tsx` path inside the app.
    /// Omitted means the built-in setup screen.
    pub(crate) entry: Option<String>,
    /// `"user"` or `"machine"`. Omitted means `"user"`.
    pub(crate) default_scope: Option<String>,
    /// The setup may offer a per-machine install.
    #[serde(default)]
    pub(crate) allow_machine_scope: bool,
    /// Start menu and desktop shortcuts. Omitted means both.
    pub(crate) shortcuts: Option<WindowsShortcuts>,
}

/// Which Windows installer `flow package` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowsFormat {
    /// Self-extracting `Setup.exe`.
    SetupExe,
    /// An Inno Setup script, compiled when `ISCC.exe` is installed.
    Inno,
    /// An MSIX package (`--format msix`).
    Msix,
}

/// Start menu and desktop shortcuts.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WindowsShortcuts {
    /// A Start menu `.lnk`.
    pub(crate) start_menu: bool,
    /// A desktop `.lnk`.
    pub(crate) desktop: bool,
}

impl Default for WindowsShortcuts {
    fn default() -> Self {
        Self {
            start_menu: true,
            desktop: true,
        }
    }
}

/// `"installer.desktop.macos"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MacosInstaller {
    /// `"dmg"`.
    pub(crate) format: Option<String>,
    /// Window layout of the disk image.
    pub(crate) dmg: Option<DmgLayout>,
    /// What the first launch of the app may ask.
    pub(crate) first_launch_setup: Option<FirstLaunchSetup>,
}

/// Disk image window.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DmgLayout {
    /// Background artwork, a path inside the app.
    pub(crate) background: Option<String>,
    /// Window width and height.
    pub(crate) window_size: Option<[u32; 2]>,
    /// The `.app` icon's position.
    pub(crate) app_icon_pos: Option<[i64; 2]>,
    /// The `/Applications` link's position.
    pub(crate) applications_link_pos: Option<[i64; 2]>,
}

/// First launch on macOS.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct FirstLaunchSetup {
    /// Ask to move the app to `/Applications`.
    pub(crate) prompt_move_to_applications: bool,
    /// `~/Applications` is allowed when the system folder is not.
    pub(crate) allow_user_applications_fallback: bool,
    /// Offer a login item through `SMAppService`.
    pub(crate) login_item_sm_app_service: bool,
}

/// `"installer.desktop.ubuntu"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UbuntuInstaller {
    /// `"deb"` and `"appimage"`.
    #[serde(default)]
    pub(crate) formats: Vec<String>,
    /// A signed apt repository.
    pub(crate) apt_repo: Option<AptRepo>,
    /// Files the app writes on first launch.
    pub(crate) integrate_desktop: Option<IntegrateDesktop>,
}

/// Apt repository metadata.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AptRepo {
    /// Publish repository metadata with the `.deb`.
    pub(crate) enabled: bool,
    /// The repository is signed.
    pub(crate) gpg_signed: bool,
}

/// Per-user desktop integration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IntegrateDesktop {
    /// `com.example.app.desktop`.
    pub(crate) desktop_file_id: Option<String>,
    /// A symlink, often `~/.local/bin/<name>`.
    pub(crate) cli_symlink: Option<String>,
    /// A `systemd --user` unit.
    #[serde(default)]
    pub(crate) systemd_user_service: bool,
}

/// `"installer.desktop.cli"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CliInstaller {
    /// The command name.
    pub(crate) name: Option<String>,
    /// Add the install directory to the user `PATH`.
    #[serde(default)]
    pub(crate) register_path: bool,
    /// `"bash"`, `"zsh"`, `"fish"`, `"powershell"`.
    #[serde(default)]
    pub(crate) completions: Vec<String>,
}

/// A program shipped beside the app.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Companion {
    /// Its name.
    pub(crate) name: String,
    /// Its binary, a path inside the app or the package.
    pub(crate) bin: String,
    /// It updates only together with the app.
    #[serde(default)]
    pub(crate) lockstep_version: bool,
    /// How the operating system keeps it running.
    #[serde(default)]
    pub(crate) service: CompanionService,
}

/// Where a companion is registered.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct CompanionService {
    /// `~/Library/LaunchAgents`.
    pub(crate) macos_launch_agent: bool,
    /// `systemd --user`.
    pub(crate) ubuntu_systemd_user: bool,
    /// A per-user Windows background task.
    pub(crate) windows_background_task: bool,
}

/// Commands around install, update, and uninstall.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InstallerHooks {
    /// After a successful install or repair.
    pub(crate) post_install: Option<String>,
    /// Before a native update replaces the app.
    pub(crate) pre_update: Option<String>,
    /// Before uninstall removes the app.
    pub(crate) pre_uninstall: Option<String>,
}

/// Per-platform data directories.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UserDataDirs {
    /// One path, or a list, on Windows.
    pub(crate) windows: Option<OneOrMany>,
    /// One path, or a list, on macOS.
    pub(crate) macos: Option<OneOrMany>,
    /// One path, or a list, on Ubuntu.
    pub(crate) ubuntu: Option<OneOrMany>,
}

/// A string or a list of strings.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum OneOrMany {
    /// One path.
    One(String),
    /// Several paths.
    Many(Vec<String>),
}

impl OneOrMany {
    fn paths(&self) -> Vec<&str> {
        match self {
            Self::One(path) => vec![path.as_str()],
            Self::Many(paths) => paths.iter().map(String::as_str).collect(),
        }
    }
}

/// `"installer.mobile"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MobileInstaller {
    /// App Store and TestFlight.
    pub(crate) ios: Option<IosStore>,
    /// Play Store and enterprise apk.
    pub(crate) android: Option<AndroidStore>,
}

/// iOS store ids.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IosStore {
    /// The numeric App Store id.
    pub(crate) app_store_id: Option<String>,
    /// A TestFlight join URL.
    pub(crate) test_flight_url: Option<String>,
}

/// Android store ids.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AndroidStore {
    /// The Play Store application id.
    pub(crate) play_package_id: Option<String>,
    /// The app may also ship a direct `.apk`.
    #[serde(default)]
    pub(crate) enterprise_direct_apk: bool,
}

/// `"installer.web"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WebInstaller {
    /// Emit a web app manifest.
    #[serde(default)]
    pub(crate) pwa: bool,
    /// `"standalone"`, `"fullscreen"`, `"minimal-ui"`, or `"browser"`.
    pub(crate) display: Option<String>,
    /// The service worker caches the shell for offline use.
    #[serde(default)]
    pub(crate) precache_offline: bool,
    /// `"sha256"`, `"sha384"`, or `"sha512"`.
    pub(crate) sri: Option<String>,
}

/// `"installer.tui"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TuiInstaller {
    /// The terminal command.
    pub(crate) bin_name: Option<String>,
    /// `"shell"`, `"powershell"`, `"homebrew"`, `"scoop"`.
    #[serde(default)]
    pub(crate) installers: Vec<String>,
}

fn one_of(path: &str, value: &str, allowed: &[&str]) -> anyhow::Result<()> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        bail!("{path}: expected one of {allowed:?}, got {value:?}")
    }
}

fn each_one_of(path: &str, values: &[String], allowed: &[&str]) -> anyhow::Result<()> {
    for value in values {
        one_of(path, value, allowed)?;
    }
    Ok(())
}

/// A path inside the app: relative, no `..`, no absolute prefix.
pub(crate) fn app_relative(path_name: &str, value: &str) -> anyhow::Result<()> {
    if value.is_empty() {
        bail!("{path_name} is empty");
    }
    let bytes = value.as_bytes();
    if value.starts_with('/')
        || value.starts_with('\\')
        || (bytes.len() >= 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
    {
        bail!("{path_name} must be a path inside the app, got {value:?}");
    }
    if value.split(['/', '\\']).any(|part| part == "..") {
        bail!("{path_name} must stay inside the app, got {value:?}");
    }
    Ok(())
}

/// `installer.desktop.windows.entry`: a `.ts` or `.tsx` file inside the app.
pub(crate) fn check_windows_entry(entry: &str) -> anyhow::Result<()> {
    app_relative("installer.desktop.windows.entry", entry)?;
    let file = entry
        .split(['/', '\\'])
        .next_back()
        .filter(|part| !part.is_empty())
        .unwrap_or(entry);
    let ts = file.ends_with(".ts") && !file.ends_with(".d.ts");
    let tsx = file.ends_with(".tsx");
    if !ts && !tsx {
        bail!("installer.desktop.windows.entry must be a .ts or .tsx file, got {entry:?}");
    }
    Ok(())
}

impl InstallerConfig {
    /// The Windows packaging this installer asks for. Omitted means `"setup-exe"`.
    pub(crate) fn windows_format(&self) -> anyhow::Result<WindowsFormat> {
        let Some(format) = self
            .desktop
            .windows
            .as_ref()
            .and_then(|w| w.format.as_deref())
        else {
            return Ok(WindowsFormat::SetupExe);
        };
        match format {
            "setup-exe" => Ok(WindowsFormat::SetupExe),
            "inno" => Ok(WindowsFormat::Inno),
            "msix" => Ok(WindowsFormat::Msix),
            other => bail!(
                "installer.desktop.windows.format: expected one of {:?}, got {other:?}",
                ["setup-exe", "inno", "msix"]
            ),
        }
    }

    /// Formats, scopes, and paths. Unknown keys never reach this: the
    /// reader has already warned and left them out.
    pub(crate) fn check(&self) -> anyhow::Result<()> {
        if let Some(icon) = &self.icon {
            app_relative("installer.icon", icon)?;
        }
        self.windows_format()?;
        if let Some(windows) = &self.desktop.windows {
            if let Some(scope) = &windows.default_scope {
                one_of(
                    "installer.desktop.windows.defaultScope",
                    scope,
                    &["user", "machine"],
                )?;
            }
            if windows.default_scope.as_deref() == Some("machine") && !windows.allow_machine_scope {
                bail!(
                    "installer.desktop.windows.defaultScope is \"machine\", which needs allowMachineScope"
                );
            }
            if let Some(entry) = &windows.entry {
                check_windows_entry(entry)?;
            }
        }
        if let Some(macos) = &self.desktop.macos {
            if let Some(format) = &macos.format {
                one_of("installer.desktop.macos.format", format, &["dmg"])?;
            }
            if let Some(dmg) = &macos.dmg {
                if let Some(background) = &dmg.background {
                    app_relative("installer.desktop.macos.dmg.background", background)?;
                }
                if let Some([width, height]) = dmg.window_size
                    && (width == 0 || height == 0)
                {
                    bail!(
                        "installer.desktop.macos.dmg.windowSize: expected a width and a height greater than 0"
                    );
                }
            }
        }
        each_one_of(
            "installer.desktop.ubuntu.formats",
            &self
                .desktop
                .ubuntu
                .as_ref()
                .map(|u| u.formats.clone())
                .unwrap_or_default(),
            &["deb", "appimage"],
        )?;
        if let Some(id) = self
            .desktop
            .ubuntu
            .as_ref()
            .and_then(|u| u.integrate_desktop.as_ref())
            .and_then(|d| d.desktop_file_id.as_deref())
        {
            if !id.ends_with(".desktop")
                || id.contains('/')
                || id.contains('\\')
                || id.contains("..")
            {
                bail!(
                    "installer.desktop.ubuntu.integrateDesktop.desktopFileId: expected a file name ending in .desktop, got {id:?}"
                );
            }
        }
        if let Some(cli) = &self.desktop.cli {
            each_one_of(
                "installer.desktop.cli.completions",
                &cli.completions,
                &["bash", "zsh", "fish", "powershell"],
            )?;
            if let Some(name) = &cli.name
                && !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            {
                bail!(
                    "installer.desktop.cli.name: {name:?} is not a command name (letters, digits, \"-\", \"_\", \".\")"
                );
            }
        }
        for companion in &self.desktop.companions {
            if companion.name.is_empty()
                || companion.name.contains('/')
                || companion.name.contains('\\')
            {
                bail!(
                    "installer.desktop.companions.name: expected a file name, got {:?}",
                    companion.name
                );
            }
            app_relative("installer.desktop.companions.bin", &companion.bin)?;
        }
        if let Some(dirs) = &self.desktop.user_data_dirs {
            for (label, paths) in [
                ("windows", &dirs.windows),
                ("macos", &dirs.macos),
                ("ubuntu", &dirs.ubuntu),
            ] {
                if let Some(paths) = paths {
                    for path in paths.paths() {
                        if path.is_empty() {
                            bail!("installer.desktop.userDataDirs.{label}: a path is empty");
                        }
                    }
                }
            }
        }
        if let Some(ios) = &self.mobile.ios {
            if let Some(id) = &ios.app_store_id
                && (id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()))
            {
                bail!("installer.mobile.ios.appStoreId: expected digits, got {id:?}");
            }
            if let Some(url) = &ios.test_flight_url
                && !url.starts_with("https://")
            {
                bail!("installer.mobile.ios.testFlightUrl: {url:?} is not an https:// URL");
            }
        }
        if let Some(display) = &self.web.display {
            one_of(
                "installer.web.display",
                display,
                &["standalone", "fullscreen", "minimal-ui", "browser"],
            )?;
        }
        if let Some(sri) = &self.web.sri {
            one_of("installer.web.sri", sri, &["sha256", "sha384", "sha512"])?;
        }
        each_one_of(
            "installer.tui.installers",
            &self.tui.installers,
            &["shell", "powershell", "homebrew", "scoop"],
        )?;
        Ok(())
    }
}

/// Windows user-data paths from `installer`, expanded later by the setup plan.
pub(crate) fn windows_user_data_dirs(installer: &InstallerConfig) -> Vec<String> {
    installer
        .desktop
        .user_data_dirs
        .as_ref()
        .and_then(|dirs| dirs.windows.as_ref())
        .map(|paths| paths.paths().into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}
