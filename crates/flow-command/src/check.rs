//! `flow check`: type checks an app with TypeScript's native compiler
//! (TypeScript 7, written in Go: a single executable with its `lib.*.d.ts`
//! files, no Node). It prefers the `tsc` `xqua toolchain resolve --tsgo`
//! materialized under the xqua home, and otherwise downloads the pinned
//! release once from the npm registry, checks the tarball against the
//! integrity recorded here, and keeps it in flow's cache. `--tsc` (or
//! `FLOW_TSC`) uses another `tsc` instead.
//!
//! An app with Rust crates of its own (`flow.json` `"rust"`) has its crates
//! checked first, each with `cargo check --all-targets` in its directory
//! ([`cargo_check`]): a Rust app (`"root"`) only that, unless it has a
//! `tsconfig.json` (for its TypeScript tests), a mixed app both.
//!
//! The check is incremental: `tsc` keeps what it learned in
//! `.flow/tsc.tsbuildinfo` ([`INCREMENTAL`]) and the next check re-checks
//! only the files that changed and those whose imports' types changed.
//! The file records the compiler's version and options, so another `tsc`
//! or a changed `tsconfig.json` starts over. This overrides the
//! `tsconfig.json`'s own `incremental` and `tsBuildInfoFile`; arguments
//! after `--` that set either (`-- --incremental false`) take precedence.
//!
//! `flow build` and `flow package` run the same incremental check first
//! ([`advise`]), but only warn on type errors; `flow run` and `flow dev`
//! do not check.

use std::{
    env,
    io::Read as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context as _, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::Serialize;
use sha2::{Digest as _, Sha512};

use crate::rust_app::RustApp;

/// The TypeScript release `flow check` uses.
const TYPESCRIPT: &str = "7.0.2";

/// The npm package of [`TYPESCRIPT`]'s compiler for each host
/// (`@typescript/typescript-<name>`), and its tarball's `dist.integrity`.
const BUILDS: &[(&str, &str, &str, &str)] = &[
    (
        "macos",
        "aarch64",
        "darwin-arm64",
        "sha512-gowzar9MwS/aRWp6f3a4KUqzRjAZjOsmGNCM6LcTgXum+dBfgsBVMN+AgvOCCbguXyick6LJhpBszxMebJ8syA==",
    ),
    (
        "macos",
        "x86_64",
        "darwin-x64",
        "sha512-SZ9xZInqApNlNGc9s0W1VSsktYSOe9cFqNOIqmN1Gs8SmkjKZYFt017G4VwPxASInODuAdbTW7sXiFUf893RgA==",
    ),
    (
        "linux",
        "x86_64",
        "linux-x64",
        "sha512-EYdf2cNg7rgCWJnxCdJ+F3V39O8ihb37eHAu1LK8oAFizgTQbPOK7zHHXbPt8rX24COqODXeI3sIf0fCXG7H/A==",
    ),
    (
        "linux",
        "aarch64",
        "linux-arm64",
        "sha512-Qh4eU4/y3yDjnfjjyPYihMj5/ODIlmt+Bzu17OI+fiSRDW57QmU5SiN63exPRNJPKUzcc1INa1NXdrJ+MqHjUQ==",
    ),
    (
        "windows",
        "x86_64",
        "win32-x64",
        "sha512-0BQ3HkAHHlKLSp1qRvf3SUhGpGsDuhB/jgFw75guyqbxJqEaS0Cw/VFO8i2nHglJUzQCRtMMR/IBAKE3ETMC4g==",
    ),
    (
        "windows",
        "aarch64",
        "win32-arm64",
        "sha512-Gyl1Vy6OsWesLzmq+EP0Fb7b4Nid5232AvcA2SFcdYreldpNtYFFofPjnt62y9hQy7VTaZp65ICJjuAQRaVcIQ==",
    ),
];

/// Where an incremental check keeps `tsc`'s build info, in the app
/// directory (`.flow/` is git-ignored and flow's own).
const INCREMENTAL: &str = ".flow/tsc.tsbuildinfo";

/// The `tsc` arguments that make a check incremental, unless the
/// arguments after `--` already decide it.
fn incremental(dir: &Path, args: &[String]) -> Vec<std::ffi::OsString> {
    let decided = args.iter().any(|arg| {
        let name = arg.split('=').next().unwrap_or(arg).to_ascii_lowercase();
        matches!(name.as_str(), "-i" | "--incremental" | "--tsbuildinfofile")
    });
    if decided {
        return Vec::new();
    }
    vec![
        "--incremental".into(),
        "--tsBuildInfoFile".into(),
        dir.join(INCREMENTAL).into_os_string(),
    ]
}

/// The compiler's file in the package (`tsc.exe` on Windows).
const TSC: &str = if cfg!(windows) {
    "package/lib/tsc.exe"
} else {
    "package/lib/tsc"
};

/// How `flow check` prints its result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CheckFormat {
    /// The compiler's own text.
    #[default]
    Human,
    /// One JSON document: `diagnostics` and `summary`.
    Json,
}

/// One diagnostic in [`CheckFormat::Json`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Diagnostic {
    /// Source file, when the compiler named one.
    pub file: Option<String>,
    /// 1-based line.
    pub line: Option<u32>,
    /// 1-based column.
    pub column: Option<u32>,
    /// `error` or `warning`.
    pub severity: String,
    /// `TS2322` and the like, when present.
    pub code: Option<String>,
    /// The message.
    pub message: String,
}

/// The JSON document `flow check --format json` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct CheckReport {
    /// Diagnostics, in the compiler's order.
    pub diagnostics: Vec<Diagnostic>,
    /// Counts.
    pub summary: CheckSummary,
}

/// [`CheckReport::summary`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct CheckSummary {
    /// Errors.
    pub errors: usize,
    /// Warnings.
    pub warnings: usize,
}

/// Type checks the app of `entry` (its directory's `tsconfig.json`, with
/// the `.flow/types` and `.flow/tsconfig.json` the command line wrote
/// before) and fails on errors; warns when the `tsconfig.json` does not
/// extend `.flow/tsconfig.json` (one the app changed, from before it did).
pub(crate) fn check(
    entry: &Path,
    tsc: Option<&Path>,
    args: &[String],
    format: CheckFormat,
) -> anyhow::Result<()> {
    let dir = dunce::canonicalize(entry)?
        .parent()
        .context("entry has no directory")?
        .to_path_buf();
    if !dir.join("tsconfig.json").exists() {
        bail!(
            "{} has no tsconfig.json: `flow init {}` adds one",
            dir.display(),
            dir.display()
        );
    }
    if !crate::init::tsconfig_extends_flow(&dir) {
        crate::ui::warn(format!(
            "{} does not extend ./.flow/tsconfig.json, where flow keeps its TypeScript settings \
             (`lib`, the paths of `flow` and the app's crates, the globals) current: add \
             `\"extends\": \"./.flow/tsconfig.json\"` and drop the options it sets, as the \
             tsconfig.json of `flow init` does",
            crate::ui::path(&dir.join("tsconfig.json"))
        ));
    }
    let tsc = match tsc {
        Some(tsc) => tsc.to_path_buf(),
        None => typescript()?,
    };
    if format == CheckFormat::Json {
        let report = check_report(&tsc, &dir, args)?;
        println!("{}", serde_json::to_string(&report)?);
        if report.summary.errors > 0 {
            bail!("type check failed ({} errors)", report.summary.errors);
        }
        return Ok(());
    }
    let status = Command::new(&tsc)
        .arg("-p")
        .arg(&dir)
        .arg("--noEmit")
        .args(incremental(&dir, args))
        .args(args)
        .status()
        .with_context(|| format!("run {}", tsc.display()))?;
    if !status.success() {
        bail!("type check failed ({status})");
    }
    crate::ui::done(format!("no type errors in {}", crate::ui::path(&dir)));
    Ok(())
}

/// The type check `flow build` and `flow package` run before they build:
/// the same incremental `tsc` as [`check`] (sharing its build info, so an
/// unchanged app costs only a few tens of milliseconds), but advisory.
/// Type errors are printed and end in a warning, never failing the build,
/// and an app without TypeScript, or a `tsc` that cannot be had (offline
/// on first use, a host without a build), skips it with a note.
/// `FLOW_TSC` picks another `tsc`, as for `flow check`.
pub(crate) fn advise(entry: &Path) {
    if !has_typescript(entry) {
        return;
    }
    let Some(dir) = dunce::canonicalize(entry)
        .ok()
        .and_then(|entry| entry.parent().map(Path::to_path_buf))
    else {
        return;
    };
    if !dir.join("tsconfig.json").exists() {
        return;
    }
    let tsc = match env::var_os("FLOW_TSC") {
        Some(tsc) if !tsc.is_empty() => PathBuf::from(tsc),
        _ => match typescript() {
            Ok(tsc) => tsc,
            Err(e) => {
                log::warn!("skipped the type check: {e:#}");
                return;
            }
        },
    };
    match Command::new(&tsc)
        .arg("-p")
        .arg(&dir)
        .arg("--noEmit")
        .args(incremental(&dir, &[]))
        .stdin(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => {
            log::warn!("type errors above ({status}); building anyway: `flow check` fails on them")
        }
        Err(e) => log::warn!("skipped the type check: run {}: {e}", tsc.display()),
    }
}

pub(crate) fn check_report(tsc: &Path, dir: &Path, args: &[String]) -> anyhow::Result<CheckReport> {
    let mut command = Command::new(tsc);
    command
        .arg("-p")
        .arg(dir)
        .arg("--noEmit")
        .arg("--pretty")
        .arg("false")
        .args(incremental(dir, args));
    command.args(args.iter().filter(|arg| arg.as_str() != "--pretty"));
    let output = command
        .output()
        .with_context(|| format!("run {}", tsc.display()))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut diagnostics = parse_diagnostics(&text);
    if !output.status.success() && diagnostics.is_empty() {
        let message = text.trim();
        if !message.is_empty() {
            diagnostics.push(Diagnostic {
                file: None,
                line: None,
                column: None,
                severity: "error".into(),
                code: None,
                message: message.to_owned(),
            });
        }
    }
    Ok(report_of(diagnostics))
}

pub(crate) fn report_of(diagnostics: Vec<Diagnostic>) -> CheckReport {
    let errors = diagnostics.iter().filter(|d| d.severity == "error").count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == "warning")
        .count();
    CheckReport {
        diagnostics,
        summary: CheckSummary { errors, warnings },
    }
}

/// Pulls `tsc --pretty false` lines (and the `file:line:col - error` form)
/// into diagnostics.
pub(crate) fn parse_diagnostics(text: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(diag) = parse_paren(line).or_else(|| parse_colon(line)) {
            out.push(diag);
        }
    }
    out
}

fn parse_paren(line: &str) -> Option<Diagnostic> {
    let (file, rest) = line.split_once('(')?;
    let (pos, rest) = rest.split_once("):")?;
    let (line_no, column) = pos.split_once(',')?;
    let rest = rest.trim();
    let (severity, rest) = rest.split_once(' ')?;
    if severity != "error" && severity != "warning" {
        return None;
    }
    let (code, message) = match rest.split_once(':') {
        Some((code, message)) if code.starts_with("TS") => {
            (Some(code.trim().to_owned()), message.trim())
        }
        _ => (None, rest),
    };
    Some(Diagnostic {
        file: Some(file.trim().to_owned()),
        line: line_no.trim().parse().ok(),
        column: column.trim().parse().ok(),
        severity: severity.to_owned(),
        code,
        message: message.to_owned(),
    })
}

fn parse_colon(line: &str) -> Option<Diagnostic> {
    let (path, rest) = line.split_once(" - ")?;
    let mut parts = path.rsplitn(3, ':');
    let column = parts.next()?.trim().parse().ok()?;
    let line_no = parts.next()?.trim().parse().ok()?;
    let file = parts.next()?.trim();
    if file.is_empty() {
        return None;
    }
    let rest = rest.trim();
    let (severity, rest) = rest.split_once(' ')?;
    if severity != "error" && severity != "warning" {
        return None;
    }
    let (code, message) = match rest.split_once(':') {
        Some((code, message)) if code.starts_with("TS") => {
            (Some(code.trim().to_owned()), message.trim())
        }
        _ => (None, rest),
    };
    Some(Diagnostic {
        file: Some(file.to_owned()),
        line: Some(line_no),
        column: Some(column),
        severity: severity.to_owned(),
        code,
        message: message.to_owned(),
    })
}

/// Checks the crates of `app` with `cargo check --all-targets` (their
/// tests and examples too), each in its own directory, so it builds in the
/// workspace and target directory `cargo` there uses; fails on the first
/// with errors, showing cargo's output.
pub(crate) fn cargo_check(app: &RustApp) -> anyhow::Result<()> {
    // flowm (`flow add`) are checked by their authors: only the
    // app's own crates, not those installed in `~/.flow/flowms`, nor the
    // flowm its crates depend on through Cargo, which they check.
    let installed = flow_bundler::flowm::installed_dir();
    for krate in app.crates() {
        if !krate.is_listed()
            || installed
                .as_ref()
                .is_some_and(|c| krate.dir().starts_with(c))
        {
            continue;
        }
        let mut cmd = krate.cargo("check");
        cmd.arg("--all-targets");
        crate::ui::cargo_as(&mut cmd, ["checking", "checked"], krate.package())?;
    }
    Ok(())
}

/// Whether the app of `entry` has TypeScript to check: a TSX entry's app,
/// or a Rust app (`flow.json` `"root"`) with a `tsconfig.json` for its test
/// files.
pub(crate) fn has_typescript(entry: &Path) -> bool {
    !crate::rust_app::is_root(entry)
        || entry
            .parent()
            .is_some_and(|dir| dir.join("tsconfig.json").is_file())
}

/// The `tsc` of [`TYPESCRIPT`], downloaded into the cache the first time.
pub(crate) fn typescript_path() -> anyhow::Result<PathBuf> {
    typescript()
}

/// The already-installed `tsc` of [`TYPESCRIPT`] (managed by `xqua` or cached
/// by `flow`), without downloading anything.
pub(crate) fn cached_typescript_path() -> Option<PathBuf> {
    if let Some(tsc) = crate::toolchain::xqua_managed_tsgo() {
        return Some(tsc);
    }
    let &(_, _, name, _) = BUILDS
        .iter()
        .find(|(os, arch, ..)| *os == env::consts::OS && *arch == env::consts::ARCH)?;
    let tsc = cache()
        .ok()?
        .join(format!("typescript-{TYPESCRIPT}-{name}"))
        .join(TSC);
    tsc.exists().then_some(tsc)
}

/// The `tsc` of [`TYPESCRIPT`], downloaded into the cache the first time.
fn typescript() -> anyhow::Result<PathBuf> {
    let Some(&(_, _, name, integrity)) = BUILDS
        .iter()
        .find(|(os, arch, ..)| *os == env::consts::OS && *arch == env::consts::ARCH)
    else {
        bail!(
            "no TypeScript {TYPESCRIPT} build for {}-{}: pass --tsc <path to tsc>",
            env::consts::OS,
            env::consts::ARCH
        );
    };
    if let Some(tsc) = crate::toolchain::xqua_managed_tsgo() {
        log::info!("using xqua-managed TypeScript {}", tsc.display());
        return Ok(tsc);
    }
    let dir = cache()?.join(format!("typescript-{TYPESCRIPT}-{name}"));
    let tsc = dir.join(TSC);
    if tsc.exists() {
        return Ok(tsc);
    }
    let url = format!(
        "https://registry.npmjs.org/@typescript/typescript-{name}/-/typescript-{name}-{TYPESCRIPT}.tgz"
    );
    let step = crate::ui::Step::start(format!(
        "downloading TypeScript {TYPESCRIPT}, once per machine"
    ));
    let mut tarball = Vec::new();
    ureq::get(&url)
        .call()
        .with_context(|| format!("download {url}"))?
        .into_body()
        .into_reader()
        .read_to_end(&mut tarball)
        .with_context(|| format!("download {url}"))?;
    verify(&tarball, integrity).with_context(|| url.clone())?;
    // Unpacked next to its final place, then moved there: a run stopped
    // halfway leaves no partial compiler behind.
    let partial = dir.with_extension(format!("partial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial)?;
    tar::Archive::new(flate2::read::GzDecoder::new(tarball.as_slice()))
        .unpack(&partial)
        .context("unpack TypeScript")?;
    if !partial.join(TSC).exists() {
        bail!("{url} has no {TSC}");
    }
    if std::fs::rename(&partial, &dir).is_err() {
        // Another run installed it meanwhile.
        let _ = std::fs::remove_dir_all(&partial);
    }
    step.done("downloaded TypeScript");
    Ok(tsc)
}

/// Checks `data` against an npm `dist.integrity` (`sha512-<base64>`).
fn verify(data: &[u8], integrity: &str) -> anyhow::Result<()> {
    let expected = integrity
        .strip_prefix("sha512-")
        .context("not a sha512 integrity")?;
    let actual = B64.encode(Sha512::digest(data));
    if actual != expected {
        bail!("integrity mismatch: expected {integrity}, got sha512-{actual}");
    }
    Ok(())
}

/// flow's cache: `FLOW_CACHE`, else the platform's cache directory.
pub(crate) fn cache() -> anyhow::Result<PathBuf> {
    if let Some(dir) = env::var_os("FLOW_CACHE") {
        return Ok(PathBuf::from(dir));
    }
    let home = env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Caches"))
    } else {
        env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".cache")))
    };
    Ok(base
        .context("no cache directory: set FLOW_CACHE")?
        .join("flow"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_are_incremental_unless_the_arguments_decide() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let dir = std::path::Path::new("app");
        let flags = super::incremental(dir, &[]);
        assert_eq!(flags[0], "--incremental");
        assert_eq!(flags[2], dir.join(super::INCREMENTAL).into_os_string());
        assert_eq!(super::incremental(dir, &args(&["--strict"])).len(), 3);
        for decided in [
            &["--incremental", "false"][..],
            &["-i"],
            &["--tsBuildInfoFile=x.tsbuildinfo"],
            &["--Incremental", "false"],
        ] {
            assert!(
                super::incremental(dir, &args(decided)).is_empty(),
                "{decided:?}"
            );
        }
    }

    #[test]
    fn integrity_is_checked() {
        // `printf hello | openssl dgst -sha512 -binary | base64`
        let hello = "sha512-m3HSJL1i83hdltRq0+o9czGb+8KJDKra4t/3JRlnPKcjI8PZm6XBHXx6zG4UuMXaDEZjR1wuXDre9G9zvN7AQw==";
        assert!(super::verify(b"hello", hello).is_ok());
        assert!(super::verify(b"hellO", hello).is_err());
    }

    #[test]
    fn json_diagnostics_keep_file_code_and_summary() {
        let text = "\
src/App.tsx(12,5): error TS2322: Type 'string' is not assignable to type 'number'.
src/App.tsx:4:1 - warning TS6133: 'unused' is declared but its value is never read.
";
        let report = super::report_of(super::parse_diagnostics(text));
        assert_eq!(report.diagnostics.len(), 2);
        assert_eq!(report.diagnostics[0].file.as_deref(), Some("src/App.tsx"));
        assert_eq!(report.diagnostics[0].line, Some(12));
        assert_eq!(report.diagnostics[0].column, Some(5));
        assert_eq!(report.diagnostics[0].severity, "error");
        assert_eq!(report.diagnostics[0].code.as_deref(), Some("TS2322"));
        assert!(report.diagnostics[0].message.contains("not assignable"));
        assert_eq!(report.diagnostics[1].severity, "warning");
        assert_eq!(report.summary.errors, 1);
        assert_eq!(report.summary.warnings, 1);
        let json = serde_json::to_value(&report).unwrap();
        assert!(json["diagnostics"].is_array());
        assert_eq!(json["summary"]["errors"], 1);
    }

    #[test]
    fn every_build_has_an_integrity() {
        for (.., integrity) in super::BUILDS {
            assert!(
                integrity.starts_with("sha512-") && integrity.len() == 95,
                "{integrity}"
            );
        }
    }
}
