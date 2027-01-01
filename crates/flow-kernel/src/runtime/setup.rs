//! `@intacht/flow/setup`: host setup and uninstaller bridge for
//! self-extracting Windows `Setup.exe` installers (`FLOWSTP1`).

use std::sync::{OnceLock, RwLock};

use crate::element::{JsError, JsObject, module};

/// Metadata about the active setup package and existing installation.
#[derive(Debug, Clone, Default, PartialEq, Eq, JsObject)]
#[non_exhaustive]
pub struct SetupInfo {
    /// Display name of the application.
    pub name: String,
    /// Application id (`flow.json` `id`).
    pub id: String,
    /// Version being installed or uninstalled.
    pub version: String,
    /// Default target install directory.
    pub default_install_dir: String,
    /// Whether the app is already installed on this machine.
    pub installed: bool,
    /// Currently installed version if known, else empty.
    pub installed_version: String,
    /// Default Start Menu shortcut preference.
    pub start_menu: bool,
    /// Default Desktop shortcut preference.
    pub desktop: bool,
    /// Optional CLI command name (`""` when none).
    pub cli_name: String,
    /// Default `PATH` registration preference.
    pub register_path: bool,
    /// Whether the `FLOWSTP1` payload carried a valid Ed25519 signature.
    pub signed: bool,
    /// `"install"` or `"uninstall"`.
    pub mode: String,
}

/// Options passed to `Setup.run(options)`.
#[derive(Debug, Clone, Default, PartialEq, Eq, JsObject)]
#[non_exhaustive]
pub struct SetupRunOptions {
    /// `"install"`, `"repair"`, `"uninstallKeepData"`, or `"uninstallClean"`.
    pub action: String,
    /// Custom install directory override (optional).
    pub install_dir: Option<String>,
    /// Override Start Menu shortcut creation (optional).
    pub start_menu: Option<bool>,
    /// Override Desktop shortcut creation (optional).
    pub desktop: Option<bool>,
    /// Override `PATH` registration (optional).
    pub register_path: Option<bool>,
}

/// Result returned by `Setup.run(options)`.
#[derive(Debug, Clone, Default, PartialEq, Eq, JsObject)]
#[non_exhaustive]
pub struct SetupResult {
    /// Whether the setup action succeeded.
    pub ok: bool,
    /// Action that ran.
    pub action: String,
    /// Final install directory.
    pub install_dir: String,
    /// Full path to the installed app executable (empty on uninstall).
    pub exe_path: String,
    /// Human-readable status or error summary.
    pub message: String,
}

/// Platform host implementation registered by `flow-windows-app` when running
/// a `FLOWSTP1` setup executable.
pub trait SetupBackend: Send + Sync {
    /// Returns metadata about the setup package and current install state.
    fn info(&self) -> Result<SetupInfo, String>;
    /// Executes the requested install, repair, or uninstall action.
    fn run(&self, options: SetupRunOptions) -> Result<SetupResult, String>;
    /// Launches the installed application and exits the setup host.
    fn launch(&self) -> Result<(), String>;
    /// Closes the setup host window.
    fn close(&self) -> Result<(), String>;
}

static BACKEND: OnceLock<RwLock<Option<Box<dyn SetupBackend>>>> = OnceLock::new();

fn backend_slot() -> &'static RwLock<Option<Box<dyn SetupBackend>>> {
    BACKEND.get_or_init(|| RwLock::new(None))
}

/// Registers the active setup backend for `@intacht/flow/setup`.
pub fn set_backend(backend: Box<dyn SetupBackend>) {
    if let Ok(mut guard) = backend_slot().write() {
        *guard = Some(backend);
    }
}

fn setup_error(code: &str, message: impl Into<String>) -> JsError {
    JsError::Error(message.into()).with_code(code)
}

/// The host setup controller (`@intacht/flow/setup`).
#[module]
pub(crate) struct Setup;

#[module]
impl Setup {
    /// Returns metadata about the running `Setup.exe` payload, or `null` when
    /// not running inside a setup executable.
    pub(crate) async fn info() -> Result<Option<SetupInfo>, JsError> {
        let guard = backend_slot()
            .read()
            .map_err(|_| setup_error("ERR_INTERNAL", "setup backend lock poisoned"))?;
        match guard.as_ref() {
            Some(backend) => backend
                .info()
                .map(Some)
                .map_err(|e| setup_error("ERR_SETUP_INFO", e)),
            None => Ok(None),
        }
    }

    /// Runs the requested setup action (`"install"`, `"repair"`,
    /// `"uninstallKeepData"`, or `"uninstallClean"`).
    pub(crate) async fn run(options: SetupRunOptions) -> Result<SetupResult, JsError> {
        let guard = backend_slot()
            .read()
            .map_err(|_| setup_error("ERR_INTERNAL", "setup backend lock poisoned"))?;
        let Some(backend) = guard.as_ref() else {
            return Err(setup_error(
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                "Setup.run is only available inside a Flow Setup executable",
            ));
        };
        backend
            .run(options)
            .map_err(|e| setup_error("ERR_SETUP_RUN", e))
    }

    /// Launches the installed application and closes the setup window.
    pub(crate) async fn launch() -> Result<(), JsError> {
        let guard = backend_slot()
            .read()
            .map_err(|_| setup_error("ERR_INTERNAL", "setup backend lock poisoned"))?;
        let Some(backend) = guard.as_ref() else {
            return Err(setup_error(
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                "Setup.launch is only available inside a Flow Setup executable",
            ));
        };
        backend
            .launch()
            .map_err(|e| setup_error("ERR_SETUP_LAUNCH", e))
    }

    /// Closes the setup window.
    pub(crate) async fn close() -> Result<(), JsError> {
        let guard = backend_slot()
            .read()
            .map_err(|_| setup_error("ERR_INTERNAL", "setup backend lock poisoned"))?;
        let Some(backend) = guard.as_ref() else {
            return Err(setup_error(
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                "Setup.close is only available inside a Flow Setup executable",
            ));
        };
        backend
            .close()
            .map_err(|e| setup_error("ERR_SETUP_CLOSE", e))
    }
}
