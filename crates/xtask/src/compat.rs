//! `cargo xtask compat`: holds this checkout to what FLOW's releases froze.
//! The record and its checks live in their own repository,
//! `InTacht/flow-compat`, so no change here can rewrite them
//! (docs/dev/compatibility.md). It is checked out into `target/flow-compat/`
//! next to a link to this checkout (`target/flow-compat/flow`), the `../flow`
//! its crates depend on, and run with this checkout's `flow` and Cargo
//! cache: the apps of `tests/compat/` built and run, and every recorded
//! release still offered and its apps still running.
//!
//! `record <version>` records this checkout as a release in that checkout
//! of `flow-compat`, to commit there.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::Context as _;

use crate::{android::root, term};

/// Environment variable specifying an external compat repository URL.
const REPO_ENV: &str = "FLOW_COMPAT_REPO";

pub(crate) fn compat(record: Option<&str>) -> anyhow::Result<()> {
    let root = root();
    let repo = match checkout(&root)? {
        Some(repo) => repo,
        None => {
            if record.is_some() {
                anyhow::bail!(
                    "set {REPO_ENV} to a compat repository URL (or populate target/flow-compat/flow-compat) before recording a release"
                );
            }
            term::cargo(
                crate::cargo::command("build")
                    .current_dir(&root)
                    .args(["-p", "flow-command"]),
                "flow",
            )?;
            term::done(
                "0.1.0 pre-release: no external compat repository configured; built flow-command",
            );
            return Ok(());
        }
    };
    term::cargo(
        crate::cargo::command("build")
            .current_dir(&root)
            .args(["-p", "flow-command"]),
        "flow",
    )?;
    // The versions this checkout builds with, so the Cargo cache serves
    // both.
    std::fs::copy(root.join("Cargo.lock"), repo.join("Cargo.lock"))
        .context("copy Cargo.lock to flow-compat")?;
    // Not `--locked`: this workspace's lock lacks flow-compat's own
    // packages, which cargo adds to the copy.
    let mut cargo = crate::cargo::unlocked(if record.is_some() { "run" } else { "test" });
    cargo.current_dir(&repo);
    // Cargo's own option, so before `run`'s `--`.
    cargo.arg("--target-dir").arg(root.join("target"));
    // The cases use shaders, EmojiPicker and WebSockets, all opt-in runtime features.
    cargo.args([
        "--features",
        "flow-kernel/shader,flow-base/emoji-picker,flow-engine/websocket",
    ]);
    if let Some(version) = record {
        cargo.args(["--", "record", version]);
    }
    term::run(&mut cargo)?;
    match record {
        None => term::done("compatible with every recorded release"),
        Some(version) => term::done(format!(
            "recorded v{} in {}: commit it there and open a pull request",
            version.trim_start_matches('v'),
            repo.display()
        )),
    }
    Ok(())
}

/// `target/flow-compat/flow-compat`, cloned from `FLOW_COMPAT_REPO` or brought
/// up to date if present, with `target/flow-compat/flow` linked to `root`.
fn checkout(root: &Path) -> anyhow::Result<Option<PathBuf>> {
    let dir = root.join("target/flow-compat");
    let repo = dir.join("flow-compat");
    if repo.join(".git").exists() {
        let status = Command::new("git")
            .current_dir(&repo)
            .args(["status", "--porcelain"])
            .output()
            .context("git status")?;
        if status.stdout.is_empty() {
            term::run(Command::new("git").current_dir(&repo).args([
                "pull",
                "--ff-only",
                "--quiet",
            ]))?;
        } else {
            term::warn(format!("{} has changes: used as it is", repo.display()));
        }
    } else if let Ok(url) = std::env::var(REPO_ENV)
        && !url.trim().is_empty()
    {
        std::fs::create_dir_all(&dir)?;
        term::run(
            Command::new("git")
                .args(["clone", "--quiet", url.trim()])
                .arg(&repo),
        )?;
    } else {
        return Ok(None);
    }
    let link = dir.join("flow");
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_dir(&link);
    let root = std::fs::canonicalize(root)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&root, &link)?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&root, &link).context(
        "link target/flow-compat/flow to this checkout (Windows needs Developer Mode for links)",
    )?;
    Ok(Some(repo))
}
