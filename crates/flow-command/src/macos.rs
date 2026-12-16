//! macOS disk image layout (`flow package --target macos --format dmg`).
//!
//! The staging directory, AppleScript, and JSON descriptor are pure files,
//! so every host can build and check them. `hdiutil` runs on macOS and
//! turns that directory into the `.dmg`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, bail};

/// Layout from `flow.json` `installer.desktop.macos.dmg`.
#[derive(Debug, Clone)]
pub(crate) struct DmgLayout {
    /// Volume name and the `.app` name without the suffix.
    pub(crate) name: String,
    /// Background image inside the app, when set.
    pub(crate) background: Option<PathBuf>,
    /// Window width and height. Default 640 by 400.
    pub(crate) window_size: (u32, u32),
    /// The `.app` icon's position. Default (140, 180).
    pub(crate) app_icon_pos: (i64, i64),
    /// The Applications link's position. Default (480, 180).
    pub(crate) applications_link_pos: (i64, i64),
}

impl DmgLayout {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            background: None,
            window_size: (640, 400),
            app_icon_pos: (140, 180),
            applications_link_pos: (480, 180),
        }
    }
}

/// JSON the tests and the Finder script share.
pub(crate) fn descriptor(layout: &DmgLayout) -> String {
    let background = layout
        .background
        .as_ref()
        .map(|_| ".background/background.png")
        .unwrap_or("");
    format!(
        "{{\n  \"volume\": \"{}\",\n  \"windowSize\": [{}, {}],\n  \"appIconPos\": [{}, {}],\n  \"applicationsLinkPos\": [{}, {}],\n  \"background\": \"{background}\",\n  \"items\": [\"{}.app\", \"Applications\"]\n}}\n",
        json_escape(&layout.name),
        layout.window_size.0,
        layout.window_size.1,
        layout.app_icon_pos.0,
        layout.app_icon_pos.1,
        layout.applications_link_pos.0,
        layout.applications_link_pos.1,
        json_escape(&layout.name),
    )
}

/// Finder script that places the `.app` and the Applications alias.
pub(crate) fn apple_script(layout: &DmgLayout) -> String {
    let (width, height) = layout.window_size;
    let (app_x, app_y) = layout.app_icon_pos;
    let (link_x, link_y) = layout.applications_link_pos;
    let volume = layout.name.replace('"', "\\\"");
    let app = format!("{volume}.app");
    let background = if layout.background.is_some() {
        "    set background picture of viewOptions to file \".background:background.png\"\n"
    } else {
        ""
    };
    format!(
        "tell application \"Finder\"\n\
         \ttell disk \"{volume}\"\n\
         \t\topen\n\
         \t\tset current view of container window to icon view\n\
         \t\tset toolbar visible of container window to false\n\
         \t\tset statusbar visible of container window to false\n\
         \t\tset the bounds of container window to {{100, 100, {right}, {bottom}}}\n\
         \t\tset viewOptions to the icon view options of container window\n\
         \t\tset arrangement of viewOptions to not arranged\n\
         \t\tset icon size of viewOptions to 128\n\
         {background}\
         \t\tset position of item \"{app}\" of container window to {{{app_x}, {app_y}}}\n\
         \t\tset position of item \"Applications\" of container window to {{{link_x}, {link_y}}}\n\
         \t\tclose\n\
         \t\topen\n\
         \t\tupdate without registering applications\n\
         \tend tell\n\
         end tell\n",
        right = 100 + width,
        bottom = 100 + height,
    )
}

/// Arguments `hdiutil create` takes for this layout.
pub(crate) fn hdiutil_args(layout: &DmgLayout, source: &Path, image: &Path) -> Vec<String> {
    vec![
        "create".into(),
        "-volname".into(),
        layout.name.clone(),
        "-srcfolder".into(),
        source.display().to_string(),
        "-ov".into(),
        "-format".into(),
        "UDZO".into(),
        image.display().to_string(),
    ]
}

/// Stages the `.app`, the `/Applications` symlink, the background, and the
/// layout files under `dir`.
pub(crate) fn stage(dir: &Path, app: &Path, layout: &DmgLayout) -> anyhow::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::create_dir_all(dir)?;
    let staged = dir.join(format!("{}.app", layout.name));
    copy_dir(app, &staged).with_context(|| format!("stage {}", app.display()))?;
    link_applications(&dir.join("Applications"))?;
    if let Some(background) = &layout.background {
        let folder = dir.join(".background");
        fs::create_dir_all(&folder)?;
        fs::copy(background, folder.join("background.png"))
            .with_context(|| format!("copy {}", background.display()))?;
    }
    fs::write(dir.join("layout.json"), descriptor(layout))?;
    fs::write(dir.join("layout.applescript"), apple_script(layout))?;
    Ok(())
}

/// Runs `hdiutil` on macOS. Other hosts keep the staged layout and report
/// that the image itself is produced on macOS.
pub(crate) fn create_image(dir: &Path, layout: &DmgLayout, image: &Path) -> anyhow::Result<()> {
    if !cfg!(target_os = "macos") {
        bail!(
            "hdiutil creates {} on macOS; the layout is in {}",
            image.display(),
            dir.display()
        );
    }
    let args = hdiutil_args(layout, dir, image);
    let output = Command::new("hdiutil")
        .args(&args)
        .output()
        .context("run hdiutil")?;
    if !output.status.success() {
        bail!(
            "hdiutil failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn link_applications(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/Applications", path).context("link Applications")?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, "/Applications\n").context("record the Applications link")?;
        Ok(())
    }
}

fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else if kind.is_symlink() {
            let target = fs::read_link(entry.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &dest)?;
            #[cfg(not(unix))]
            fs::write(&dest, target.to_string_lossy().as_bytes())?;
        } else {
            fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

fn json_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_and_script_place_the_app_and_applications() {
        let mut layout = DmgLayout::new("Pal");
        layout.window_size = (660, 420);
        layout.app_icon_pos = (180, 200);
        layout.applications_link_pos = (480, 200);
        layout.background = Some(PathBuf::from("assets/background.png"));
        let json = descriptor(&layout);
        assert!(json.contains("\"windowSize\": [660, 420]"), "{json}");
        assert!(json.contains("\"appIconPos\": [180, 200]"), "{json}");
        assert!(
            json.contains("\"applicationsLinkPos\": [480, 200]"),
            "{json}"
        );
        assert!(json.contains("Pal.app"), "{json}");
        let script = apple_script(&layout);
        assert!(
            script.contains("set position of item \"Pal.app\""),
            "{script}"
        );
        assert!(script.contains("{180, 200}"), "{script}");
        assert!(script.contains("{480, 200}"), "{script}");
        assert!(script.contains(".background:background.png"), "{script}");
        let args = hdiutil_args(&layout, Path::new("stage"), Path::new("Pal.dmg"));
        assert_eq!(args[0], "create");
        assert!(args.iter().any(|arg| arg == "UDZO"));
        assert_eq!(args.last().map(String::as_str), Some("Pal.dmg"));
    }

    #[test]
    fn stage_links_applications_and_writes_the_layout() {
        let dir = std::env::temp_dir().join(format!("flow-dmg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let app = dir.join("src.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        fs::write(app.join("Contents/Info.plist"), b"plist").unwrap();
        let background = dir.join("bg.png");
        fs::write(&background, b"png").unwrap();
        let mut layout = DmgLayout::new("Pal");
        layout.background = Some(background);
        let stage_dir = dir.join("stage");
        stage(&stage_dir, &app, &layout).unwrap();
        assert!(stage_dir.join("Pal.app/Contents/Info.plist").is_file());
        assert_eq!(
            fs::read(stage_dir.join(".background/background.png")).unwrap(),
            b"png"
        );
        let layout_json = fs::read_to_string(stage_dir.join("layout.json")).unwrap();
        assert!(layout_json.contains("Applications"), "{layout_json}");
        #[cfg(unix)]
        assert_eq!(
            fs::read_link(stage_dir.join("Applications")).unwrap(),
            Path::new("/Applications")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
