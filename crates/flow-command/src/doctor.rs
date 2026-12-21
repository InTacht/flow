//! `flow doctor` and fast read-only build/package preflight checks.
//!
//! Every check is read-only and finishes without downloading toolchains or
//! compiling code, so both humans and agents (`flow doctor --json`, MCP
//! `dev_preflight`) catch missing SDKs or malformed `flow.json` files early.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

use anyhow::bail;
use serde::Serialize;

use crate::{android, check, package::PackageTarget, toolchain};

/// Target whose prerequisites `flow doctor` validates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub(crate) enum DoctorTarget {
    /// Check host tools plus cross-target SDKs (missing non-required SDKs warn).
    #[default]
    All,
    /// Linux GTK desktop packaging.
    Linux,
    /// macOS AppKit packaging.
    Macos,
    /// Windows packaging.
    Windows,
    /// iOS simulator or device builds.
    Ios,
    /// Android APK or AAB builds.
    Android,
    /// Web static site builds.
    Web,
    /// Terminal UI builds.
    Tui,
}

impl DoctorTarget {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Web => "web",
            Self::Tui => "tui",
        }
    }

    pub(crate) fn parse_name(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_lowercase().as_str() {
            "all" => Ok(Self::All),
            "linux" => Ok(Self::Linux),
            "macos" => Ok(Self::Macos),
            "windows" => Ok(Self::Windows),
            "ios" | "ios-simulator" => Ok(Self::Ios),
            "android" => Ok(Self::Android),
            "web" => Ok(Self::Web),
            "tui" => Ok(Self::Tui),
            other => Err(format!(
                "unknown doctor target `{other}` (expected all, linux, macos, windows, ios, android, web, or tui)"
            )),
        }
    }
}

impl From<PackageTarget> for DoctorTarget {
    fn from(target: PackageTarget) -> Self {
        match target {
            PackageTarget::Ios | PackageTarget::IosSimulator => Self::Ios,
            PackageTarget::Android => Self::Android,
            PackageTarget::Linux => Self::Linux,
            PackageTarget::Macos => Self::Macos,
            PackageTarget::Windows => Self::Windows,
            PackageTarget::Web => Self::Web,
            PackageTarget::Gpui => Self::All,
        }
    }
}

/// Outcome of a single diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CheckStatus {
    /// Requirement satisfied.
    Ok,
    /// Missing optional or cross-target tool; does not fail the report.
    Warn,
    /// Missing required tool or invalid configuration; fails the report.
    Fail,
}

/// One diagnostic check row in a [`DoctorReport`].
#[derive(Debug, Clone, Serialize)]
pub(crate) struct CheckItem {
    /// Stable identifier (for example `flow_json`, `xqua`, `android_sdk`).
    pub(crate) id: &'static str,
    /// Scope of the check (`core`, `linux`, `macos`, `windows`, `ios`, `android`, `web`, `tui`).
    pub(crate) target: &'static str,
    /// Whether this check is required for the requested target.
    pub(crate) required: bool,
    /// Observed outcome.
    pub(crate) status: CheckStatus,
    /// Short factual description of what was found.
    pub(crate) detail: String,
    /// Optional remediation hint when status is `warn` or `fail`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hint: Option<String>,
}

/// Structured output of `flow doctor --json` and MCP `dev_preflight`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DoctorReport {
    /// `true` iff no check has status `fail`.
    pub(crate) ok: bool,
    /// Host operating system (`std::env::consts::OS`).
    pub(crate) host_os: &'static str,
    /// Host architecture (`std::env::consts::ARCH`).
    pub(crate) host_arch: &'static str,
    /// Requested target name.
    pub(crate) target: String,
    /// Wall-clock duration of all checks in milliseconds.
    pub(crate) elapsed_ms: u64,
    /// Individual check results.
    pub(crate) checks: Vec<CheckItem>,
}

/// Runs read-only prerequisite checks for `target` (and optional app `entry`).
pub(crate) fn diagnose(entry: Option<&Path>, target: DoctorTarget) -> DoctorReport {
    let started = Instant::now();
    let mut checks = Vec::new();
    let mut uses_rust = false;

    if let Some(entry) = entry {
        let (item, rust_app) = check_flow_json(entry);
        uses_rust = rust_app;
        checks.push(item);
    }

    checks.push(check_xqua(uses_rust));
    checks.push(check_tsgo());

    let includes = |t: DoctorTarget| target == DoctorTarget::All || target == t;
    if includes(DoctorTarget::Web) {
        checks.push(ok_item(
            "web_runtime",
            "web",
            target == DoctorTarget::Web,
            "built-in bundler and prebuilt web runtime ready".into(),
        ));
    }
    if includes(DoctorTarget::Tui) {
        checks.push(ok_item(
            "tui_runtime",
            "tui",
            target == DoctorTarget::Tui,
            "built-in bundler and prebuilt TUI runtime ready".into(),
        ));
    }
    if includes(DoctorTarget::Windows) {
        checks.push(ok_item(
            "windows_packager",
            "windows",
            target == DoctorTarget::Windows,
            "pure-Rust Windows packager ready".into(),
        ));
    }
    if includes(DoctorTarget::Linux) {
        checks.extend(check_linux(target == DoctorTarget::Linux));
    }
    if includes(DoctorTarget::Macos) {
        checks.push(check_macos(target == DoctorTarget::Macos));
    }
    if includes(DoctorTarget::Ios) {
        checks.push(check_ios(target == DoctorTarget::Ios));
    }
    if includes(DoctorTarget::Android) {
        checks.extend(check_android(target == DoctorTarget::Android));
    }

    let ok = checks.iter().all(|c| c.status != CheckStatus::Fail);
    DoctorReport {
        ok,
        host_os: env::consts::OS,
        host_arch: env::consts::ARCH,
        target: target.as_str().into(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        checks,
    }
}

/// Executes `flow doctor` and prints either JSON or a concise human report.
pub(crate) fn run(entry: Option<&Path>, target: DoctorTarget, json: bool) -> anyhow::Result<()> {
    let report = diagnose(entry, target);
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "flow doctor ({}-{}, target: {}, {} ms)",
            report.host_os, report.host_arch, report.target, report.elapsed_ms
        );
        for item in &report.checks {
            let tag = match item.status {
                CheckStatus::Ok => "ok  ",
                CheckStatus::Warn => "warn",
                CheckStatus::Fail => "fail",
            };
            println!("  [{tag}] {:<18} {}", item.id, item.detail);
            if let Some(hint) = &item.hint {
                println!("         hint: {hint}");
            }
        }
    }
    if !report.ok {
        bail!(format_failures(&report));
    }
    Ok(())
}

/// Fast read-only preflight before `flow build`.
pub(crate) fn preflight_build(entry: &Path) -> anyhow::Result<()> {
    let report = diagnose(Some(entry), DoctorTarget::All);
    if !report.ok {
        bail!(
            "{}\nPass --no-preflight to skip this check.",
            format_failures(&report)
        );
    }
    Ok(())
}

/// Fast read-only preflight before `flow package --target <target>`.
pub(crate) fn preflight_package(entry: &Path, target: PackageTarget) -> anyhow::Result<()> {
    if target == PackageTarget::Gpui {
        return Ok(());
    }
    let report = diagnose(Some(entry), DoctorTarget::from(target));
    if !report.ok {
        bail!(
            "{}\nPass --no-preflight to skip this check.",
            format_failures(&report)
        );
    }
    Ok(())
}

fn format_failures(report: &DoctorReport) -> String {
    let mut lines = vec![format!("preflight failed for target `{}`:", report.target)];
    for item in report
        .checks
        .iter()
        .filter(|c| c.status == CheckStatus::Fail)
    {
        lines.push(format!("  - {}: {}", item.id, item.detail));
        if let Some(hint) = &item.hint {
            lines.push(format!("    hint: {hint}"));
        }
    }
    lines.join("\n")
}

fn ok_item(id: &'static str, target: &'static str, required: bool, detail: String) -> CheckItem {
    CheckItem {
        id,
        target,
        required,
        status: CheckStatus::Ok,
        detail,
        hint: None,
    }
}

fn missing_item(
    id: &'static str,
    target: &'static str,
    required: bool,
    detail: String,
    hint: String,
) -> CheckItem {
    CheckItem {
        id,
        target,
        required,
        status: if required {
            CheckStatus::Fail
        } else {
            CheckStatus::Warn
        },
        detail,
        hint: Some(hint),
    }
}

fn check_flow_json(entry: &Path) -> (CheckItem, bool) {
    if !entry.exists() {
        return (
            missing_item(
                "flow_json",
                "core",
                true,
                format!("entry `{}` does not exist", entry.display()),
                "Pass an existing app directory or entry file.".into(),
            ),
            false,
        );
    }
    let config_path = if entry.is_dir() {
        entry.join("flow.json")
    } else {
        entry
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .join("flow.json")
    };
    if !config_path.exists() {
        return (
            ok_item(
                "flow_json",
                "core",
                true,
                format!(
                    "no flow.json next to `{}` (defaults apply)",
                    entry.display()
                ),
            ),
            false,
        );
    }
    match fs::read_to_string(&config_path)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            serde_json::from_str::<serde_json::Value>(&text).map_err(|e| e.to_string())
        }) {
        Ok(value) => {
            let uses_rust = value.get("rust").is_some() || value.get("root").is_some();
            let detail = if uses_rust {
                format!("valid `{}` (Rust app)", config_path.display())
            } else {
                format!("valid `{}`", config_path.display())
            };
            (ok_item("flow_json", "core", true, detail), uses_rust)
        }
        Err(err) => (
            missing_item(
                "flow_json",
                "core",
                true,
                format!("invalid `{}`: {err}", config_path.display()),
                "Fix the JSON syntax in flow.json.".into(),
            ),
            false,
        ),
    }
}

fn check_xqua(uses_rust: bool) -> CheckItem {
    if let Some(path) = toolchain::resolve_xqua(false) {
        return ok_item(
            "xqua",
            "core",
            uses_rust,
            format!("found `{}`", path.display()),
        );
    }
    if uses_rust && toolchain::has_rust_builder() {
        return ok_item(
            "xqua",
            "core",
            true,
            "xqua not found; cargo builder fallback available".into(),
        );
    }
    missing_item(
        "xqua",
        "core",
        uses_rust,
        "xqua toolchain not found".into(),
        "Install xqua or run flow with network access for lazy bootstrap.".into(),
    )
}

fn check_tsgo() -> CheckItem {
    if let Some(path) = check::cached_typescript_path() {
        return ok_item("tsgo", "core", false, format!("found `{}`", path.display()));
    }
    for bin in ["tsgo", "tsc"] {
        if let Some(path) = find_on_path(bin) {
            return ok_item("tsgo", "core", false, format!("found `{}`", path.display()));
        }
    }
    missing_item(
        "tsgo",
        "core",
        false,
        "TypeScript compiler (tsgo/tsc) not cached or on PATH".into(),
        "Run `flow check` once to download tsgo, or install TypeScript.".into(),
    )
}

fn check_linux(required: bool) -> Vec<CheckItem> {
    let mut items = Vec::new();
    match find_on_path("tar") {
        Some(path) => items.push(ok_item(
            "linux_tar",
            "linux",
            required,
            format!("found `{}`", path.display()),
        )),
        None => items.push(missing_item(
            "linux_tar",
            "linux",
            required,
            "`tar` not found on PATH".into(),
            "Install tar to package Linux .tar.gz archives.".into(),
        )),
    }
    if cfg!(target_os = "linux") {
        let gtk_ok = command_succeeds("pkg-config", &["--exists", "gtk4", "webkitgtk-6.0"]);
        if gtk_ok {
            items.push(ok_item(
                "linux_gtk",
                "linux",
                false,
                "gtk4 and webkitgtk-6.0 found via pkg-config".into(),
            ));
        } else {
            items.push(missing_item(
                "linux_gtk",
                "linux",
                false,
                "gtk4 / webkitgtk-6.0 development libraries not found".into(),
                "Optional for prebuilt packaging; install libgtk-4-dev and libwebkitgtk-6.0-dev for native host builds.".into(),
            ));
        }
    }
    items
}

fn check_macos(required: bool) -> CheckItem {
    if !cfg!(target_os = "macos") {
        return missing_item(
            "macos_tools",
            "macos",
            required,
            "macOS packaging requires a macOS host".into(),
            "Run macOS packaging on macOS.".into(),
        );
    }
    let mut missing = Vec::new();
    for tool in ["codesign", "sips"] {
        if find_on_path(tool).is_none() {
            missing.push(tool);
        }
    }
    if missing.is_empty() {
        ok_item(
            "macos_tools",
            "macos",
            required,
            "codesign and sips available".into(),
        )
    } else {
        missing_item(
            "macos_tools",
            "macos",
            required,
            format!("missing macOS tools: {}", missing.join(", ")),
            "Install Xcode Command Line Tools (`xcode-select --install`).".into(),
        )
    }
}

fn check_ios(required: bool) -> CheckItem {
    if !cfg!(target_os = "macos") {
        return missing_item(
            "ios_xcode",
            "ios",
            required,
            "iOS builds require macOS with Xcode".into(),
            "Run iOS builds and packaging on macOS with full Xcode installed.".into(),
        );
    }
    let dev_dir = command_stdout("xcode-select", &["-p"]);
    let has_xcrun = find_on_path("xcrun").is_some();
    let has_codesign = find_on_path("codesign").is_some();
    match dev_dir {
        Some(dir) if !dir.contains("CommandLineTools") && has_xcrun && has_codesign => ok_item(
            "ios_xcode",
            "ios",
            required,
            format!("Xcode developer dir `{dir}` ready"),
        ),
        Some(dir) => missing_item(
            "ios_xcode",
            "ios",
            required,
            format!("developer dir `{dir}` does not appear to be full Xcode"),
            "Install Xcode and run `sudo xcode-select -s /Applications/Xcode.app/Contents/Developer`.".into(),
        ),
        None => missing_item(
            "ios_xcode",
            "ios",
            required,
            "Xcode not found (`xcode-select -p` failed)".into(),
            "Install Xcode and select it with `xcode-select -s`.".into(),
        ),
    }
}

fn check_android(required: bool) -> Vec<CheckItem> {
    let sdk = match android::Sdk::find() {
        Ok(_) => ok_item(
            "android_sdk",
            "android",
            required,
            "Android SDK found".into(),
        ),
        Err(err) => missing_item(
            "android_sdk",
            "android",
            required,
            err.to_string(),
            "Install the Android SDK and set ANDROID_HOME (plus build-tools via sdkmanager)."
                .into(),
        ),
    };
    let jdk = match find_java() {
        Some(path) => ok_item(
            "android_jdk",
            "android",
            required,
            format!("found `{}`", path.display()),
        ),
        None => missing_item(
            "android_jdk",
            "android",
            required,
            "Java (JDK) not found via JAVA_HOME or PATH".into(),
            "Install a JDK (17+) and set JAVA_HOME.".into(),
        ),
    };
    vec![sdk, jdk]
}

fn find_java() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    if let Some(home) = env::var_os("JAVA_HOME") {
        let candidate = PathBuf::from(home).join("bin").join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    find_on_path("java")
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let candidates: Vec<String> = if cfg!(windows) {
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}.bat"),
            name.into(),
        ]
    } else {
        vec![name.into()]
    };
    for dir in env::split_paths(&path_var) {
        for candidate in &candidates {
            let full = dir.join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn command_succeeds(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_web_is_ok_fast() {
        let report = diagnose(None, DoctorTarget::Web);
        assert!(report.ok, "{report:?}");
        assert!(report.elapsed_ms < 1000, "took {} ms", report.elapsed_ms);
        assert!(report.checks.iter().any(|c| c.id == "web_runtime"));
    }

    #[test]
    fn doctor_all_does_not_fail_on_missing_cross_sdks() {
        let report = diagnose(None, DoctorTarget::All);
        assert!(report.ok, "{report:?}");
    }

    #[test]
    fn doctor_invalid_flow_json_fails() {
        let dir = env::temp_dir().join(format!("flow-doctor-bad-json-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("flow.json"), "{ invalid json").unwrap();
        let report = diagnose(Some(&dir), DoctorTarget::Web);
        let _ = fs::remove_dir_all(&dir);
        assert!(!report.ok);
        let item = report.checks.iter().find(|c| c.id == "flow_json").unwrap();
        assert_eq!(item.status, CheckStatus::Fail);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn doctor_ios_non_macos_fails() {
        let report = diagnose(None, DoctorTarget::Ios);
        assert!(!report.ok);
        let item = report.checks.iter().find(|c| c.id == "ios_xcode").unwrap();
        assert_eq!(item.status, CheckStatus::Fail);
    }
}
