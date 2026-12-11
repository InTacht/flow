//! `flow native`: the iOS and Android host projects of an app.
//!
//! `flow native add` writes an Xcode project (`ios/`) and a Gradle project
//! (`android/`) next to the app's `flow.json`, from the templates in
//! `templates/native/` (built into this binary). They are the app's own from
//! then on: add native SDKs, components and handlers there.
//!
//! `flow native build ios|android` fills them and builds them:
//!
//! 1. the engine: `FlowEngine.xcframework` (Debug: `FlowEngineDev`) into
//!    `ios/Frameworks/`, `flow.aar` and `flow-dev.aar` into `android/app/libs/`,
//!    from the engine's embed build (`cargo xtask ios-embed` / `android-embed`,
//!    run once when missing);
//! 2. the app's bundle (`flow build`) into `ios/flow/` or
//!    `android/app/src/main/assets/flow/`;
//! 3. the roots that signed updates must chain to (flow.json
//!    `updater.packages.roots`) into `flow-roots.txt` beside it;
//! 4. `xcodebuild` or `gradlew`, with the version and build from flow.json.
//!
//! The hosts run the app with the engine's embedding API (`FlowAppView`,
//! `FlowView`): a dev server in debug builds when asked (`--dev`), else a
//! verified signed package the app downloaded, else the shipped bundle
//! (`FlowUpdates` in each template).

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, bail};
use clap::{Subcommand, ValueEnum};
use serde_json::Value;

/// The dev server `--dev` hosts connect to: `flow dev`'s default port,
/// reached over `adb reverse` on Android and directly from the simulator.
const DEV_SERVER: &str = "ws://127.0.0.1:8790/ws";

#[derive(Clone, Subcommand)]
pub(crate) enum NativeCmd {
    /// Add the iOS and Android host projects (`ios/`, `android/`) to an app.
    Add {
        /// The app's directory (with `flow.json`).
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Only this platform.
        #[arg(long, value_enum)]
        platform: Option<Platform>,
        /// Overwrite a host project that is already there.
        #[arg(long)]
        force: bool,
    },
    /// Build an app's host project: the engine, the app's bundle and the
    /// native app (`xcodebuild` or Gradle).
    Build {
        /// `ios` or `android`.
        #[arg(value_enum)]
        platform: Platform,
        /// The app's directory (with `flow.json`).
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Release build (minified bundle, the engine without development support).
        #[arg(long)]
        release: bool,
        /// Debug build that loads from `flow dev` (start it with `flow dev <app> --server-only`).
        #[arg(long, conflicts_with = "release")]
        dev: bool,
        /// iOS: build for a device instead of the simulator (the default for debug builds).
        #[arg(long)]
        device: bool,
        /// Install and start the app: on the booted simulator, or the Android
        /// device or emulator `adb` sees (`ANDROID_SERIAL` picks one).
        #[arg(long)]
        run: bool,
        /// Build the engine's embed libraries again first.
        #[arg(long)]
        rebuild_engine: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Platform {
    Ios,
    Android,
}

impl Platform {
    fn dir(self) -> &'static str {
        match self {
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }
}

/// One template file: its path under `templates/native/<platform>/`, its
/// contents, and whether placeholders are filled in (text) and it is
/// executable.
struct File {
    path: &'static str,
    bytes: &'static [u8],
    text: bool,
    executable: bool,
}

macro_rules! file {
    ($platform:literal, $path:literal) => {
        file!($platform, $path, text = true, executable = false)
    };
    ($platform:literal, $path:literal, text = $text:expr_2021, executable = $exec:expr_2021) => {
        File {
            path: $path,
            bytes: include_bytes!(concat!("../templates/native/", $platform, "/", $path)),
            text: $text,
            executable: $exec,
        }
    };
}

const ANDROID: &[File] = &[
    file!("android", ".gitignore"),
    file!("android", "build.gradle"),
    file!("android", "settings.gradle"),
    file!("android", "gradle.properties"),
    file!("android", "gradlew", text = false, executable = true),
    file!("android", "gradlew.bat", text = false, executable = false),
    file!(
        "android",
        "gradle/wrapper/gradle-wrapper.jar",
        text = false,
        executable = false
    ),
    file!(
        "android",
        "gradle/wrapper/gradle-wrapper.properties",
        text = false,
        executable = false
    ),
    file!("android", "app/build.gradle"),
    file!("android", "app/proguard-rules.pro"),
    file!("android", "app/src/main/AndroidManifest.xml"),
    file!("android", "app/src/main/java/flow/host/MainActivity.java"),
    file!("android", "app/src/main/java/flow/host/FlowUpdates.java"),
    file!("android", "app/src/main/res/values/strings.xml"),
    file!("android", "app/src/main/res/values/styles.xml"),
    file!("android", "app/src/main/res/values-night/styles.xml"),
];

const IOS: &[File] = &[
    file!("ios", ".gitignore"),
    file!("ios", "App.xcodeproj/project.pbxproj"),
    file!("ios", "App.xcodeproj/xcshareddata/xcschemes/App.xcscheme"),
    file!("ios", "App/AppDelegate.swift"),
    file!("ios", "App/SceneDelegate.swift"),
    file!("ios", "App/FlowViewController.swift"),
    file!("ios", "App/FlowUpdates.swift"),
    file!("ios", "App/Info.plist"),
    file!("ios", "App/Assets.xcassets/Contents.json"),
    file!(
        "ios",
        "App/Assets.xcassets/AppIcon.appiconset/Contents.json"
    ),
];

fn files(platform: Platform) -> &'static [File] {
    match platform {
        Platform::Ios => IOS,
        Platform::Android => ANDROID,
    }
}

pub(crate) fn run(root: &Path, cmd: NativeCmd) -> anyhow::Result<()> {
    match cmd {
        NativeCmd::Add {
            dir,
            platform,
            force,
        } => {
            let platforms = match platform {
                Some(p) => vec![p],
                None => vec![Platform::Ios, Platform::Android],
            };
            add(&dir, &platforms, force)
        }
        NativeCmd::Build {
            platform,
            dir,
            release,
            dev,
            device,
            run,
            rebuild_engine,
        } => build(
            root,
            &dir,
            platform,
            &BuildOptions {
                release,
                dev,
                device,
                run,
                rebuild_engine,
            },
        ),
    }
}

/// What the templates need from `flow.json`.
#[derive(Debug, PartialEq)]
pub(crate) struct AppInfo {
    pub(crate) name: String,
    pub(crate) id: String,
    pub(crate) version: String,
    pub(crate) build: u64,
    pub(crate) schemes: Vec<String>,
    pub(crate) roots: Vec<String>,
}

impl AppInfo {
    pub(crate) fn read(dir: &Path) -> anyhow::Result<AppInfo> {
        let path = dir.join("flow.json");
        let text = fs::read_to_string(&path)
            .with_context(|| format!("{}: an app's directory has a flow.json", path.display()))?;
        let json: Value = serde_json::from_str(&text)
            .with_context(|| format!("{}: invalid JSON", path.display()))?;
        Self::from_json(&json, dir).with_context(|| path.display().to_string())
    }

    pub(crate) fn from_json(json: &Value, dir: &Path) -> anyhow::Result<AppInfo> {
        if json.get("rust").is_some() || json.get("root").is_some() {
            bail!(
                "the native hosts run TSX apps: an app with Rust crates of its own (\"rust\", \"root\") \
                 needs hosts built with them (`flow package --target ios|android`)"
            );
        }
        let id = json
            .get("id")
            .and_then(Value::as_str)
            .context("\"id\" is needed (like \"com.example.app\"): it is the iOS bundle id and the Android application id")?
            .to_owned();
        check_id(&id)?;
        let name = json
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                dir.canonicalize()
                    .ok()?
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "App".to_owned());
        let version = json
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("1.0.0")
            .to_owned();
        if !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            bail!("\"version\" {version:?}: use digits and dots, like \"1.2.0\"");
        }
        let build = json.get("build").and_then(Value::as_u64).unwrap_or(1);
        let schemes = match json.get("schemes") {
            None => Vec::new(),
            Some(value) => value
                .as_array()
                .context("\"schemes\" is a list of URL schemes")?
                .iter()
                .map(|s| {
                    let s = s
                        .as_str()
                        .context("\"schemes\" holds strings")?
                        .to_ascii_lowercase();
                    let valid = s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                        && s.chars()
                            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
                    if !valid {
                        bail!(
                            "scheme {s:?}: letters, digits, +, - and . only, starting with a letter"
                        );
                    }
                    Ok(s)
                })
                .collect::<anyhow::Result<_>>()?,
        };
        let roots = json
            .pointer("/updater/packages/roots")
            .and_then(Value::as_array)
            .map(|roots| {
                roots
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|r| r.trim().to_owned())
                    .filter(|r| !r.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Ok(AppInfo {
            name,
            id,
            version,
            build,
            schemes,
            roots,
        })
    }
}

/// An id both platforms take: dot-separated parts, each a letter then
/// letters, digits or `_` (Android's rule for application ids, which iOS
/// bundle ids accept too).
fn check_id(id: &str) -> anyhow::Result<()> {
    let parts: Vec<&str> = id.split('.').collect();
    let valid = parts.len() >= 2
        && parts.iter().all(|part| {
            part.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    if valid {
        Ok(())
    } else {
        bail!(
            "\"id\" {id:?}: use two or more dot-separated parts, each starting with a letter, \
             with letters, digits and _ (like \"com.example.app\")"
        )
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An Android string resource: XML, with the quotes and leading `@` / `?`
/// that `aapt2` reads specially escaped.
fn android_string(text: &str) -> String {
    let escaped = xml_escape(text)
        .replace('\'', "\\'")
        .replace("&quot;", "\\&quot;");
    match escaped.chars().next() {
        Some('@' | '?') => format!("\\{escaped}"),
        _ => escaped,
    }
}

fn gradle_string(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
}

/// The template's text with the app's values in place of the placeholders.
pub(crate) fn render(text: &str, app: &AppInfo) -> String {
    let android_schemes: String = app
        .schemes
        .iter()
        .map(|scheme| {
            format!(
                "            <intent-filter>\n                \
                 <action android:name=\"android.intent.action.VIEW\" />\n                \
                 <category android:name=\"android.intent.category.DEFAULT\" />\n                \
                 <category android:name=\"android.intent.category.BROWSABLE\" />\n                \
                 <data android:scheme=\"{scheme}\" />\n            \
                 </intent-filter>\n"
            )
        })
        .collect();
    let ios_schemes = if app.schemes.is_empty() {
        String::new()
    } else {
        let list: String = app
            .schemes
            .iter()
            .map(|s| format!("\t\t\t\t<string>{s}</string>\n"))
            .collect();
        format!(
            "\t\t<dict>\n\t\t\t<key>CFBundleURLName</key>\n\t\t\t<string>{}</string>\n\
             \t\t\t<key>CFBundleURLSchemes</key>\n\t\t\t<array>\n{list}\t\t\t</array>\n\t\t</dict>\n",
            app.id
        )
    };
    text.replace("__FLOW_ANDROID_SCHEMES__", &android_schemes)
        .replace("__FLOW_IOS_SCHEMES__", &ios_schemes)
        .replace("__FLOW_NAME_ANDROID__", &android_string(&app.name))
        .replace("__FLOW_NAME_XML__", &xml_escape(&app.name))
        .replace("__FLOW_NAME__", &gradle_string(&app.name))
        .replace("__FLOW_ID__", &app.id)
        .replace("__FLOW_VERSION__", &app.version)
        .replace("__FLOW_BUILD__", &app.build.to_string())
}

/// Writes the host projects of `platforms` into the app in `dir`.
pub(crate) fn add(dir: &Path, platforms: &[Platform], force: bool) -> anyhow::Result<()> {
    let app = AppInfo::read(dir)?;
    for &platform in platforms {
        let out = dir.join(platform.dir());
        if out.exists() && !force {
            bail!(
                "{} is already there (it is the app's own now); --force writes the template over it",
                out.display()
            );
        }
        write_template(&out, files(platform), &app)?;
        println!("wrote {}", out.display());
    }
    println!(
        "next: `flow native build ios {0}` or `flow native build android {0}` (add --run to start it)",
        dir.display()
    );
    Ok(())
}

fn write_template(out: &Path, files: &[File], app: &AppInfo) -> anyhow::Result<()> {
    for file in files {
        let path = out.join(file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        if file.text {
            let text = std::str::from_utf8(file.bytes).expect("templates are UTF-8");
            fs::write(&path, render(text, app))
        } else {
            fs::write(&path, file.bytes)
        }
        .with_context(|| format!("write {}", path.display()))?;
        #[cfg(unix)]
        if file.executable {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

struct BuildOptions {
    release: bool,
    dev: bool,
    device: bool,
    run: bool,
    rebuild_engine: bool,
}

fn build(
    root: &Path,
    dir: &Path,
    platform: Platform,
    options: &BuildOptions,
) -> anyhow::Result<()> {
    let dir = dir
        .canonicalize()
        .with_context(|| format!("the app's directory {}", dir.display()))?;
    let app = AppInfo::read(&dir)?;
    let project = dir.join(platform.dir());
    if !project.is_dir() {
        bail!(
            "{} is missing: add it with `flow native add {} --platform {}`",
            project.display(),
            dir.display(),
            platform.dir()
        );
    }
    let embed = embed_libraries(root, platform, options.rebuild_engine)?;
    let (bundle_dir, roots_file) = match platform {
        Platform::Ios => (project.join("flow"), project.join("flow-roots.txt")),
        Platform::Android => {
            let assets = project.join("app/src/main/assets");
            (assets.join("flow"), assets.join("flow-roots.txt"))
        }
    };
    match platform {
        Platform::Ios => {
            let wanted = if options.release {
                "FlowEngine"
            } else {
                "FlowEngineDev"
            };
            let mut from = embed.join(format!("ios/{wanted}.xcframework"));
            if !from.is_dir() {
                if options.dev {
                    bail!(
                        "{} is missing: `--dev` needs the engine with development support",
                        from.display()
                    );
                }
                from = embed.join("ios/FlowEngine.xcframework");
            }
            let to = project.join("Frameworks/FlowEngine.xcframework");
            copy_dir(&from, &to)?;
        }
        Platform::Android => {
            let libs = project.join("app/libs");
            fs::create_dir_all(&libs)?;
            let release = embed.join("android/flow.aar");
            let dev = embed.join("android/flow-dev.aar");
            copy(&release, &libs.join("flow.aar"))?;
            if dev.is_file() {
                copy(&dev, &libs.join("flow-dev.aar"))?;
            } else if options.dev {
                bail!(
                    "{} is missing: `--dev` needs the engine with development support",
                    dev.display()
                );
            } else {
                copy(&release, &libs.join("flow-dev.aar"))?;
            }
        }
    }
    // The bundle: generated, so a stale file never ships.
    if bundle_dir.exists() {
        fs::remove_dir_all(&bundle_dir)?;
    }
    let mut args = vec![
        "build".to_owned(),
        dir.display().to_string(),
        "--out".to_owned(),
        bundle_dir.display().to_string(),
    ];
    if options.release {
        args.push("--release".to_owned());
    }
    let exe = std::env::current_exe().context("locating the flow binary")?;
    let status = Command::new(exe)
        .args(&args)
        .status()
        .context("running `flow build`")?;
    if !status.success() {
        bail!("`flow build` failed (exit {})", status.code().unwrap_or(1));
    }
    fs::write(&roots_file, roots_text(&app.roots))
        .with_context(|| format!("write {}", roots_file.display()))?;
    if app.roots.is_empty() {
        println!(
            "no updater.packages.roots in flow.json: this build runs only the code it ships with"
        );
    }
    let dev_server = if options.dev { DEV_SERVER } else { "" };
    match platform {
        Platform::Android => build_android(&project, &app, options, dev_server),
        Platform::Ios => build_ios(&project, &app, options, dev_server),
    }
}

fn roots_text(roots: &[String]) -> String {
    let mut text = String::from(
        "# Root keys (flow keygen's .pub) that signed updates must chain to, one a line.\n\
         # Written by `flow native build` from flow.json updater.packages.roots.\n",
    );
    for root in roots {
        text.push_str(root);
        text.push('\n');
    }
    text
}

/// The directory holding `ios/FlowEngine*.xcframework` and
/// `android/flow*.aar`: `FLOW_EMBED_DIR`, else the engine's embed build in
/// this checkout (built now when missing), else `dist/engine`
/// (`make artifacts`).
fn embed_libraries(root: &Path, platform: Platform, rebuild: bool) -> anyhow::Result<PathBuf> {
    let marker = match platform {
        Platform::Ios => "ios/FlowEngine.xcframework",
        Platform::Android => "android/flow.aar",
    };
    if let Some(dir) = env::var_os("FLOW_EMBED_DIR").map(PathBuf::from) {
        if dir.join(marker).exists() {
            return Ok(dir);
        }
        bail!("FLOW_EMBED_DIR={} has no {marker}", dir.display());
    }
    let built = root.join("dist/flow/embed");
    if !rebuild {
        for dir in [&built, &root.join("dist/engine")] {
            if dir.join(marker).exists() {
                return Ok(dir.clone());
            }
        }
    }
    let task = match platform {
        Platform::Ios => vec!["xtask", "ios-embed"],
        Platform::Android => vec!["xtask", "android-embed"],
    };
    println!(
        "building the engine for {} (`cargo {}` in this checkout; slow, once)",
        platform.dir(),
        task.join(" ")
    );
    let cargo = std::env::var_os("CARGO")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cargo"));
    let mut cmd = Command::new(cargo);
    cmd.current_dir(root)
        .args(&task)
        .env_remove("CARGO_TARGET_DIR");
    let status = cmd.status().context("cargo xtask")?;
    if !status.success() {
        bail!("the engine's embed build failed");
    }
    if !built.join(marker).exists() {
        bail!(
            "the embed build did not write {}",
            built.join(marker).display()
        );
    }
    Ok(built)
}

fn build_android(
    project: &Path,
    app: &AppInfo,
    options: &BuildOptions,
    dev_server: &str,
) -> anyhow::Result<()> {
    let variant = if options.release { "Release" } else { "Debug" };
    let gradlew = if cfg!(windows) {
        project.join("gradlew.bat")
    } else {
        project.join("gradlew")
    };
    let mut cmd = Command::new(&gradlew);
    cmd.current_dir(project)
        .arg(format!(":app:assemble{variant}"))
        .arg(format!("-Pflow.versionName={}", app.version))
        .arg(format!("-Pflow.versionCode={}", app.build))
        .arg(format!("-Pflow.devServer={dev_server}"));
    if options.run {
        cmd.arg(format!(":app:install{variant}"));
    }
    exec(&mut cmd, "gradlew")?;
    let apk = project.join(format!(
        "app/build/outputs/apk/{0}/app-{0}.apk",
        variant.to_lowercase()
    ));
    if apk.exists() {
        println!("built {}", apk.display());
    } else {
        println!("built {}", project.join("app/build/outputs/apk").display());
    }
    if options.run {
        let adb = adb();
        if options.dev {
            exec(
                Command::new(&adb).args(["reverse", "tcp:8790", "tcp:8790"]),
                "adb reverse",
            )?;
        }
        exec(
            Command::new(&adb).args([
                "shell",
                "am",
                "start",
                "-n",
                &format!("{}/flow.host.MainActivity", app.id),
            ]),
            "adb shell am start",
        )?;
    }
    if options.dev {
        println!("the app loads from {DEV_SERVER}: run `flow dev <app> --server-only` beside it");
    }
    Ok(())
}

fn adb() -> PathBuf {
    ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .find_map(env::var_os)
        .map(|sdk| PathBuf::from(sdk).join("platform-tools").join("adb"))
        .filter(|adb| adb.exists())
        .unwrap_or_else(|| PathBuf::from("adb"))
}

fn build_ios(
    project: &Path,
    app: &AppInfo,
    options: &BuildOptions,
    dev_server: &str,
) -> anyhow::Result<()> {
    let configuration = if options.release { "Release" } else { "Debug" };
    // Release builds are for devices; debug builds for the simulator unless --device.
    let device = options.release || options.device;
    let (destination, products) = if device {
        ("generic/platform=iOS", format!("{configuration}-iphoneos"))
    } else {
        (
            "generic/platform=iOS Simulator",
            format!("{configuration}-iphonesimulator"),
        )
    };
    let derived = project.join("build");
    let mut cmd = Command::new("xcrun");
    cmd.current_dir(project)
        .args(["xcodebuild", "-project", "App.xcodeproj", "-scheme", "App"])
        .args(["-configuration", configuration, "-destination", destination])
        .arg("-derivedDataPath")
        .arg(&derived)
        .arg(format!("MARKETING_VERSION={}", app.version))
        .arg(format!("CURRENT_PROJECT_VERSION={}", app.build))
        .arg(format!("FLOW_DEV_SERVER={dev_server}"));
    if !device {
        // The engine's simulator slice is arm64 only; a generic simulator
        // destination would also build x86_64.
        cmd.arg("ARCHS=arm64");
    }
    if device {
        cmd.arg("-allowProvisioningUpdates");
        if let Some(team) = env::var_os("FLOW_IOS_TEAM") {
            cmd.arg(format!("DEVELOPMENT_TEAM={}", team.to_string_lossy()));
        }
    }
    cmd.arg("build");
    exec(&mut cmd, "xcodebuild")?;
    let built = derived
        .join("Build/Products")
        .join(products)
        .join("App.app");
    println!("built {}", built.display());
    if options.run {
        if device {
            println!(
                "install it on a device from Xcode (open ios/App.xcodeproj, pick the device, Run)"
            );
        } else {
            exec(
                Command::new("xcrun")
                    .args(["simctl", "install", "booted"])
                    .arg(&built),
                "simctl install (boot a simulator first: open -a Simulator)",
            )?;
            exec(
                Command::new("xcrun").args(["simctl", "launch", "booted", &app.id]),
                "simctl launch",
            )?;
        }
    }
    if options.dev {
        println!("the app loads from {DEV_SERVER}: run `flow dev <app> --server-only` beside it");
    }
    Ok(())
}

fn exec(cmd: &mut Command, what: &str) -> anyhow::Result<()> {
    let status = cmd.status().with_context(|| format!("running {what}"))?;
    if !status.success() {
        bail!("{what} failed");
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    fs::copy(from, to).with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
    Ok(())
}

/// Replaces `to` with a copy of the directory `from` (symlinks kept, as
/// frameworks have them).
fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    if to.exists() {
        fs::remove_dir_all(to)?;
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from).with_context(|| format!("read {}", from.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let dest = to.join(entry.file_name());
        if kind.is_symlink() {
            let target = fs::read_link(entry.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &dest)?;
            #[cfg(not(unix))]
            fs::copy(entry.path(), &dest)
                .map(|_| ())
                .with_context(|| format!("{}", target.display()))?;
        } else if kind.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path};

    use serde_json::json;

    use super::*;

    fn app() -> AppInfo {
        AppInfo::from_json(
            &json!({
                "name": "Fin & Co",
                "id": "com.example.fin",
                "version": "1.2.0",
                "build": 7,
                "schemes": ["FinApp"],
                "updater": { "packages": { "roots": [" ROOTKEY= "] } }
            }),
            Path::new("."),
        )
        .unwrap()
    }

    #[test]
    fn reads_the_app() {
        let app = app();
        assert_eq!(app.id, "com.example.fin");
        assert_eq!(app.version, "1.2.0");
        assert_eq!(app.build, 7);
        assert_eq!(app.schemes, ["finapp"]);
        assert_eq!(app.roots, ["ROOTKEY="]);
    }

    #[test]
    fn needs_an_id_both_platforms_take() {
        for id in [
            None,
            Some("app"),
            Some("com.example-app.x"),
            Some("com.1x.app"),
            Some("com..app"),
        ] {
            let mut config = json!({ "name": "x" });
            if let Some(id) = id {
                config["id"] = json!(id);
            }
            assert!(
                AppInfo::from_json(&config, Path::new(".")).is_err(),
                "{id:?}"
            );
        }
        AppInfo::from_json(&json!({ "id": "com.example.my_app2" }), Path::new(".")).unwrap();
    }

    #[test]
    fn refuses_rust_apps_and_bad_schemes() {
        assert!(
            AppInfo::from_json(&json!({ "id": "a.b", "rust": ["x"] }), Path::new(".")).is_err()
        );
        assert!(
            AppInfo::from_json(&json!({ "id": "a.b", "schemes": ["a b"] }), Path::new("."))
                .is_err()
        );
    }

    #[test]
    fn fills_every_placeholder() {
        let app = app();
        for platform in [Platform::Ios, Platform::Android] {
            for file in files(platform).iter().filter(|f| f.text) {
                let text = render(std::str::from_utf8(file.bytes).unwrap(), &app);
                assert!(
                    !text.contains("__FLOW_"),
                    "{} keeps a placeholder",
                    file.path
                );
            }
        }
        let manifest = render(
            std::str::from_utf8(
                ANDROID
                    .iter()
                    .find(|f| f.path.ends_with("AndroidManifest.xml"))
                    .unwrap()
                    .bytes,
            )
            .unwrap(),
            &app,
        );
        assert!(manifest.contains("<data android:scheme=\"finapp\" />"));
        let plist = render(
            std::str::from_utf8(
                IOS.iter()
                    .find(|f| f.path.ends_with("Info.plist"))
                    .unwrap()
                    .bytes,
            )
            .unwrap(),
            &app,
        );
        assert!(plist.contains("<string>Fin &amp; Co</string>"));
        assert!(plist.contains("<string>finapp</string>"));
        let gradle = render(
            std::str::from_utf8(
                ANDROID
                    .iter()
                    .find(|f| f.path == "app/build.gradle")
                    .unwrap()
                    .bytes,
            )
            .unwrap(),
            &app,
        );
        assert!(gradle.contains("applicationId \"com.example.fin\""));
        assert!(gradle.contains("minSdk 26"));
    }

    /// Every file under `templates/native/` is in the lists above, so none is
    /// left out of the projects `add` writes.
    #[test]
    fn lists_every_template_file() {
        for platform in [Platform::Ios, Platform::Android] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("templates/native")
                .join(platform.dir());
            let mut on_disk = BTreeSet::new();
            let mut pending = vec![dir.clone()];
            while let Some(d) = pending.pop() {
                for entry in fs::read_dir(&d).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        pending.push(path);
                    } else {
                        let rel = path.strip_prefix(&dir).unwrap();
                        on_disk.insert(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            let listed: BTreeSet<String> =
                files(platform).iter().map(|f| f.path.to_owned()).collect();
            assert_eq!(on_disk, listed, "{}", platform.dir());
        }
    }

    #[test]
    fn writes_the_projects() {
        let dir = env::temp_dir().join(format!("flow-native-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("flow.json"),
            r#"{ "name": "Demo", "id": "com.example.demo" }"#,
        )
        .unwrap();
        add(&dir, &[Platform::Ios, Platform::Android], false).unwrap();
        assert!(dir.join("ios/App.xcodeproj/project.pbxproj").is_file());
        assert!(
            dir.join("android/app/src/main/java/flow/host/FlowUpdates.java")
                .is_file()
        );
        assert!(
            add(&dir, &[Platform::Android], false).is_err(),
            "keeps the app's own project"
        );
        add(&dir, &[Platform::Android], true).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
