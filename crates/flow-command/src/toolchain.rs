//! Managed `xqua` toolchain discovery and lazy bootstrap.
//!
//! Pure TypeScript/TSX Flow apps run against prebuilt platform hosts without
//! requiring `xqua` or Rust. When a workflow needs native compilation (source
//! checkout host builds, `xtask` invocations, or workspace Rust builds), Flow
//! prefers `xqua` as its underlying toolchain:
//!
//! 1. `FLOW_TOOLCHAIN=cargo` forces the Cargo fallback explicitly.
//! 2. `FLOW_XQUA` (if set) or `xqua` on `PATH` is used when its version meets
//!    [`MIN_XQUA_VERSION`].
//! 3. Otherwise Flow checks its managed binary under
//!    `<FLOW_HOME>/toolchains/xqua/<PINNED_XQUA_VERSION>/xqua` (default
//!    `~/.flow/toolchains/xqua/0.10.1/xqua` on Unix or
//!    `%LOCALAPPDATA%\flow\toolchains\xqua\0.10.1\xqua.exe` on Windows) and, when
//!    `auto_install` is requested and `FLOW_OFFLINE` is unset, lazily downloads
//!    and SHA-256 verifies [`PINNED_XQUA_VERSION`] from GitHub Releases, sharing
//!    the standard `~/.xqua` home cache.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

use anyhow::{Context as _, bail};
use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};
use tar::Archive;

use crate::{self_update, ui};

const XQUA_REPO: &str = "InTacht/xqua";
const PINNED_XQUA_VERSION: &str = "0.10.1";
const MIN_XQUA_VERSION: (u64, u64, u64) = (0, 10, 1);
const MAX_XQUA_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SHA256SUMS_BYTES: u64 = 64 * 1024;

static RESOLVED_XQUA: OnceLock<PathBuf> = OnceLock::new();

fn parse_semver_triplet(token: &str) -> Option<(u64, u64, u64)> {
    let trimmed = token.trim_start_matches('v');
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    parts.next().is_none().then_some((major, minor, patch))
}

/// Parses `major.minor.patch` from `xqua --version` output (for example
/// `xqua 0.5.0`).
fn parse_xqua_version(stdout: &str) -> Option<(u64, u64, u64)> {
    stdout.split_whitespace().find_map(parse_semver_triplet)
}

fn version_meets_minimum(version: (u64, u64, u64)) -> bool {
    version >= MIN_XQUA_VERSION
}

fn xqua_bin_name() -> &'static str {
    if cfg!(windows) { "xqua.exe" } else { "xqua" }
}

/// Release archive name for this host when `xqua` publishes a prebuilt binary.
fn xqua_asset_name() -> Option<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Some("xqua-x86_64-unknown-linux-gnu.tar.gz"),
        ("linux", "aarch64") => Some("xqua-aarch64-unknown-linux-gnu.tar.gz"),
        ("macos", "aarch64") => Some("xqua-aarch64-apple-darwin.tar.gz"),
        ("windows", "x86_64") => Some("xqua-x86_64-pc-windows-msvc.tar.gz"),
        _ => None,
    }
}

fn managed_xqua_path_with(
    flow_home: Option<&OsStr>,
    home: Option<&OsStr>,
    local_app_data: Option<&OsStr>,
) -> Option<PathBuf> {
    let root = if let Some(path) = flow_home.filter(|v| !v.is_empty()) {
        PathBuf::from(path)
    } else if cfg!(windows) {
        PathBuf::from(local_app_data.filter(|v| !v.is_empty())?).join("flow")
    } else {
        PathBuf::from(home.filter(|v| !v.is_empty())?).join(".flow")
    };
    Some(
        root.join("toolchains")
            .join("xqua")
            .join(PINNED_XQUA_VERSION)
            .join(xqua_bin_name()),
    )
}

/// Where Flow installs its managed `xqua` binary
/// (`<FLOW_HOME>/toolchains/xqua/<PINNED_XQUA_VERSION>/xqua`).
pub(crate) fn managed_xqua_path() -> Option<PathBuf> {
    managed_xqua_path_with(
        env::var_os("FLOW_HOME").as_deref(),
        env::var_os("HOME").as_deref(),
        env::var_os("LOCALAPPDATA").as_deref(),
    )
}

fn parse_sha256sums(contents: &str, asset: &str) -> Option<String> {
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches(['*', '.', '/']);
        let matches = name == asset
            || Path::new(name)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == asset);
        if matches && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn verify_sha256(bytes: &[u8], expected_hex: &str) -> anyhow::Result<()> {
    let actual = format!("{:x}", Sha256::digest(bytes));
    if !actual.eq_ignore_ascii_case(expected_hex) {
        bail!("checksum mismatch: expected {expected_hex}, got {actual}");
    }
    Ok(())
}

fn extract_xqua_from_tar_gz(archive_bytes: &[u8], dest: &Path) -> anyhow::Result<()> {
    let parent = dest
        .parent()
        .context("managed xqua path has no parent directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("create toolchain directory {}", parent.display()))?;

    let mut archive = Archive::new(GzDecoder::new(archive_bytes));
    let expected_name = xqua_bin_name();
    for entry in archive.entries().context("read xqua release archive")? {
        let mut entry = entry.context("read archive entry")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("archive entry path")?;
        let matches = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == expected_name || n == "xqua" || n == "xqua.exe");
        if !matches {
            continue;
        }

        let tmp = parent.join(format!(".xqua-bootstrap-{}.tmp", std::process::id()));
        let write_result = (|| -> anyhow::Result<()> {
            let mut file =
                fs::File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
            std::io::copy(&mut entry, &mut file)
                .with_context(|| format!("write {}", tmp.display()))?;
            file.flush()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
                    .with_context(|| format!("chmod {}", tmp.display()))?;
            }
            fs::rename(&tmp, dest)
                .with_context(|| format!("install {} -> {}", tmp.display(), dest.display()))?;
            Ok(())
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return write_result;
    }
    bail!("xqua archive did not contain `{expected_name}`")
}

fn bootstrap_xqua() -> anyhow::Result<PathBuf> {
    let asset = xqua_asset_name().context("no prebuilt xqua release for this platform")?;
    let dest = managed_xqua_path().context("cannot determine Flow toolchain directory")?;
    let tag = format!("v{PINNED_XQUA_VERSION}");
    let base = format!("https://github.com/{XQUA_REPO}/releases/download/{tag}");
    let sums_url = format!("{base}/SHA256SUMS");
    let asset_url = format!("{base}/{asset}");

    ui::note(format!(
        "installing managed xqua {PINNED_XQUA_VERSION} into {}",
        ui::path(&dest)
    ));

    let agent = self_update::agent();
    let sums_bytes = self_update::get(&agent, &sums_url)?
        .into_body()
        .with_config()
        .limit(MAX_SHA256SUMS_BYTES)
        .read_to_vec()
        .with_context(|| format!("GET {sums_url}"))?;
    let sums = String::from_utf8(sums_bytes).context("SHA256SUMS is not UTF-8")?;
    let expected =
        parse_sha256sums(&sums, asset).with_context(|| format!("{sums_url} lacks {asset}"))?;

    let mut reader = self_update::get(&agent, &asset_url)?
        .into_body()
        .into_reader();
    let mut archive_bytes = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut chunk)
            .with_context(|| format!("GET {asset_url}"))?;
        if n == 0 {
            break;
        }
        if archive_bytes.len() as u64 + n as u64 > MAX_XQUA_ARCHIVE_BYTES {
            bail!("{asset_url} exceeds {MAX_XQUA_ARCHIVE_BYTES} bytes");
        }
        archive_bytes.extend_from_slice(&chunk[..n]);
    }
    verify_sha256(&archive_bytes, &expected)?;
    extract_xqua_from_tar_gz(&archive_bytes, &dest)?;
    Ok(dest)
}

fn probe_xqua(candidate: &Path) -> bool {
    let Ok(output) = Command::new(candidate)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_xqua_version(&stdout).is_some_and(version_meets_minimum)
}

/// Resolves a compatible `xqua` binary (`>= MIN_XQUA_VERSION`), optionally
/// lazily downloading the pinned release when `auto_install` is true.
pub(crate) fn resolve_xqua(auto_install: bool) -> Option<PathBuf> {
    if env::var_os("FLOW_TOOLCHAIN")
        .as_deref()
        .is_some_and(|v| v == OsStr::new("cargo"))
    {
        return None;
    }
    if let Some(cached) = RESOLVED_XQUA.get() {
        return Some(cached.clone());
    }

    let mut candidates = Vec::new();
    if let Some(explicit) = env::var_os("FLOW_XQUA").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(explicit));
    }
    candidates.push(PathBuf::from(xqua_bin_name()));
    if let Some(managed) = managed_xqua_path() {
        candidates.push(managed);
    }

    for candidate in candidates {
        if probe_xqua(&candidate) {
            let _ = RESOLVED_XQUA.set(candidate.clone());
            return Some(candidate);
        }
    }

    if !auto_install || env::var_os("FLOW_OFFLINE").is_some_and(|v| !v.is_empty()) {
        return None;
    }

    match bootstrap_xqua() {
        Ok(path) if probe_xqua(&path) => {
            let _ = RESOLVED_XQUA.set(path.clone());
            Some(path)
        }
        Ok(path) => {
            ui::warn(format!(
                "managed xqua at {} failed version check; falling back to cargo",
                ui::path(&path)
            ));
            None
        }
        Err(err) => {
            ui::warn(format!(
                "could not bootstrap managed xqua {PINNED_XQUA_VERSION}: {err:#}; falling back to cargo"
            ));
            None
        }
    }
}

pub(crate) fn cargo_bin() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"))
}

/// Whether this machine has either a compatible `xqua` or `cargo` available.
pub(crate) fn has_rust_builder() -> bool {
    if resolve_xqua(false).is_some() {
        return true;
    }
    Command::new(cargo_bin())
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Builds the command for a checkout host build, returning `(command, used_xqua)`.
pub(crate) fn host_build_command(
    root: &Path,
    args: &[&str],
    triple: Option<&str>,
) -> (Command, bool) {
    let needs_xwin = !cfg!(windows) && triple == Some("x86_64-pc-windows-msvc");
    let use_xqua = env::var_os("CARGO").is_none()
        && !needs_xwin
        && args.first() == Some(&"build")
        && root.join("crates/flow-ios-host/Cargo.toml").is_file();

    if use_xqua && let Some(xqua) = resolve_xqua(true) {
        let mut cmd = Command::new(xqua);
        cmd.args(args).current_dir(root);
        return (cmd, true);
    }

    let mut cmd = Command::new(cargo_bin());
    cmd.args(args).current_dir(root);
    (cmd, false)
}

/// Builds an `xtask` invocation using `xqua xtask` when available.
pub(crate) fn xtask_command(root: &Path, task_args: &[&str]) -> Command {
    if env::var_os("CARGO").is_none()
        && let Some(xqua) = resolve_xqua(true)
    {
        let mut cmd = Command::new(xqua);
        cmd.arg("xtask")
            .args(task_args)
            .current_dir(root)
            .env_remove("CARGO_TARGET_DIR");
        return cmd;
    }

    let mut cmd = Command::new(cargo_bin());
    cmd.arg("xtask")
        .args(task_args)
        .current_dir(root)
        .env_remove("CARGO_TARGET_DIR");
    cmd
}

/// `xqua metadata`. Callers append `metadata` and its flags.
///
/// `FLOW_TOOLCHAIN=cargo` or `CARGO` keeps the cargo binary. Otherwise this
/// is the resolved `xqua` (or `xqua` on `PATH` when none has been probed).
pub(crate) fn cargo_metadata_command() -> Command {
    if env::var_os("CARGO").is_some()
        || env::var_os("FLOW_TOOLCHAIN")
            .as_deref()
            .is_some_and(|value| value == OsStr::new("cargo"))
    {
        return Command::new(cargo_bin());
    }
    if let Some(xqua) = resolve_xqua(false) {
        return Command::new(xqua);
    }
    Command::new(xqua_bin_name())
}

/// Returns `xqua` when available (or lazily installed), falling back to
/// `cargo` when `FLOW_TOOLCHAIN=cargo`, `CARGO` is set, or `xqua` is
/// unavailable.
pub(crate) fn xqua_or_cargo_command() -> Command {
    if env::var_os("CARGO").is_none()
        && let Some(xqua) = resolve_xqua(true)
    {
        return Command::new(xqua);
    }
    Command::new(cargo_bin())
}

/// Parses `"binary_path"` for `"tool": "tsgo"` from
/// `xqua toolchain resolve --tsgo --json`.
fn parse_tsgo_binary_path(text: &str) -> Option<PathBuf> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    if value.get("ok").and_then(|ok| ok.as_bool()) != Some(true) {
        return None;
    }
    let tools = value.get("data")?.get("tools")?.as_array()?;
    let tool = tools
        .iter()
        .find(|item| item.get("tool").and_then(|name| name.as_str()) == Some("tsgo"))?;
    let path = tool
        .get("binary_path")
        .and_then(|path| path.as_str())
        .filter(|path| !path.is_empty())?;
    Some(PathBuf::from(path))
}

/// `tsc` / `tsgo` resolved via `xqua toolchain resolve --tsgo --json`.
pub(crate) fn xqua_managed_tsgo() -> Option<PathBuf> {
    let xqua = resolve_xqua(false)?;
    let output = Command::new(xqua)
        .args(["toolchain", "resolve", "--tsgo", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let stdout = String::from_utf8(output.stdout).ok()?;
    parse_tsgo_binary_path(&stdout).filter(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, Header};

    use super::*;

    #[test]
    fn parses_and_checks_xqua_versions() {
        assert_eq!(parse_xqua_version("xqua 0.5.0\n"), Some((0, 5, 0)));
        assert_eq!(parse_xqua_version("xqua v0.5.1-rc.1"), Some((0, 5, 1)));
        assert_eq!(parse_xqua_version("cargo 1.97.0"), Some((1, 97, 0)));
        assert_eq!(parse_xqua_version("not a version"), None);

        assert!(!version_meets_minimum((0, 4, 1)));
        assert!(!version_meets_minimum((0, 4, 2)));
        assert!(!version_meets_minimum((0, 5, 0)));
        assert!(!version_meets_minimum((0, 5, 1)));
        assert!(!version_meets_minimum((0, 5, 2)));
        assert!(!version_meets_minimum((0, 6, 0)));
        assert!(!version_meets_minimum((0, 6, 1)));
        assert!(!version_meets_minimum((0, 6, 2)));
        assert!(!version_meets_minimum((0, 7, 0)));
        assert!(!version_meets_minimum((0, 8, 0)));
        assert!(!version_meets_minimum((0, 9, 0)));
        assert!(!version_meets_minimum((0, 10, 0)));
        assert!(version_meets_minimum((0, 10, 1)));
        assert!(version_meets_minimum((1, 0, 0)));
    }

    #[test]
    fn parses_sha256sums_lines_for_release_assets() {
        let digest = "a".repeat(64);
        let other = "b".repeat(64);
        let sums = format!(
            "{other}  xqua-aarch64-apple-darwin.tar.gz\n{digest} *./xqua-x86_64-unknown-linux-gnu.tar.gz\n"
        );
        assert_eq!(
            parse_sha256sums(&sums, "xqua-x86_64-unknown-linux-gnu.tar.gz").as_deref(),
            Some(digest.as_str())
        );
        assert_eq!(parse_sha256sums(&sums, "missing.tar.gz"), None);
    }

    #[test]
    fn verifies_sha256_and_rejects_mismatch() {
        let payload = b"flow-on-xqua";
        let digest = format!("{:x}", Sha256::digest(payload));
        assert!(verify_sha256(payload, &digest).is_ok());
        assert!(verify_sha256(payload, &"0".repeat(64)).is_err());
    }

    #[test]
    fn resolves_managed_xqua_path_deterministically() {
        let custom = managed_xqua_path_with(
            Some(OsStr::new("/tmp/custom-flow")),
            Some(OsStr::new("/home/dev")),
            None,
        );
        assert_eq!(
            custom,
            Some(PathBuf::from("/tmp/custom-flow/toolchains/xqua/0.10.1").join(xqua_bin_name()))
        );

        let fallback = managed_xqua_path_with(
            None,
            Some(OsStr::new("/home/dev")),
            Some(OsStr::new("C:\\Users\\dev\\AppData\\Local")),
        );
        let expected_root = if cfg!(windows) {
            PathBuf::from("C:\\Users\\dev\\AppData\\Local\\flow")
        } else {
            PathBuf::from("/home/dev/.flow")
        };
        assert_eq!(
            fallback,
            Some(
                expected_root
                    .join("toolchains")
                    .join("xqua")
                    .join("0.10.1")
                    .join(xqua_bin_name())
            )
        );
    }

    #[test]
    fn extracts_xqua_binary_from_tar_gz() {
        let mut gz_buf = Vec::new();
        {
            let encoder = GzEncoder::new(&mut gz_buf, Compression::default());
            let mut tar = Builder::new(encoder);
            let data = b"#!/bin/sh\necho xqua 0.5.0\n";
            let mut header = Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, xqua_bin_name(), &data[..])
                .unwrap();
            let encoder = tar.into_inner().unwrap();
            encoder.finish().unwrap();
        }

        let dir = env::temp_dir().join(format!("flow-toolchain-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir
            .join("toolchains")
            .join("xqua")
            .join(PINNED_XQUA_VERSION)
            .join(xqua_bin_name());
        extract_xqua_from_tar_gz(&gz_buf, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"#!/bin/sh\necho xqua 0.5.0\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&dest).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_tsgo_binary_path_from_resolve_json() {
        let valid = r#"{"v":1,"ok":true,"command":"toolchain.resolve","data":{"tools":[{"tool":"tsgo","binary_path":"/opt/xqua/tsc"}]}}"#;
        assert_eq!(
            parse_tsgo_binary_path(valid),
            Some(PathBuf::from("/opt/xqua/tsc"))
        );

        let missing_path = r#"{"v":1,"ok":true,"command":"toolchain.resolve","data":{"tools":[{"tool":"tsgo","version":"7.0.2"}]}}"#;
        assert_eq!(parse_tsgo_binary_path(missing_path), None);

        let err = r#"{"v":1,"ok":false,"command":"toolchain.resolve","error":{"code":"toolchain.not_installed"}}"#;
        assert_eq!(parse_tsgo_binary_path(err), None);
    }
}
