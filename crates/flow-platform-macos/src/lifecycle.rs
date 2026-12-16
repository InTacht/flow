//! macOS app lifecycle for a running bundle: move it into Applications,
//! point a CLI name at it, and record that the login item and the trash
//! are this platform's ([`flow_platform_macos::login_item`],
//! `Application.moveToTrash`).
//!
//! The file moves live in `flow_kernel::desktop::lifecycle` so the same
//! steps are tested off macOS. Here they use `/Applications` and
//! `~/Applications`.

use std::path::{Path, PathBuf};

/// Moves `bundle` into `/Applications`, or `~/Applications` when
/// `allow_user` is set and the system folder cannot take it.
pub fn move_to_applications(bundle: &Path, allow_user: bool) -> Result<PathBuf, String> {
    let user = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
    flow_kernel::desktop::lifecycle::move_to_applications(
        "macos",
        bundle,
        Path::new("/Applications"),
        user.as_deref(),
        allow_user,
    )
}

/// Points `~/.local/bin/<name>` at `target`.
pub fn install_cli_symlink(name: &str, target: &Path) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| "installCliSymlink(): HOME is not set".to_owned())?;
    flow_kernel::desktop::lifecycle::install_cli_symlink(
        "macos",
        &PathBuf::from(home).join(".local/bin"),
        name,
        target,
    )
}

/// The login item is `SMAppService` ([`crate::login_item`]). This reports
/// that macOS is one of the systems that has one.
pub fn login_item_supported() -> bool {
    flow_kernel::desktop::lifecycle::login_item_supported("macos")
}
