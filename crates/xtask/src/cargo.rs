//! The cargo commands xtask starts, each by the cargo that runs xtask.
//!
//! Cargo passes no `--locked` on to the cargo processes a command starts
//! (no environment variable carries it), so `cargo --locked xtask dist`
//! alone still lets every nested build resolve dependencies again and
//! write the lock file it finds. Above all `crates/gpui/Cargo.lock`: the
//! GPUI backend is a workspace of its own, whose lock the outer cargo never
//! reads, and a stale one would be rewritten and the GPUI host shipped
//! from versions no committed lock records. So the tasks' builds say
//! `--locked` themselves ([`command`]) and fail on a stale lock instead.
//! The root workspace's lock is current by the time they run: the outer
//! `cargo run -p xtask` has resolved that same workspace.

use std::{
    env,
    ffi::OsStr,
    process::{Command, Stdio},
    sync::OnceLock,
};

const MIN_XQUA_VERSION: (u64, u64, u64) = (0, 11, 0);

fn parse_xqua_version(stdout: &str) -> Option<(u64, u64, u64)> {
    stdout.split_whitespace().find_map(|token| {
        let core = token.trim_start_matches('v').split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts.next()?.parse::<u64>().ok()?;
        parts.next().is_none().then_some((major, minor, patch))
    })
}

/// Whether `xqua` (`>= 0.11.0`) is installed on `PATH` and not overridden by
/// `CARGO` or `FLOW_TOOLCHAIN=cargo`.
pub(crate) fn xqua_available() -> bool {
    if env::var_os("CARGO").is_some()
        || env::var_os("FLOW_TOOLCHAIN")
            .as_deref()
            .is_some_and(|v| v == OsStr::new("cargo"))
    {
        return false;
    }
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        Command::new("xqua")
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|out| {
                out.status.success()
                    && parse_xqua_version(&String::from_utf8_lossy(&out.stdout))
                        .is_some_and(|v| v >= MIN_XQUA_VERSION)
            })
    })
}

/// Runs `xqua <subcommand>` when `xqua` is available on `PATH`, falling back
/// to unlocked `cargo <subcommand>`.
pub(crate) fn xqua_or_cargo(subcommand: &str) -> Command {
    if xqua_available() {
        let mut cmd = Command::new("xqua");
        cmd.arg(subcommand);
        return cmd;
    }
    unlocked(subcommand)
}

/// Runs `xqua <subcommand>` when `xqua` (`>= 0.11.0`) is available on `PATH`,
/// falling back to `cargo <subcommand> --locked`.
pub(crate) fn command(subcommand: &str) -> Command {
    if xqua_available() {
        let mut cmd = Command::new("xqua");
        cmd.arg(subcommand);
        return cmd;
    }
    cargo_locked(subcommand)
}

/// `cargo <subcommand> --locked` for workspaces that `xqua` cannot yet check
/// or build natively.
///
/// ceiling: `xqua` 0.10.1 hits `engine.hash: Is a directory (os error 21)`
/// while checking `crates/gpui/Cargo.toml`.
/// revisit: `xqua` hasher fix for directory inputs.
pub(crate) fn cargo_locked(subcommand: &str) -> Command {
    let mut cmd = unlocked(subcommand);
    cmd.arg("--locked");
    cmd
}

/// `cargo <subcommand>`, free to update the lock file: only where that is
/// the point, the development loop's rebuilds (`cargo run`, after the
/// developer edits a manifest) and flow-compat's run on a copy of this
/// workspace's lock, which lacks flow-compat's own packages.
///
/// ceiling: retained for `--target-dir` uplift fallback paths. `metadata`
/// itself goes through `xqua metadata` (`flow-command`'s seam).
pub(crate) fn unlocked(subcommand: &str) -> Command {
    let mut cmd = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cmd.arg(subcommand);
    cmd
}

#[cfg(test)]
mod tests {
    use super::{MIN_XQUA_VERSION, cargo_locked, parse_xqua_version, unlocked};

    #[test]
    fn locked_follows_the_subcommand_before_any_double_dash() {
        for subcommand in ["build", "rustc", "clippy", "metadata"] {
            let mut cmd = cargo_locked(subcommand);
            cmd.args(["-p", "flow-command", "--", "-D", "warnings"]);
            let args: Vec<_> = cmd.get_args().collect();
            assert_eq!(
                args,
                [
                    subcommand,
                    "--locked",
                    "-p",
                    "flow-command",
                    "--",
                    "-D",
                    "warnings"
                ]
            );
        }
    }

    #[test]
    fn parses_xqua_version_for_xtask_availability() {
        assert_eq!(parse_xqua_version("xqua 0.5.0\n"), Some((0, 5, 0)));
        assert!(parse_xqua_version("xqua 0.4.2").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.5.2").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.6.0").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.6.2").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.7.0").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.8.0").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.9.0").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.10.0").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.10.3").unwrap() < MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua 0.11.0").unwrap() >= MIN_XQUA_VERSION);
        assert!(parse_xqua_version("xqua v0.11.0-dev").unwrap() >= MIN_XQUA_VERSION);
    }

    #[test]
    fn the_development_loop_may_update_the_lock() {
        let cmd = unlocked("build");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, ["build"]);
    }
}
