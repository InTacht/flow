//! What an installed flowm says about itself.
//!
//! A flowm is a TSX flowm (a `flow.json` with `"exports"` and no
//! `Cargo.toml`), a Rust flowm (a Cargo library with a `#[native_module]` at
//! its root), or both. A platform flowm (`"platform"`) is a crate whose
//! binary is the platform; its `#[native_module]` is optional. Its `flow.json` is its manifest when it has
//! `"exports"` or `"platform"` (an app's `flow.json` has neither), or when
//! there is no `Cargo.toml`:
//!
//! ```json
//! {
//!   "name": "acme-ui",
//!   "version": "1.4.0",
//!   "flow": "^0.3",
//!   "exports": { "acme-ui": "src/index.tsx" },
//!   "dependencies": { "acme-icons": { "github": "acme/icons", "version": "^2" } }
//! }
//! ```

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context as _, bail};

use super::dep::{self, Dep, is_package_name};
use crate::rust_app;

/// An installed flowm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Manifest {
    /// Its package name.
    pub name: String,
    pub version: semver::Version,
    /// Its TSX: specifier → entry file, relative to its directory.
    pub exports: BTreeMap<String, String>,
    /// The flowm it depends on.
    pub dependencies: Vec<Dep>,
    /// The target it provides (`--target <platform>`): a platform flowm.
    pub platform: Option<String>,
    /// Its `#[native_module]` specifier: a Rust flowm.
    pub module: Option<String>,
}

impl Manifest {
    /// Reads the flowm in `dir`, `what` naming it in errors, and checks this
    /// FLOW can use it.
    pub(crate) fn read(dir: &Path, what: &str) -> anyhow::Result<Self> {
        let cargo = dir.join("Cargo.toml");
        let cargo = cargo.is_file().then_some(cargo);
        let config: Option<serde_json::Value> =
            match flow_bundler::app_dir::read(&dir.join("flow.json")) {
                Ok(text) => Some(
                    serde_json::from_str(&text)
                        .with_context(|| format!("{what}: flow.json is not JSON"))?,
                ),
                Err(_) => None,
            };
        let config = config.filter(|c| {
            cargo.is_none() || c.get("exports").is_some() || c.get("platform").is_some()
        });
        let (mut name, mut version, mut module) = (None, None, None);
        if let Some(cargo) = &cargo {
            let text = fs::read_to_string(cargo)?;
            name = Some(rust_app::package_name(cargo)?);
            version = Some(
                package_version(&text)
                    .or_else(|| inherited_version(dir, &text))
                    .with_context(|| format!("{what}: Cargo.toml has no [package] version"))?,
            );
            // A platform flowm's crate builds the platform's binary and may
            // give the app no module of its own.
            let platform = config.as_ref().is_some_and(|c| c.get("platform").is_some());
            module = rust_app::specifier_of(dir);
            if module.is_none() && !platform {
                bail!("{what}: no #[native_module(\"...\")] at the crate's root: is this a flowm?");
            }
            let req = match flow_kernel_requirement(&text, "dependencies") {
                Some(Requirement::Workspace) => workspace_manifest(dir)
                    .and_then(|root| flow_kernel_requirement(&root, "workspace.dependencies")),
                req => req,
            };
            if let Some(Requirement::Version(req)) = req {
                check_flow(&req, &format!("{what}: Cargo.toml: flow-kernel"))?;
            }
        }
        let Some(config) = config else {
            if cargo.is_none() {
                bail!("{what}: not a flowm: it has neither flow.json nor Cargo.toml");
            }
            return Self::finish(
                dir,
                what,
                name,
                version,
                BTreeMap::new(),
                Vec::new(),
                None,
                module,
            );
        };
        let field = |key: &str| config.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        match (&name, field("name")) {
            (Some(cargo), Some(own)) if *cargo != own => {
                bail!("{what}: flow.json names it {own:?}, Cargo.toml {cargo:?}")
            }
            (None, own) => name = own,
            _ => {}
        }
        match (&version, field("version")) {
            (Some(cargo), Some(own)) if *cargo != own => {
                bail!("{what}: flow.json's version is {own}, Cargo.toml's {cargo}")
            }
            (None, own) => version = own,
            _ => {}
        }
        if let Some(req) = field("flow") {
            check_flow(&req, &format!("{what}: flow.json: \"flow\""))?;
        }
        let exports = match config.get("exports") {
            None => BTreeMap::new(),
            Some(v) => serde_json::from_value::<BTreeMap<String, String>>(v.clone()).with_context(
                || format!("{what}: flow.json: \"exports\" maps specifiers to files"),
            )?,
        };
        let dependencies = dep::read_all(&config).map_err(|e| e.context(what.to_string()))?;
        let platform = field("platform");
        Self::finish(
            dir,
            what,
            name,
            version,
            exports,
            dependencies,
            platform,
            module,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        dir: &Path,
        what: &str,
        name: Option<String>,
        version: Option<String>,
        exports: BTreeMap<String, String>,
        dependencies: Vec<Dep>,
        platform: Option<String>,
        module: Option<String>,
    ) -> anyhow::Result<Self> {
        let name = name.with_context(|| format!("{what}: flow.json has no \"name\""))?;
        if !is_package_name(&name) {
            bail!("{what}: {name:?} is not a package name");
        }
        let version = version.with_context(|| format!("{what}: flow.json has no \"version\""))?;
        let version = semver::Version::parse(&version)
            .with_context(|| format!("{what}: version {version:?} is not a semver version"))?;
        if module.is_none() && exports.is_empty() && platform.is_none() {
            bail!("{what}: flow.json has no \"exports\": a TSX flowm names its entry files there");
        }
        for (specifier, file) in &exports {
            if specifier != &name && !specifier.starts_with(&format!("{name}/")) {
                bail!("{what}: exports: {specifier:?} is not {name:?} or below it ({name}/...)");
            }
            if Some(specifier) == module.as_ref() {
                bail!("{what}: exports: {specifier:?} is its Rust module's specifier too");
            }
            if Path::new(file).is_absolute() || file.split(['/', '\\']).any(|p| p == "..") {
                bail!("{what}: exports: {file:?} is not a file inside the flowm");
            }
            if !dir.join(file).is_file() {
                bail!("{what}: exports: {specifier}: no file {file}");
            }
        }
        if let Some(p) = &platform {
            if !dir.join("Cargo.toml").is_file() {
                bail!("{what}: \"platform\" is for a flowm with Rust (it builds the platform)");
            }
            if !crate::platforms::valid_name(p) {
                bail!("{what}: platform {p:?}: lower-case letters, digits and dashes");
            }
        }
        Ok(Manifest {
            name,
            version,
            exports,
            dependencies,
            platform,
            module,
        })
    }
}

/// Checks this FLOW is a version `req` accepts.
fn check_flow(req: &str, what: &str) -> anyhow::Result<()> {
    let parsed = semver::VersionReq::parse(req)
        .with_context(|| format!("{what}: {req:?} is not a version requirement"))?;
    let mut version = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    // A nightly counts as its release, as an app's `"flow"` does.
    version.pre = semver::Prerelease::EMPTY;
    if !parsed.matches(&version) {
        bail!("{what} requires flow {req}; this is flow {version}");
    }
    Ok(())
}

/// The `[package]` version of the manifest `text`.
pub(crate) fn package_version(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package && line.starts_with("version") {
            return rust_app::toml_string(line, "version");
        }
    }
    None
}

/// The version a crate in `dir` (manifest `text`) takes from its workspace
/// (`version.workspace = true`): `[workspace.package]`'s version in its
/// [`workspace_manifest`]. A flowm developed in a workspace (the app's
/// `"path"` dependency) has one.
fn inherited_version(dir: &Path, text: &str) -> Option<String> {
    let inherits = rust_app::toml_tables(text).any(|(table, line)| {
        let line = line.replace(' ', "");
        table == "package"
            && (line.starts_with("version.workspace=true")
                || line.starts_with("version={workspace=true"))
    });
    if !inherits {
        return None;
    }
    let root = workspace_manifest(dir)?;
    rust_app::toml_tables(&root)
        .find(|(table, line)| *table == "workspace.package" && line.starts_with("version"))
        .and_then(|(_, line)| rust_app::toml_string(line, "version"))
}

/// The manifest of the workspace the crate in `dir` belongs to, as Cargo
/// finds it: the nearest manifest from `dir` up with a `[workspace]`. That
/// is the crate's own when the crate is the workspace's root package.
fn workspace_manifest(dir: &Path) -> Option<String> {
    let dir = dir.canonicalize().ok()?;
    dir.ancestors().find_map(|d| {
        let text = fs::read_to_string(d.join("Cargo.toml")).ok()?;
        text.lines()
            .map(str::trim)
            .any(|l| l == "[workspace]" || l.starts_with("[workspace."))
            .then_some(text)
    })
}

/// How a manifest requires `flow-kernel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Requirement {
    /// A version requirement (`"0.2"`, `">=0.2, <0.4"`).
    Version(String),
    /// The workspace's (`flow-kernel.workspace = true`), to be read from its
    /// `[workspace.dependencies]`.
    Workspace,
}

/// How `flow-kernel` is required in the `table` of the manifest `text`
/// (`dependencies`, or a workspace root's `workspace.dependencies`):
/// `flow-kernel = "0.2"`, `flow-kernel = { version = "0.2", .. }`, or from the
/// workspace with `flow-kernel.workspace = true` or `{ workspace = true, .. }`.
/// `None` when it names no version (`{ path = ".." }`) or is not there.
pub(crate) fn flow_kernel_requirement(text: &str, table: &str) -> Option<Requirement> {
    for (in_table, line) in rust_app::toml_tables(text) {
        if in_table != table {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.replace(' ', "");
        let value = value.split(" #").next()?.trim();
        if key == "flow-kernel.workspace" {
            return (value == "true").then_some(Requirement::Workspace);
        }
        if key != "flow-kernel" {
            continue;
        }
        if !value.starts_with('{') {
            return Some(Requirement::Version(value.trim_matches('"').to_owned()));
        }
        if value.replace(' ', "").contains("workspace=true") {
            return Some(Requirement::Workspace);
        }
        return rust_app::toml_string(value, "version").map(Requirement::Version);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(label: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("flow-manifest-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        d
    }

    #[test]
    fn a_workspace_member_takes_the_workspace_version() {
        let root = dir("workspace");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"0.3.1\"\n",
        )
        .unwrap();
        let d = root.join("crates/acme-gauge");
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(
            d.join("src/lib.rs"),
            "#[native_module(\"acme-gauge\")]\nfn native(r: &mut Registry) {}\n",
        )
        .unwrap();
        for version in ["version.workspace = true", "version = { workspace = true }"] {
            fs::write(
                d.join("Cargo.toml"),
                format!("[package]\nname = \"acme-gauge\"\n{version}\n\n[dependencies]\nflow-kernel.workspace = true\n"),
            )
            .unwrap();
            let m = Manifest::read(&d, "acme-gauge").unwrap();
            assert_eq!(m.version, semver::Version::new(0, 3, 1), "{version}");
        }
        // Outside a workspace nothing is inherited.
        fs::write(root.join("Cargo.toml"), "[package]\nname = \"other\"\n").unwrap();
        assert!(Manifest::read(&d, "acme-gauge").is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_tsx_flowm_is_read() {
        let d = dir("tsx");
        fs::write(d.join("src/index.tsx"), "export const a = 1;").unwrap();
        fs::write(
            d.join("flow.json"),
            r#"{ "name": "acme-ui", "version": "1.4.0", "flow": ">=0.1",
                "exports": { "acme-ui": "src/index.tsx" },
                "dependencies": { "acme-icons": { "github": "acme/icons", "version": "^2" } } }"#,
        )
        .unwrap();
        let m = Manifest::read(&d, "acme-ui").unwrap();
        assert_eq!(m.name, "acme-ui");
        assert_eq!(m.version.to_string(), "1.4.0");
        assert_eq!(m.exports["acme-ui"], "src/index.tsx");
        assert_eq!(m.dependencies[0].name, "acme-icons");
        assert_eq!(m.module, None);
        // An export outside it, of another name, or missing: refused.
        for exports in [
            r#"{ "acme-ui": "../x.tsx" }"#,
            r#"{ "other": "src/index.tsx" }"#,
            r#"{ "acme-ui": "src/none.tsx" }"#,
            r#"{}"#,
        ] {
            fs::write(
                d.join("flow.json"),
                format!(r#"{{ "name": "acme-ui", "version": "1.4.0", "exports": {exports} }}"#),
            )
            .unwrap();
            assert!(Manifest::read(&d, "acme-ui").is_err(), "{exports}");
        }
        // A newer FLOW required.
        fs::write(
            d.join("flow.json"),
            r#"{ "name": "acme-ui", "version": "1.4.0", "flow": ">=99", "exports": { "acme-ui": "src/index.tsx" } }"#,
        )
        .unwrap();
        let err = Manifest::read(&d, "acme-ui").unwrap_err().to_string();
        assert!(err.contains("requires flow >=99"), "{err}");
        fs::remove_dir_all(&d).unwrap();
        let empty = dir("empty");
        assert!(Manifest::read(&empty, "x").is_err());
        fs::remove_dir_all(&empty).unwrap();
    }

    #[test]
    fn a_rust_flowm_is_read_from_its_crate() {
        let d = dir("rust");
        fs::write(
            d.join("Cargo.toml"),
            "[package]\nname = \"acme-gauge\"\nversion = \"0.1.0\"\n\n[dependencies]\nflow-kernel = \">=0.1\"\n",
        )
        .unwrap();
        fs::write(
            d.join("src/lib.rs"),
            "#[native_module(\"acme-gauge\")]\nfn native(r: &mut Registry) {}\n",
        )
        .unwrap();
        // An app's flow.json beside it (a demo) is not its manifest.
        fs::write(
            d.join("flow.json"),
            r#"{ "name": "Gauge Demo", "version": "9.0.0" }"#,
        )
        .unwrap();
        let m = Manifest::read(&d, "acme-gauge").unwrap();
        assert_eq!(m.name, "acme-gauge");
        assert_eq!(m.module.as_deref(), Some("acme-gauge"));
        assert!(m.dependencies.is_empty());
        // A platform flowm.
        fs::write(
            d.join("flow.json"),
            r#"{ "platform": "harmony", "exports": {} }"#,
        )
        .unwrap();
        let m = Manifest::read(&d, "acme-gauge").unwrap();
        assert_eq!(m.platform.as_deref(), Some("harmony"));
        // A platform flowm's crate needs no module of its own: it builds the
        // platform's binary.
        fs::write(d.join("src/lib.rs"), "pub fn backend() {}\n").unwrap();
        let m = Manifest::read(&d, "acme-gauge").unwrap();
        assert_eq!(m.platform.as_deref(), Some("harmony"));
        assert_eq!(m.module, None);
        fs::write(d.join("flow.json"), r#"{ "exports": {} }"#).unwrap();
        assert!(Manifest::read(&d, "acme-gauge").is_err());
        fs::write(
            d.join("src/lib.rs"),
            "#[native_module(\"acme-gauge\")]\nfn native(r: &mut Registry) {}\n",
        )
        .unwrap();
        fs::write(
            d.join("flow.json"),
            r#"{ "platform": "harmony", "exports": {} }"#,
        )
        .unwrap();
        fs::write(d.join("flow.json"), r#"{ "name": "other", "exports": {} }"#).unwrap();
        assert!(Manifest::read(&d, "acme-gauge").is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn flow_kernel_requirement_is_read() {
        let req = |t: &str| flow_kernel_requirement(t, "dependencies");
        let version = |v: &str| Some(Requirement::Version(v.to_owned()));
        assert_eq!(
            req("[dependencies]\nflow-kernel = \"0.2\"\n"),
            version("0.2")
        );
        assert_eq!(
            req(
                "[dependencies]\nflow-kernel = { version = \">=0.2, <0.4\", features = [\"x\"] }\n"
            ),
            version(">=0.2, <0.4")
        );
        assert_eq!(req("[dev-dependencies]\nflow-kernel = \"0.2\"\n"), None);
        assert_eq!(
            req("[dependencies]\nflow-kernel = { path = \"../core\" }\n"),
            None
        );
        for line in [
            "flow-kernel.workspace = true",
            "flow-kernel = { workspace = true, features = [\"x\"] }",
        ] {
            assert_eq!(
                req(&format!("[dependencies]\n{line}\n")),
                Some(Requirement::Workspace),
                "{line}"
            );
        }
        assert_eq!(
            flow_kernel_requirement(
                "[workspace.dependencies]\nflow-kernel = { version = \"0.2\", path = \"crates/flow-kernel\" }\n",
                "workspace.dependencies"
            ),
            version("0.2")
        );
    }

    /// A flowm that is its workspace's root package takes its version and its
    /// `flow-kernel` requirement from its own `[workspace.*]` tables, and the
    /// requirement it inherits is checked as one it writes out.
    #[test]
    fn a_workspace_root_package_inherits_from_itself() {
        let d = dir("workspace-root");
        fs::write(
            d.join("src/lib.rs"),
            "#[native_module(\"acme-gauge\")]\nfn native(r: &mut Registry) {}\n",
        )
        .unwrap();
        let manifest = |flow_kernel: &str| {
            format!(
                "[package]\nname = \"acme-gauge\"\nversion.workspace = true\n\n\
                 [dependencies]\nflow-kernel.workspace = true\n\n\
                 [workspace]\nmembers = [\".\"]\n\n\
                 [workspace.package]\nversion = \"0.3.0\"\n\n\
                 [workspace.dependencies]\nflow-kernel = \"{flow_kernel}\"\n"
            )
        };
        fs::write(d.join("Cargo.toml"), manifest(">=0.1")).unwrap();
        let m = Manifest::read(&d, "acme-gauge").unwrap();
        assert_eq!(m.version, semver::Version::new(0, 3, 0));

        fs::write(d.join("Cargo.toml"), manifest("<0.1")).unwrap();
        let err = Manifest::read(&d, "acme-gauge").unwrap_err().to_string();
        assert!(err.contains("flow-kernel"), "{err}");
        fs::remove_dir_all(&d).unwrap();
    }
}
