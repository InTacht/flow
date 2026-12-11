//! Platforms implemented outside FLOW: `--target <name>` of `flow dev`,
//! `flow run`, `flow test` and `flow package` that is none of FLOW's own targets
//! runs the executable `flow-platform-<name>` found on `PATH`, as Cargo runs
//! `cargo-<name>` for a subcommand it does not know.
//!
//! The platform gets the command and every argument but `--target`'s
//! (`flow-platform-miniprogram package . --out dist`), with the environment
//! `FLOW` (this executable: the platform builds the app's bundle with it,
//! `$FLOW build`), `FLOW_VERSION` (its version) and `FLOW_TARGET` (the name).
//! Its exit code is the command's. `docs/dev/platforms.md` describes the
//! protocol and what such a platform implements.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{Context as _, bail};
use clap::ValueEnum as _;

/// The commands whose `--target` may name a platform outside FLOW.
const COMMANDS: &[&str] = &["dev", "run", "test", "package"];

/// The prefix of a platform's executable.
pub(crate) const PREFIX: &str = "flow-platform-";

/// A command line handed to a platform outside FLOW.
#[derive(Debug, PartialEq, Eq)]
struct External {
    /// The platform's name (`--target`'s value).
    name: String,
    /// The command and its arguments without `--target` and its value.
    args: Vec<OsString>,
}

/// Runs the command line `args` (with the program name first) on a platform
/// outside FLOW when its `--target` names one: `None` when it does not (FLOW
/// parses it), else the command's exit code.
pub(crate) fn dispatch(args: &[OsString]) -> Option<anyhow::Result<ExitCode>> {
    let external = external(args)?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    Some(run(&external, &path))
}

/// The external command `args` asks for, if any.
fn external(args: &[OsString]) -> Option<External> {
    let rest = args.get(1..)?;
    // The global flags (`-v`) may come before the command.
    let command = rest
        .iter()
        .position(|a| !a.to_string_lossy().starts_with('-'))?;
    if !COMMANDS.contains(&rest[command].to_str()?) {
        return None;
    }
    let mut out = Vec::with_capacity(rest.len());
    let mut name = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].to_string_lossy();
        if i > command && name.is_none() {
            if arg == "--target" {
                name = Some(rest.get(i + 1)?.to_str()?.to_owned());
                i += 2;
                continue;
            }
            if let Some(value) = arg.strip_prefix("--target=") {
                name = Some(value.to_owned());
                i += 1;
                continue;
            }
            // `--` ends the options: what follows is not ours to read.
            if arg == "--" {
                out.extend(rest[i..].iter().cloned());
                break;
            }
        }
        out.push(rest[i].clone());
        i += 1;
    }
    let name = name?;
    (!is_builtin(&name)).then_some(External { name, args: out })
}

/// Whether `name` is one of FLOW's own targets (of any of the commands, so
/// clap reports a target a command does not take).
fn is_builtin(name: &str) -> bool {
    let run = crate::run::Target::value_variants()
        .iter()
        .filter_map(|t| t.to_possible_value());
    let package = crate::package::PackageTarget::value_variants()
        .iter()
        .filter_map(|t| t.to_possible_value());
    run.chain(package).any(|v| v.matches(name, false))
}

/// Whether `name` can name a platform: lower-case ASCII letters, digits
/// and dashes, starting with a letter.
pub(crate) fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `flow-platform-<name>`'s path among the directories of `path` (a `PATH`).
fn find(name: &str, path: &OsStr) -> Option<PathBuf> {
    let file = format!("{PREFIX}{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path)
        .map(|dir| dir.join(&file))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Where the app of the command line `args` (the command, then its
/// arguments) is looked for: the first argument naming a file or directory
/// (`flow run ./app`), else the current directory.
fn app_of(args: &[OsString]) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    args.iter()
        .skip(1)
        .take_while(|a| *a != "--")
        .filter(|a| !a.to_string_lossy().starts_with('-'))
        .map(|a| cwd.join(a))
        .find(|p| p.exists())
        .map(|p| {
            if p.is_file() {
                p.parent().map(Path::to_path_buf).unwrap_or(p)
            } else {
                p
            }
        })
        .unwrap_or(cwd)
}

/// Runs `external` with the platform a flowm of the app provides, or else
/// the one found on `path`.
fn run(external: &External, path: &OsStr) -> anyhow::Result<ExitCode> {
    let name = &external.name;
    if !valid_name(name) {
        bail!(
            "`{name}` is not a target: FLOW's are {}; a platform outside FLOW is named in lower case \
             (`--target miniprogram`)",
            builtin_names()
        );
    }
    // A platform flowm of the app first, then a platform on PATH.
    let from_app = crate::flowm::platform_program(&app_of(&external.args), name)?;
    let Some(program) = from_app.or_else(|| find(name, path)) else {
        bail!(
            "no target named `{name}`: FLOW's are {}, no flowm of the app provides it, and no \
             `{PREFIX}{name}` was found on PATH (a platform implemented outside FLOW installs it \
             there)",
            builtin_names()
        );
    };
    let flow = std::env::current_exe().context("finding the flow executable")?;
    let status = Command::new(&program)
        .args(&external.args)
        .env("FLOW", flow)
        .env("FLOW_VERSION", env!("CARGO_PKG_VERSION"))
        .env("FLOW_TARGET", name)
        .status()
        .with_context(|| format!("running {}", program.display()))?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::FAILURE,
    })
}

/// FLOW's own targets, for messages.
fn builtin_names() -> String {
    let mut names: Vec<String> = crate::run::Target::value_variants()
        .iter()
        .filter_map(|t| t.to_possible_value())
        .chain(
            crate::package::PackageTarget::value_variants()
                .iter()
                .filter_map(|t| t.to_possible_value()),
        )
        .filter(|v| !v.is_hide_set())
        .map(|v| v.get_name().to_owned())
        .collect();
    names.sort();
    names.dedup();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn builtin_targets_stay_flow_s() {
        for line in [
            "flow run . --target web",
            "flow package --target ios-simulator",
            "flow test . --target=macos",
            "flow dev",
            "flow build . --target miniprogram",
            "flow run",
        ] {
            assert_eq!(external(&args(line)), None, "{line}");
        }
    }

    #[test]
    fn other_targets_go_to_their_platform() {
        assert_eq!(
            external(&args(
                "flow -v package examples/counter --target miniprogram --out dist"
            )),
            Some(External {
                name: "miniprogram".into(),
                args: args("x -v package examples/counter --out dist")[1..].to_vec(),
            })
        );
        assert_eq!(
            external(&args("flow run --target=miniprogram .")),
            Some(External {
                name: "miniprogram".into(),
                args: args("run ."),
            })
        );
        // Past `--`, a `--target` is the platform's own argument.
        assert_eq!(external(&args("flow run . -- --target miniprogram")), None);
    }

    #[test]
    fn names_are_lower_case() {
        assert!(valid_name("miniprogram"));
        assert!(valid_name("example-os2"));
        assert!(!valid_name("Mini"));
        assert!(!valid_name("../x"));
        assert!(!valid_name("2d"));
    }

    #[cfg(unix)]
    #[test]
    fn runs_the_platform_found_on_path() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("flow-platforms-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("args.txt");
        let program = dir.join("flow-platform-demo");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\necho \"$FLOW_TARGET $*\" > '{}'\nexit 3\n",
                out.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let external = external(&args("flow package . --target demo --out dist")).unwrap();
        let code = run(&external, dir.as_os_str()).unwrap();
        assert_eq!(code, ExitCode::from(3));
        assert_eq!(
            std::fs::read_to_string(&out).unwrap().trim(),
            "demo package . --out dist"
        );
        let missing = External {
            name: "absent".into(),
            args: vec![],
        };
        let error = run(&missing, dir.as_os_str()).unwrap_err().to_string();
        assert!(error.contains("flow-platform-absent"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
