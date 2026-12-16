//! In-app desktop integration for a Linux host.
//!
//! The files are the kernel's ([`flow_kernel::desktop::integrate`]). This
//! module is what a host calls with the process environment: `HOME`,
//! `XDG_DATA_HOME`, and `XDG_CONFIG_HOME`.

use std::path::{Path, PathBuf};

use flow_kernel::desktop::integrate::{Roots, Spec};

/// Registers `spec` for the current user and returns the paths written.
pub fn integrate_desktop(spec: &Spec) -> Result<Vec<PathBuf>, String> {
    flow_kernel::desktop::integrate::apply("linux", spec, &roots_from_env()?)
}

/// Removes the files [`integrate_desktop`] wrote.
pub fn uninstall_desktop(spec: &Spec) -> Result<(), String> {
    flow_kernel::desktop::integrate::uninstall("linux", spec, &roots_from_env()?)
}

/// [`uninstall_desktop`], and the app's data directory under `XDG_DATA_HOME`.
pub fn purge_desktop(spec: &Spec) -> Result<(), String> {
    flow_kernel::desktop::integrate::purge("linux", spec, &roots_from_env()?)
}

fn roots_from_env() -> Result<Roots, String> {
    let home =
        std::env::var_os("HOME").ok_or_else(|| "integrateDesktop(): HOME is not set".to_owned())?;
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    Ok(Roots::under(
        Path::new(&home),
        data.as_deref(),
        config.as_deref(),
    ))
}
