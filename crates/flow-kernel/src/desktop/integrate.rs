//! Per-user Linux desktop integration: an XDG desktop entry, a hicolor
//! icon, a `~/.local/bin` symlink, and an optional `systemd --user` unit.
//!
//! Paths come from the caller (`HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`
//! in the JS method) so a test can use a temp directory.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where the per-user files go.
#[derive(Debug, Clone)]
pub struct Roots {
    /// `XDG_DATA_HOME`, or `~/.local/share`.
    pub data_home: PathBuf,
    /// `XDG_CONFIG_HOME`, or `~/.config`.
    pub config_home: PathBuf,
    /// `~/.local/bin`.
    pub bin_dir: PathBuf,
}

impl Roots {
    /// The XDG layout under `home`, with `data_home` and `config_home`
    /// overriding the defaults when the environment set them.
    pub fn under(home: &Path, data_home: Option<&Path>, config_home: Option<&Path>) -> Self {
        Self {
            data_home: data_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".local/share")),
            config_home: config_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".config")),
            bin_dir: home.join(".local/bin"),
        }
    }
}

/// What `integrateDesktop()` writes.
#[derive(Debug, Clone)]
pub struct Spec {
    /// Application id, also the icon name and the default unit name.
    pub app_id: String,
    /// Name shown in the menu.
    pub name: String,
    /// Absolute path of the program `Exec` and the CLI symlink point at.
    pub exec: PathBuf,
    /// Command name in `~/.local/bin`. Absent: no symlink.
    pub cli_name: Option<String>,
    /// `com.example.app.desktop`. Absent: `<app_id>.desktop`.
    pub desktop_file_id: Option<String>,
    /// Also write `systemd --user` unit.
    pub systemd_user_service: bool,
    /// PNG bytes for the hicolor icon. Absent: no icon file.
    pub icon_png: Option<Vec<u8>>,
}

/// `integrateDesktop()` writes files only on Linux.
pub fn supported(os: &str) -> bool {
    os == "linux"
}

/// Writes the desktop entry, icon, CLI symlink, and unit. A second call
/// with the same spec replaces those files and leaves a correct symlink.
pub fn apply(os: &str, spec: &Spec, roots: &Roots) -> Result<Vec<PathBuf>, String> {
    if !supported(os) {
        return Err("integrateDesktop() is available on Linux".into());
    }
    check(spec)?;
    let mut wrote = Vec::new();
    let desktop_id = desktop_id(spec);
    let applications = roots.data_home.join("applications");
    fs::create_dir_all(&applications).map_err(|error| error.to_string())?;
    let desktop = applications.join(&desktop_id);
    fs::write(&desktop, desktop_entry(spec)).map_err(|error| error.to_string())?;
    wrote.push(desktop);

    if let Some(png) = &spec.icon_png {
        let icons = roots.data_home.join("icons/hicolor/256x256/apps");
        fs::create_dir_all(&icons).map_err(|error| error.to_string())?;
        let icon = icons.join(format!("{}.png", spec.app_id));
        fs::write(&icon, png).map_err(|error| error.to_string())?;
        wrote.push(icon);
    }

    if let Some(name) = &spec.cli_name {
        let link = crate::desktop::lifecycle::install_cli_symlink(
            "linux",
            &roots.bin_dir,
            name,
            &spec.exec,
        )?;
        wrote.push(link);
    }

    if spec.systemd_user_service {
        let units = roots.config_home.join("systemd/user");
        fs::create_dir_all(&units).map_err(|error| error.to_string())?;
        let unit = units.join(format!("{}.service", spec.app_id));
        fs::write(&unit, unit_text(spec)).map_err(|error| error.to_string())?;
        wrote.push(unit);
    }
    Ok(wrote)
}

/// Removes the files [`apply`] writes. Missing files are not an error.
pub fn uninstall(os: &str, spec: &Spec, roots: &Roots) -> Result<(), String> {
    remove(os, spec, roots, false)
}

/// [`uninstall`], and also the app's data directory under `XDG_DATA_HOME`.
pub fn purge(os: &str, spec: &Spec, roots: &Roots) -> Result<(), String> {
    remove(os, spec, roots, true)
}

fn remove(os: &str, spec: &Spec, roots: &Roots, purge_data: bool) -> Result<(), String> {
    if !supported(os) {
        return Err("integrateDesktop() is available on Linux".into());
    }
    check(spec)?;
    let desktop_id = desktop_id(spec);
    let mut paths = vec![
        roots.data_home.join("applications").join(&desktop_id),
        roots
            .data_home
            .join("icons/hicolor/256x256/apps")
            .join(format!("{}.png", spec.app_id)),
        roots
            .config_home
            .join("systemd/user")
            .join(format!("{}.service", spec.app_id)),
    ];
    if let Some(name) = &spec.cli_name {
        paths.push(roots.bin_dir.join(name));
    }
    if purge_data {
        paths.push(roots.data_home.join(&spec.app_id));
    }
    for path in paths {
        if path.symlink_metadata().is_err() {
            continue;
        }
        if path.is_dir() && !path.is_symlink() {
            fs::remove_dir_all(&path).map_err(|error| error.to_string())?;
        } else {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn check(spec: &Spec) -> Result<(), String> {
    if !file_id(&spec.app_id) {
        return Err(format!(
            "integrateDesktop(): {:?} is not an application id",
            spec.app_id
        ));
    }
    if spec.name.is_empty() || spec.name.chars().any(|c| c == '\n' || c == '\r') {
        return Err("integrateDesktop(): the name must be one line".into());
    }
    if spec.exec.as_os_str().is_empty() {
        return Err("integrateDesktop(): exec is empty".into());
    }
    if let Some(name) = &spec.cli_name
        && !file_id(name)
    {
        return Err(format!(
            "integrateDesktop(): {name:?} is not a command name"
        ));
    }
    if let Some(id) = &spec.desktop_file_id
        && (!id.ends_with(".desktop") || id.contains('/') || id.contains('\\') || id.contains(".."))
    {
        return Err(format!(
            "integrateDesktop(): {id:?} is not a desktop file id"
        ));
    }
    Ok(())
}

fn file_id(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn desktop_id(spec: &Spec) -> String {
    spec.desktop_file_id
        .clone()
        .unwrap_or_else(|| format!("{}.desktop", spec.app_id))
}

fn desktop_entry(spec: &Spec) -> String {
    let exec = spec.exec.display();
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={exec}\nIcon={}\nTerminal=false\nCategories=Utility;\n",
        spec.name, spec.app_id
    )
}

fn unit_text(spec: &Spec) -> String {
    format!(
        "[Unit]\nDescription={}\n\n[Service]\nType=simple\nExecStart={}\n\n[Install]\nWantedBy=default.target\n",
        spec.name,
        spec.exec.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flow-xdg-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spec(exec: PathBuf) -> Spec {
        Spec {
            app_id: "com.example.pal".into(),
            name: "Pal".into(),
            exec,
            cli_name: Some("pal".into()),
            desktop_file_id: Some("com.example.pal.desktop".into()),
            systemd_user_service: true,
            icon_png: Some(b"\x89PNG".to_vec()),
        }
    }

    #[test]
    fn integrate_is_idempotent_and_uninstall_clears_it() {
        let home = scratch("home");
        let data = home.join("xdg-data");
        let config = home.join("xdg-config");
        let roots = Roots::under(&home, Some(&data), Some(&config));
        let exec = home.join("opt/pal");
        fs::create_dir_all(exec.parent().unwrap()).unwrap();
        fs::write(&exec, b"bin").unwrap();
        let spec = spec(exec.clone());
        let err = apply("macos", &spec, &roots).unwrap_err();
        assert!(err.contains("Linux"), "{err}");
        assert!(!data.exists());

        let first = apply("linux", &spec, &roots).unwrap();
        let second = apply("linux", &spec, &roots).unwrap();
        assert_eq!(first, second);
        let desktop =
            fs::read_to_string(data.join("applications/com.example.pal.desktop")).unwrap();
        assert!(desktop.contains("Name=Pal"));
        assert!(desktop.contains(&format!("Exec={}", exec.display())));
        assert_eq!(
            fs::read(data.join("icons/hicolor/256x256/apps/com.example.pal.png")).unwrap(),
            b"\x89PNG"
        );
        assert_eq!(fs::read_link(home.join(".local/bin/pal")).unwrap(), exec);
        let unit = fs::read_to_string(config.join("systemd/user/com.example.pal.service")).unwrap();
        assert!(unit.contains("WantedBy=default.target"));

        uninstall("linux", &spec, &roots).unwrap();
        assert!(!data.join("applications/com.example.pal.desktop").exists());
        assert!(
            !data
                .join("icons/hicolor/256x256/apps/com.example.pal.png")
                .exists()
        );
        assert!(!home.join(".local/bin/pal").exists());
        assert!(!config.join("systemd/user/com.example.pal.service").exists());
        uninstall("linux", &spec, &roots).unwrap();

        apply("linux", &spec, &roots).unwrap();
        let data_dir = data.join("com.example.pal");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("state"), b"keep").unwrap();
        uninstall("linux", &spec, &roots).unwrap();
        assert!(data_dir.join("state").is_file());
        purge("linux", &spec, &roots).unwrap();
        assert!(!data_dir.exists());
        let _ = fs::remove_dir_all(&home);
    }
}
