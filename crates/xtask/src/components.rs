//! Release component archives.
//!
//! `flow component add` downloads `flow-<name>.tar.gz` or
//! `flow-<name>-<host>.tar.gz` from the same GitHub Release as the CLI
//! (`crates/flow-command/src/component.rs`). Each archive is one `flow/`
//! directory: the component's runtime paths, plus `components/<name>.json`
//! (`version`, `commit`) which must match the CLI (`FLOW_GIT_SHA`, seven hex
//! digits). The host archive keeps this machine's desktop runtime only.
//!
//! The names and paths here are the release workflow's contract with that
//! CLI. A change to either file has to land in both.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, bail};

/// Hosts the release workflow publishes (`self_update::host`).
pub(crate) const RELEASE_HOSTS: &[&str] = &[
    "linux-x86_64",
    "linux-arm64",
    "macos-arm64",
    "macos-x86_64",
    "windows-x86_64",
];

struct Component {
    name: &'static str,
    /// Archive name includes the host (`flow-tui-macos-arm64.tar.gz`).
    per_host: bool,
    /// `None`: every [`RELEASE_HOSTS`] entry.
    hosts: Option<&'static [&'static str]>,
    /// Paths relative to the distribution root. All of them must exist.
    paths: &'static [&'static str],
}

/// The components `flow component list` publishes, in that order.
const COMPONENTS: &[Component] = &[
    Component {
        name: "android",
        per_host: false,
        hosts: None,
        paths: &[
            "runtime/android/release/classes.dex",
            "runtime/android/release/lib",
            "runtime/android/dev/classes.dex",
            "runtime/android/dev/lib",
        ],
    },
    Component {
        name: "android-symbols",
        per_host: false,
        hosts: None,
        paths: &[
            "runtime/android/release/symbols",
            "runtime/android/dev/symbols",
        ],
    },
    Component {
        name: "ios",
        per_host: true,
        hosts: Some(&["macos-arm64"]),
        paths: &["runtime/ios"],
    },
    Component {
        name: "web",
        per_host: false,
        hosts: None,
        paths: &["runtime/web"],
    },
    Component {
        name: "gpui",
        per_host: true,
        hosts: None,
        paths: &["runtime/gpui"],
    },
    Component {
        name: "tui",
        per_host: true,
        hosts: None,
        paths: &["runtime/tui"],
    },
];

fn named(name: &str) -> anyhow::Result<&Component> {
    COMPONENTS
        .iter()
        .find(|component| component.name == name)
        .with_context(|| format!("no component {name}"))
}

fn for_host(component: &Component, host: &str) -> bool {
    component.hosts.is_none_or(|hosts| hosts.contains(&host))
}

/// Release asset file name for `host`.
fn asset_name(component: &Component, host: &str) -> String {
    if component.per_host {
        format!("flow-{}-{host}.tar.gz", component.name)
    } else {
        format!("flow-{}.tar.gz", component.name)
    }
}

/// Packs every component present under `dist` (the `flow/` directory of a
/// staged release) into `out`, then removes those paths from `dist`.
/// `require` names components that must be packed for `host`.
pub(crate) fn pack(
    dist: &Path,
    out: &Path,
    host: &str,
    version: &str,
    commit: &str,
    require: &[String],
) -> anyhow::Result<Vec<String>> {
    if !RELEASE_HOSTS.contains(&host) {
        bail!("no release host {host}");
    }
    if version.is_empty() || version.chars().any(|c| c.is_control() || c == '"') {
        bail!("version must be plain text");
    }
    if commit.len() != 7 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("commit must be the CLI's seven-digit FLOW_GIT_SHA, not {commit}");
    }
    fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    let record = serde_json::to_vec_pretty(&serde_json::json!({
        "version": version,
        "commit": commit,
    }))?;
    let mut written = Vec::new();
    for component in COMPONENTS {
        if !for_host(component, host) {
            continue;
        }
        let present: Vec<_> = component
            .paths
            .iter()
            .filter(|path| dist.join(path).exists())
            .copied()
            .collect();
        if present.is_empty() {
            continue;
        }
        if present.len() != component.paths.len() {
            bail!(
                "the distribution holds only part of `{}`: {}",
                component.name,
                present.join(", ")
            );
        }
        let name = asset_name(component, host);
        let archive = out.join(&name);
        write_archive(dist, component, &record, &archive)?;
        for path in component.paths {
            remove_path(&dist.join(path))?;
            remove_empty_parents(dist, path);
        }
        written.push(name);
    }
    for required in require {
        let component = named(required)?;
        if !for_host(component, host) {
            bail!("the component `{required}` is not published for {host}");
        }
        let name = asset_name(component, host);
        if !written.iter().any(|packed| packed == &name) {
            bail!(
                "required component `{required}` was not in {}",
                dist.display()
            );
        }
    }
    Ok(written)
}

fn write_archive(
    dist: &Path,
    component: &Component,
    record: &[u8],
    to: &Path,
) -> anyhow::Result<()> {
    let file = fs::File::create(to).with_context(|| format!("create {}", to.display()))?;
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    tar.follow_symlinks(false);
    for path in component.paths {
        let source = dist.join(path);
        let name = Path::new("flow").join(path);
        let packed = if source.is_dir() {
            tar.append_dir_all(&name, &source)
        } else {
            tar.append_path_with_name(&source, &name)
        };
        packed.with_context(|| format!("pack {}", source.display()))?;
    }
    let mut header = tar::Header::new_gnu();
    header.set_size(record.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(
        &mut header,
        Path::new("flow/components").join(format!("{}.json", component.name)),
        record,
    )?;
    tar.into_inner()?
        .finish()
        .with_context(|| format!("write {}", to.display()))?;
    Ok(())
}

fn remove_empty_parents(root: &Path, path: &str) {
    let mut dir = Path::new(path).parent();
    while let Some(relative) = dir.filter(|dir| !dir.as_os_str().is_empty()) {
        if fs::remove_dir(root.join(relative)).is_err() {
            break;
        }
        dir = relative.parent();
    }
}

fn remove_path(path: &Path) -> anyhow::Result<()> {
    let result = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(_) => return Ok(()),
    };
    result.with_context(|| format!("remove {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flow-xtask-components-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(root: &Path, relative: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, relative).unwrap();
    }

    fn stage_all(dist: &Path) {
        for relative in [
            "bin/flow",
            "runtime/macos/flow-macos-host",
            "runtime/web/flow-browser.wasm",
            "runtime/web/flow-dev.wasm",
            "runtime/web/flow.js",
            "runtime/web/browser/dom.js",
            "runtime/android/release/classes.dex",
            "runtime/android/release/lib/arm64-v8a/libflow.so",
            "runtime/android/dev/classes.dex",
            "runtime/android/dev/lib/arm64-v8a/libflow.so",
            "runtime/android/release/symbols/arm64-v8a/libflow.so",
            "runtime/android/dev/symbols/arm64-v8a/libflow.so",
            "runtime/ios/iphoneos/flow-ios-app",
            "runtime/ios/iphonesimulator/flow-ios-app",
            "runtime/ios/iphonesimulator/flow-ios-host",
            "runtime/ios/maccatalyst/flow-ios-host",
            "runtime/tui/flow-tui-host",
            "runtime/gpui/flow-gpui-host",
        ] {
            touch(dist, relative);
        }
    }

    fn unpack(archive: &Path, into: &Path) {
        let file = fs::File::open(archive).unwrap();
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        tar.unpack(into).unwrap();
    }

    #[test]
    fn asset_names_match_flow_component_add() {
        let web = named("web").unwrap();
        let android = named("android").unwrap();
        let ios = named("ios").unwrap();
        let tui = named("tui").unwrap();
        assert_eq!(asset_name(web, "macos-arm64"), "flow-web.tar.gz");
        assert_eq!(asset_name(web, "linux-x86_64"), "flow-web.tar.gz");
        assert_eq!(asset_name(android, "linux-x86_64"), "flow-android.tar.gz");
        assert_eq!(
            asset_name(named("android-symbols").unwrap(), "linux-x86_64"),
            "flow-android-symbols.tar.gz"
        );
        assert_eq!(
            asset_name(ios, "macos-arm64"),
            "flow-ios-macos-arm64.tar.gz"
        );
        assert!(!for_host(ios, "linux-x86_64"));
        assert!(!for_host(ios, "macos-x86_64"));
        assert!(for_host(ios, "macos-arm64"));
        assert_eq!(
            asset_name(tui, "macos-arm64"),
            "flow-tui-macos-arm64.tar.gz"
        );
        assert_eq!(
            asset_name(tui, "linux-arm64"),
            "flow-tui-linux-arm64.tar.gz"
        );
        assert_eq!(
            asset_name(tui, "windows-x86_64"),
            "flow-tui-windows-x86_64.tar.gz"
        );
        assert_eq!(
            asset_name(named("gpui").unwrap(), "linux-x86_64"),
            "flow-gpui-linux-x86_64.tar.gz"
        );
    }

    #[test]
    fn packed_runtimes_keep_the_files_flow_run_reads() {
        let dir = temp("pack");
        let dist = dir.join("flow");
        stage_all(&dist);
        let out = dir.join("out");
        let written = pack(
            &dist,
            &out,
            "macos-arm64",
            "0.2.1",
            "abcdef0",
            &[
                "web".into(),
                "android".into(),
                "android-symbols".into(),
                "ios".into(),
                "tui".into(),
            ],
        )
        .unwrap();
        let expected = [
            "flow-android.tar.gz",
            "flow-android-symbols.tar.gz",
            "flow-ios-macos-arm64.tar.gz",
            "flow-web.tar.gz",
            "flow-gpui-macos-arm64.tar.gz",
            "flow-tui-macos-arm64.tar.gz",
        ];
        assert_eq!(
            written.iter().map(String::as_str).collect::<Vec<_>>(),
            expected
        );
        // The desktop runtime stays in the host archive.
        assert!(dist.join("bin/flow").is_file());
        assert!(dist.join("runtime/macos/flow-macos-host").is_file());
        assert!(!dist.join("runtime/web").exists());
        assert!(!dist.join("runtime/ios").exists());
        assert!(!dist.join("runtime/tui").exists());
        assert!(!dist.join("runtime/android").exists());
        assert!(!dist.join("runtime/gpui").exists());

        let checks = [
            (
                "flow-web.tar.gz",
                "web",
                &[
                    "flow/runtime/web/flow-browser.wasm",
                    "flow/runtime/web/flow-dev.wasm",
                    "flow/runtime/web/flow.js",
                    "flow/runtime/web/browser/dom.js",
                ][..],
            ),
            (
                "flow-android.tar.gz",
                "android",
                &[
                    "flow/runtime/android/release/classes.dex",
                    "flow/runtime/android/release/lib/arm64-v8a/libflow.so",
                    "flow/runtime/android/dev/classes.dex",
                    "flow/runtime/android/dev/lib/arm64-v8a/libflow.so",
                ][..],
            ),
            (
                "flow-ios-macos-arm64.tar.gz",
                "ios",
                &[
                    "flow/runtime/ios/iphoneos/flow-ios-app",
                    "flow/runtime/ios/iphonesimulator/flow-ios-app",
                    "flow/runtime/ios/iphonesimulator/flow-ios-host",
                    "flow/runtime/ios/maccatalyst/flow-ios-host",
                ][..],
            ),
            (
                "flow-tui-macos-arm64.tar.gz",
                "tui",
                &["flow/runtime/tui/flow-tui-host"][..],
            ),
        ];
        for (archive, name, files) in checks {
            let unpacked = dir.join(name);
            unpack(&out.join(archive), &unpacked);
            let record: serde_json::Value = serde_json::from_slice(
                &fs::read(unpacked.join(format!("flow/components/{name}.json"))).unwrap(),
            )
            .unwrap();
            assert_eq!(record["version"], "0.2.1");
            assert_eq!(record["commit"], "abcdef0");
            for file in files {
                let path = unpacked.join(file);
                assert!(path.is_file(), "missing {file}");
                let staged = file.strip_prefix("flow/").unwrap();
                assert_eq!(fs::read(&path).unwrap(), staged.as_bytes());
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ios_is_not_packed_for_linux_and_a_missing_requirement_fails() {
        let dir = temp("linux");
        let dist = dir.join("flow");
        stage_all(&dist);
        touch(&dist, "runtime/tui/flow-tui-host");
        let out = dir.join("out");
        let written = pack(
            &dist,
            &out,
            "linux-x86_64",
            "0.2.1",
            "abcdef0",
            &["tui".into()],
        )
        .unwrap();
        assert!(
            written
                .iter()
                .any(|name| name == "flow-tui-linux-x86_64.tar.gz")
        );
        assert!(!written.iter().any(|name| name.contains("ios")));
        assert!(!out.join("flow-ios-linux-x86_64.tar.gz").exists());
        // iOS bytes were not this host's component, so they stay put.
        assert!(dist.join("runtime/ios/maccatalyst/flow-ios-host").is_file());

        let error = pack(
            &dist,
            &dir.join("out2"),
            "linux-arm64",
            "0.2.1",
            "abcdef0",
            &["ios".into()],
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("not published"), "{error}");

        let bare = temp("bare");
        let error = pack(
            &bare.join("flow"),
            &bare.join("out"),
            "windows-x86_64",
            "0.2.1",
            "abcdef0",
            &["tui".into()],
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("required component `tui`"), "{error}");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&bare);
    }
}
