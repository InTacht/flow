//! Desktop lifecycle that does not need a window: moving a macOS bundle
//! into an Applications folder, a user-level CLI symlink, and which
//! operating systems can offer a login item or the trash.
//!
//! The file operations take explicit directories so tests never touch
//! `/Applications` or the real home directory. The JS methods pass the
//! host's own paths after the operating-system check.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// `moveToApplications()` moves a bundle only on macOS.
pub fn move_supported(os: &str) -> bool {
    os == "macos"
}

/// `installCliSymlink()` creates a symlink on macOS and Linux.
pub fn cli_supported(os: &str) -> bool {
    matches!(os, "macos" | "linux")
}

/// Login items exist on the desktops. iOS, Android, and the web do not.
pub fn login_item_supported(os: &str) -> bool {
    matches!(os, "macos" | "linux" | "windows")
}

/// The trash exists on the desktops.
pub fn trash_supported(os: &str) -> bool {
    matches!(os, "macos" | "linux" | "windows")
}

/// Moves `bundle` into `system` (the machine Applications folder). When
/// that folder cannot take it and `allow_user` is set, moves it into
/// `user` instead. A bundle that already lives in either folder stays
/// where it is.
pub fn move_to_applications(
    os: &str,
    bundle: &Path,
    system: &Path,
    user: Option<&Path>,
    allow_user: bool,
) -> Result<PathBuf, String> {
    if !move_supported(os) {
        return Err("moveToApplications() is available on macOS".into());
    }
    if !bundle.is_dir() {
        return Err(format!(
            "moveToApplications(): {} is not an app bundle",
            bundle.display()
        ));
    }
    let name = bundle
        .file_name()
        .ok_or_else(|| "moveToApplications(): the bundle has no name".to_owned())?;
    if inside(bundle, system) || user.is_some_and(|dir| inside(bundle, dir)) {
        return Ok(bundle.to_path_buf());
    }
    match place(bundle, &system.join(name)) {
        Ok(path) => Ok(path),
        Err(system_error) if allow_user => {
            let Some(user) = user else {
                return Err(system_error);
            };
            place(bundle, &user.join(name))
                .map_err(|user_error| format!("{system_error}; user Applications: {user_error}"))
        }
        Err(system_error) => Err(system_error),
    }
}

/// Points `bin_dir/name` at `target`. A second call with the same target
/// leaves the link in place. A link that points somewhere else is replaced.
pub fn install_cli_symlink(
    os: &str,
    bin_dir: &Path,
    name: &str,
    target: &Path,
) -> Result<PathBuf, String> {
    if !cli_supported(os) {
        return Err("installCliSymlink() is available on macOS and Linux".into());
    }
    if !command_name(name) {
        return Err(format!(
            "installCliSymlink(): {name:?} is not a command name"
        ));
    }
    fs::create_dir_all(bin_dir).map_err(|error| error.to_string())?;
    let link = bin_dir.join(name);
    if link.symlink_metadata().is_ok() {
        if fs::read_link(&link).ok().as_deref() == Some(target) {
            return Ok(link);
        }
        fs::remove_file(&link).map_err(|error| error.to_string())?;
    }
    symlink(target, &link)?;
    Ok(link)
}

fn inside(path: &Path, dir: &Path) -> bool {
    path.starts_with(dir)
}

fn place(from: &Path, to: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    if to.exists() {
        return Err(format!(
            "moveToApplications(): {} already exists",
            to.display()
        ));
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(to.to_path_buf()),
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_dir(from, to)?;
            fs::remove_dir_all(from).map_err(|error| error.to_string())?;
            Ok(to.to_path_buf())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(from).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let dest = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), &dest).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn command_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\'])
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn symlink(target: &Path, link: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).map_err(|error| error.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = (target, link);
        Err("installCliSymlink() needs a Unix symlink".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("flow-lifecycle-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn other_systems_refuse_a_move_and_macos_moves_once() {
        let dir = scratch("move");
        let bundle = dir.join("src/Pal.app");
        fs::create_dir_all(bundle.join("Contents")).unwrap();
        fs::write(bundle.join("Contents/Info.plist"), b"plist").unwrap();
        let system = dir.join("Applications");
        let user = dir.join("user-applications");
        let err = move_to_applications("linux", &bundle, &system, Some(&user), true).unwrap_err();
        assert!(err.contains("macOS"), "{err}");
        assert!(bundle.is_dir());

        let moved = move_to_applications("macos", &bundle, &system, Some(&user), true).unwrap();
        assert_eq!(moved, system.join("Pal.app"));
        assert!(moved.join("Contents/Info.plist").is_file());
        assert!(!bundle.exists());
        let again = move_to_applications("macos", &moved, &system, Some(&user), true).unwrap();
        assert_eq!(again, moved);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_blocked_system_folder_falls_back_to_the_user_folder() {
        let dir = scratch("fallback");
        let bundle = dir.join("src/Pal.app");
        fs::create_dir_all(&bundle).unwrap();
        let system = dir.join("not-a-directory");
        fs::write(&system, b"file").unwrap();
        let user = dir.join("Applications");
        let err = move_to_applications("macos", &bundle, &system, Some(&user), false).unwrap_err();
        assert!(bundle.is_dir(), "{err}");
        let moved = move_to_applications("macos", &bundle, &system, Some(&user), true).unwrap();
        assert_eq!(moved, user.join("Pal.app"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cli_symlink_is_idempotent_and_refused_off_unix_desktops() {
        let dir = scratch("cli");
        let target = dir.join("pal");
        fs::write(&target, b"bin").unwrap();
        let bin = dir.join("bin");
        let err = install_cli_symlink("windows", &bin, "pal", &target).unwrap_err();
        assert!(err.contains("macOS"), "{err}");
        let link = install_cli_symlink("macos", &bin, "pal", &target).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), target);
        let again = install_cli_symlink("linux", &bin, "pal", &target).unwrap();
        assert_eq!(again, link);
        assert!(install_cli_symlink("macos", &bin, "../pal", &target).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn login_and_trash_follow_the_desktop() {
        assert!(login_item_supported("macos"));
        assert!(login_item_supported("linux"));
        assert!(!login_item_supported("ios"));
        assert!(trash_supported("windows"));
        assert!(!trash_supported("android"));
        assert!(!move_supported("linux"));
    }
}
