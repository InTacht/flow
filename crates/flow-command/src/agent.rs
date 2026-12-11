//! `agent.exe` for flow. The Windows Cursor CLI ships as `agent.cmd`, and flow
//! only launches `.exe` files. This finds the newest installed CLI and runs
//! its `node.exe` on `index.js`, forwarding arguments and stdio.

use std::{
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let code = match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("agent: {err}");
            1
        }
    };
    std::process::exit(code);
}

fn run() -> io::Result<i32> {
    let version = latest_version(&versions_dir()?)?;
    let mut cmd = Command::new(version.join("node.exe"));
    cmd.arg(version.join("index.js"))
        .args(env::args_os().skip(1))
        .env("CURSOR_INVOKED_AS", "agent");
    let status = cmd.status()?;
    Ok(status.code().unwrap_or(1))
}

fn versions_dir() -> io::Result<PathBuf> {
    let local = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData").join("Local"))
        })
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "LOCALAPPDATA is unset"))?;
    Ok(local.join("cursor-agent").join("versions"))
}

fn latest_version(dir: &Path) -> io::Result<PathBuf> {
    let mut best: Option<(u32, String, PathBuf)> = None;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(key) = version_key(&name) else {
            continue;
        };
        let replace = best
            .as_ref()
            .is_none_or(|(prev, prev_name, _)| (key, name.as_str()) > (*prev, prev_name.as_str()));
        if replace {
            best = Some((key, name, entry.path()));
        }
    }
    best.map(|(_, _, path)| path).ok_or_else(|| {
        io::Error::new(
            ErrorKind::NotFound,
            "no Cursor agent version under LOCALAPPDATA\\cursor-agent\\versions",
        )
    })
}

/// `YYYY.M.D-…` from the Cursor CLI's version directory names.
fn version_key(name: &str) -> Option<u32> {
    let (date, _) = name.split_once('-')?;
    let mut parts = date.split('.');
    let year: u32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(year * 10_000 + month * 100 + day)
}
