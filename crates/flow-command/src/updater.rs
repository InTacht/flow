//! The toolchain's side of app updates (`docs/dev/updater.md`): `flow.json`'s
//! `"updater"` goes into the package, packages also leave an archive named
//! for their platform, and `flow update-manifest` writes the manifest
//! describing the archives of one version and a signed package of the app's
//! code (`--package`).

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, bail};
use flow_updater::{
    Asset, CONFIG_ASSET, Config, MANIFEST, Manifest, PackageAsset, Packages, SIGNATURE,
};
use serde::Deserialize;

use crate::{package::AppConfig, ui};

/// `flow.json`'s `"updater"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdaterConfig {
    /// `owner/repo`: updates from its GitHub Releases.
    pub(crate) github: Option<String>,
    /// The manifest's URL on a host of the app's own.
    pub(crate) url: Option<String>,
    /// Other manifests the app's code may check instead, by name
    /// (`checkForUpdate({ channel })`).
    #[serde(default)]
    pub(crate) channels: std::collections::BTreeMap<String, String>,
    /// The manifests' Ed25519 key (`flow keygen`'s `.pub`).
    pub(crate) public_key: Option<String>,
    /// Signed packages of the app's code the app runs over the air.
    pub(crate) packages: Option<PackagesConfig>,
    /// The app's default release channel (`"stable"`). The manifest the
    /// running app checks is still `github`, `url`, or a named `channels`
    /// entry. This names which line the publisher is shipping.
    pub(crate) channel: Option<String>,
    /// The manifest URL. The same field as [`Self::url`] for a `flow.json`
    /// that spells it `endpoint`. When both are set they must be equal.
    pub(crate) endpoint: Option<String>,
    /// Tier 1: a signed package of JS, bytecode, and assets.
    #[serde(default)]
    pub(crate) tier1_ota: Option<Tier1Ota>,
    /// Tier 2: a native binary update per target.
    #[serde(default)]
    pub(crate) tier2_native: Option<Tier2Native>,
    /// Web: the service worker swaps caches and can fall back.
    #[serde(default)]
    pub(crate) web: Option<UpdaterWeb>,
}

/// `flow.json` `"updater.tier1Ota"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Tier1Ota {
    /// The app takes package updates.
    pub(crate) enabled: bool,
    /// `"desktop"`, `"ios"`, `"android"`.
    pub(crate) targets: Vec<String>,
    /// A store build refuses a package that is not JS, bytecode, and assets.
    pub(crate) store_policy_strict_js_assets_only: bool,
    /// How long a new package runs before it is kept. `0` is rejected.
    pub(crate) trial_seconds: Option<u32>,
    /// A failed trial deletes the new package.
    pub(crate) auto_rollback: bool,
}

/// `flow.json` `"updater.tier2Native"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Tier2Native {
    /// Windows binary delta.
    pub(crate) windows_delta: Option<NativeDelta>,
    /// macOS bundle delta.
    pub(crate) macos_delta: Option<MacosDelta>,
    /// Ubuntu `.deb` and AppImage.
    pub(crate) ubuntu: Option<UbuntuNative>,
    /// iOS when the native runtime itself changed.
    pub(crate) ios: Option<IosNative>,
    /// Android store and enterprise updates.
    pub(crate) android: Option<AndroidNative>,
    /// Terminal binary delta.
    pub(crate) tui_delta: Option<TuiDelta>,
}

/// A zstd binary delta with an atomic swap.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct NativeDelta {
    /// The publisher ships deltas.
    pub(crate) enabled: bool,
    /// `"zstd"`.
    pub(crate) compression: Option<String>,
    /// The new file is written beside the old one, then renamed.
    pub(crate) atomic_dual_slot: bool,
}

/// macOS: the new `.app` replaces the old one by rename.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MacosDelta {
    /// The publisher ships deltas.
    pub(crate) enabled: bool,
    /// `"zstd"`.
    pub(crate) compression: Option<String>,
    /// The new bundle is swapped into place by rename.
    pub(crate) atomic_bundle_swap: bool,
}

/// Ubuntu native updates.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct UbuntuNative {
    /// `"apt_upgrade"` for a `.deb` install.
    pub(crate) deb: Option<String>,
    /// AppImage binary delta.
    pub(crate) appimage_delta: Option<NativeDelta>,
}

/// iOS native updates leave the store.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct IosNative {
    /// `"store_redirect"` when the native ABI changed.
    pub(crate) on_abi_mismatch: Option<String>,
}

/// Android native updates.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AndroidNative {
    /// `"flexible"` or `"immediate"`.
    pub(crate) play_in_app_update: Option<String>,
    /// An enterprise build may start a package-installer session.
    pub(crate) enterprise_apk_package_installer: bool,
}

/// Terminal binary delta.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct TuiDelta {
    /// The publisher ships deltas.
    pub(crate) enabled: bool,
    /// `"zstd"`.
    pub(crate) compression: Option<String>,
    /// The previous binary stays as `*.prev` until the new one is healthy.
    pub(crate) keep_previous_binary: bool,
}

/// `flow.json` `"updater.web"`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct UpdaterWeb {
    /// The service worker swaps to the new cache in one step.
    pub(crate) service_worker_atomic_swap: bool,
    /// How long the page has to become ready before the previous cache returns.
    pub(crate) boot_guard_seconds: Option<u32>,
    /// A failed boot opens the previous cache generation.
    pub(crate) rollback_previous_cache: bool,
}

/// `flow.json`'s `"updater": { "packages": … }`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PackagesConfig {
    /// The roots (`flow keygen`'s `root.pub`, base64) whose certified
    /// release keys sign the app's packages.
    pub(crate) roots: Vec<String>,
}

/// Letters, digits, and `"-_."`, the same names `channels` uses.
fn channel_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn one_of(path: &str, value: &str, allowed: &[&str]) -> anyhow::Result<()> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        bail!("{path}: expected one of {allowed:?}, got {value:?}")
    }
}

fn compression(path: &str, value: &Option<String>) -> anyhow::Result<()> {
    if let Some(value) = value {
        one_of(path, value, &["zstd"])?;
    }
    Ok(())
}

impl UpdaterConfig {
    /// Checks the optional delivery fields. `github`, `url`, and `publicKey`
    /// keep the rules [`flow_updater::Config::validate`] already applies.
    /// `endpoint` is `url` under the other name. A `publicKey` may start
    /// with `ed25519:`.
    pub(crate) fn check_schema(&self) -> anyhow::Result<()> {
        if let Some(channel) = &self.channel
            && !channel_name(channel)
        {
            bail!(
                "updater.channel: {channel:?} is not a name (letters, digits, \"-\", \"_\", \".\")"
            );
        }
        if let (Some(url), Some(endpoint)) = (&self.url, &self.endpoint)
            && url != endpoint
        {
            bail!("updater.endpoint does not match updater.url");
        }
        if self.endpoint.is_some() && self.github.is_some() && self.url.is_none() {
            bail!(
                "updater.endpoint is the manifest URL, so it cannot be combined with updater.github"
            );
        }
        if let Some(endpoint) = &self.endpoint {
            check_https("updater.endpoint", endpoint)?;
        }
        if let Some(key) = &self.public_key {
            decode_public_key(key)?;
        }
        if let Some(tier) = &self.tier1_ota {
            for target in &tier.targets {
                one_of(
                    "updater.tier1Ota.targets",
                    target,
                    &["desktop", "ios", "android"],
                )?;
            }
            if tier.trial_seconds == Some(0) {
                bail!("updater.tier1Ota.trialSeconds: expected a number of seconds greater than 0");
            }
        }
        if let Some(tier) = &self.tier2_native {
            if let Some(delta) = &tier.windows_delta {
                compression(
                    "updater.tier2Native.windowsDelta.compression",
                    &delta.compression,
                )?;
            }
            if let Some(delta) = &tier.macos_delta {
                compression(
                    "updater.tier2Native.macosDelta.compression",
                    &delta.compression,
                )?;
            }
            if let Some(ubuntu) = &tier.ubuntu {
                if let Some(deb) = &ubuntu.deb {
                    one_of("updater.tier2Native.ubuntu.deb", deb, &["apt_upgrade"])?;
                }
                if let Some(delta) = &ubuntu.appimage_delta {
                    compression(
                        "updater.tier2Native.ubuntu.appimageDelta.compression",
                        &delta.compression,
                    )?;
                }
            }
            if let Some(ios) = &tier.ios
                && let Some(mode) = &ios.on_abi_mismatch
            {
                one_of(
                    "updater.tier2Native.ios.onAbiMismatch",
                    mode,
                    &["store_redirect"],
                )?;
            }
            if let Some(android) = &tier.android
                && let Some(mode) = &android.play_in_app_update
            {
                one_of(
                    "updater.tier2Native.android.playInAppUpdate",
                    mode,
                    &["flexible", "immediate"],
                )?;
            }
            if let Some(delta) = &tier.tui_delta {
                compression(
                    "updater.tier2Native.tuiDelta.compression",
                    &delta.compression,
                )?;
            }
        }
        if let Some(web) = &self.web
            && web.boot_guard_seconds == Some(0)
        {
            bail!("updater.web.bootGuardSeconds: expected a number of seconds greater than 0");
        }
        Ok(())
    }
}

/// `url` and the key the runtime checks. `endpoint` fills `url` when `url`
/// is absent. A leading `ed25519:` on `publicKey` is the key's label, not
/// part of the base64.
pub(crate) fn resolved_source(
    updater: &UpdaterConfig,
) -> anyhow::Result<(Option<String>, Option<String>)> {
    updater.check_schema()?;
    let url = updater.url.clone().or_else(|| updater.endpoint.clone());
    let public_key = updater.public_key.as_ref().map(|key| {
        key.trim()
            .strip_prefix("ed25519:")
            .unwrap_or(key.trim())
            .to_owned()
    });
    Ok((url, public_key))
}

fn check_https(path: &str, url: &str) -> anyhow::Result<()> {
    let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|prefix| {
            url.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
        });
    if url.starts_with("https://") || loopback {
        Ok(())
    } else {
        bail!("{path}: {url:?} is not an https:// URL")
    }
}

/// 32 bytes of base64, optionally prefixed with `ed25519:`.
fn decode_public_key(key: &str) -> anyhow::Result<()> {
    let text = key.trim().strip_prefix("ed25519:").unwrap_or(key.trim());
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, text)
        .map_err(|e| anyhow::anyhow!("updater.publicKey: expected 32 bytes of base64 ({e})"))?;
    if bytes.len() != 32 {
        bail!(
            "updater.publicKey: expected 32 bytes of base64, got {}",
            bytes.len()
        );
    }
    Ok(())
}

/// The app's version, as packages have it.
fn version(config: &AppConfig) -> &str {
    config.version.as_deref().unwrap_or("1.0.0")
}

/// The checked configuration of an app with `"updater"`.
fn runtime_config(config: &AppConfig, id: &str) -> anyhow::Result<Option<Config>> {
    let Some(updater) = &config.updater else {
        return Ok(None);
    };
    let mut runtime = Config::default();
    runtime.id = id.to_owned();
    runtime.version = version(config).to_owned();
    runtime.name = config.name.clone();
    let (url, public_key) = resolved_source(updater)?;
    runtime.github = updater.github.clone();
    runtime.url = url;
    runtime.channels = updater.channels.clone();
    runtime.public_key = public_key;
    runtime.build = Some(config.build.unwrap_or(1).into());
    runtime.packages = updater.packages.as_ref().map(|packages| {
        let mut runtime = Packages::default();
        runtime.roots = packages.roots.iter().map(|r| r.trim().to_owned()).collect();
        runtime
    });
    runtime.validate().context("flow.json")?;
    Ok(Some(runtime))
}

/// Adds the configuration to the package's assets, where `@intacht/flow/updater` reads
/// it on every platform.
pub(crate) fn add_config(
    config: &AppConfig,
    id: &str,
    out: &Path,
    built: &mut crate::build::Built,
) -> anyhow::Result<()> {
    let Some(runtime) = runtime_config(config, id)? else {
        return Ok(());
    };
    fs::create_dir_all(out)?;
    let source = out.join(format!(".{CONFIG_ASSET}"));
    fs::write(&source, serde_json::to_vec(&runtime)?)?;
    built.assets.push(crate::build::Asset {
        path: CONFIG_ASSET.to_owned(),
        source,
        targets: Vec::new(),
    });
    Ok(())
}

/// `<name>-<version>-<os>-<arch>.<extension>`: what a release publishes, one
/// per platform, for this machine's.
#[cfg(test)]
fn archive_name(name: &str, version: &str, extension: &str) -> String {
    platform_archive_name(name, version, &flow_updater::platform(), extension)
}

/// [`archive_name`] for `platform` (`macos-x86_64`): a macOS package built
/// for another processor (`flow package --arch`).
fn platform_archive_name(name: &str, version: &str, platform: &str, extension: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{name}-{version}-{platform}.{extension}")
}

/// Copies the package's archive under its release name for `platform` (the
/// updater's name of the platform it runs on, `windows-x86_64`), for an app
/// with `"updater"`.
pub(crate) fn copy_archive(
    config: &AppConfig,
    name: &str,
    platform: &str,
    archive: &Path,
    out: &Path,
) -> anyhow::Result<()> {
    if config.updater.is_none() {
        return Ok(());
    }
    let extension = match archive.extension().and_then(|e| e.to_str()) {
        Some("zip") => "zip",
        _ => "tar.gz",
    };
    let release = out.join(platform_archive_name(
        name,
        version(config),
        platform,
        extension,
    ));
    fs::copy(archive, &release).with_context(|| format!("copy {}", archive.display()))?;
    ui::done(format!("update archive {}", ui::path(&release)));
    Ok(())
}

/// Archives a macOS `.app` under its release name, for an app with
/// `"updater"`. `tar` keeps the bundle's links and modes, which its
/// signature covers; `COPYFILE_DISABLE` keeps out the AppleDouble files
/// (`._<name>`) it would add for extended attributes, which it does not.
/// `platforms` are the updater's names of the platforms the app runs on
/// (`macos-aarch64`), one archive each: a universal app is the update of
/// either.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn archive_macos_app(
    config: &AppConfig,
    name: &str,
    app: &Path,
    out: &Path,
    platforms: &[String],
) -> anyhow::Result<()> {
    if config.updater.is_none() {
        return Ok(());
    }
    let Some((first, others)) = platforms.split_first() else {
        return Ok(());
    };
    let release = out.join(platform_archive_name(
        name,
        version(config),
        first,
        "tar.gz",
    ));
    let output = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-czf")
        .arg(&release)
        .arg("-C")
        .arg(out)
        .arg(app.file_name().context("the app has no name")?)
        .output()
        .context("run tar")?;
    if !output.status.success() {
        bail!(
            "creating {} failed: {}",
            release.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    ui::done(format!("update archive {}", ui::path(&release)));
    for platform in others {
        let copy = out.join(platform_archive_name(
            name,
            version(config),
            platform,
            "tar.gz",
        ));
        fs::copy(&release, &copy).with_context(|| format!("copy {}", release.display()))?;
        ui::done(format!("update archive {}", ui::path(&copy)));
    }
    Ok(())
}

/// Options of `flow update-manifest`.
pub(crate) struct ManifestOptions<'a> {
    pub(crate) archives: &'a [PathBuf],
    pub(crate) package: Option<&'a Path>,
    pub(crate) entry: &'a Path,
    pub(crate) key: Option<&'a Path>,
    pub(crate) notes: &'a [String],
    pub(crate) links: &'a [String],
    pub(crate) previous: &'a [PathBuf],
    pub(crate) base_url: Option<&'a str>,
    pub(crate) out: &'a Path,
}

/// The platform in an archive's name, after its version.
fn archive_platform(file: &str, version: &str) -> Option<String> {
    let marker = format!("-{version}-");
    let start = file.rfind(&marker)? + marker.len();
    let rest = &file[start..];
    let platform = rest
        .strip_suffix(".tar.gz")
        .or_else(|| rest.strip_suffix(".zip"))?;
    (!platform.is_empty()).then(|| platform.to_owned())
}

/// The version of `previous`, an archive of `platform` named as `flow
/// package` names them; `None` for another platform's.
fn previous_version(previous: &Path, name: &str, platform: &str) -> Option<String> {
    let file = previous.file_name()?.to_str()?;
    let prefix = platform_archive_name(name, "", "", "");
    let prefix = prefix.strip_suffix("--.")?;
    let rest = file.strip_prefix(prefix)?.strip_prefix('-')?;
    let rest = rest
        .strip_suffix(".tar.gz")
        .or_else(|| rest.strip_suffix(".zip"))?;
    let version = rest.strip_suffix(platform)?.strip_suffix('-')?;
    (!version.is_empty()).then(|| version.to_owned())
}

/// Writes the patch from the app in `previous` (version `from`) to the app
/// in `archive` (`bytes`) beside the manifest, unless it saves little.
fn write_delta(
    previous: &Path,
    from: &str,
    archive: &Path,
    bytes: &[u8],
    options: &ManifestOptions<'_>,
) -> anyhow::Result<Option<flow_updater::Delta>> {
    let scratch = std::env::temp_dir().join(format!("flow-delta-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch)?;
    let made = (|| -> anyhow::Result<_> {
        let old = unpack(previous, &scratch.join("old"))?;
        let mut base = Vec::new();
        let base_sha = flow_updater::delta::base(&old, &mut base)?;
        let (result, result_sha) = if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut tar = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(bytes), &mut tar)?;
            let sha = flow_updater::sha256(&tar);
            (tar, sha)
        } else {
            let new = unpack(archive, &scratch.join("new"))?;
            let mut tar = Vec::new();
            let sha = flow_updater::delta::tree(&new, &mut tar)?;
            (tar, sha)
        };
        let mut patch = Vec::new();
        flow_updater::delta::make(&base, &result, &mut patch)?;
        Ok((base_sha, result_sha, patch))
    })();
    let _ = fs::remove_dir_all(&scratch);
    let (base, result, patch) =
        made.with_context(|| format!("a patch from {}", previous.display()))?;
    let file = archive
        .file_name()
        .and_then(|f| f.to_str())
        .context("the archive has no file name")?;
    if patch.len() as u64 * 10 > bytes.len() as u64 * 9 {
        ui::plain(format!(
            "no patch from {from} for {file}: {} bytes, the archive {}",
            patch.len(),
            bytes.len()
        ));
        return Ok(None);
    }
    let stem = file
        .strip_suffix(".tar.gz")
        .or_else(|| file.strip_suffix(".zip"))
        .unwrap_or(file);
    let name = format!("{stem}.from-{from}.patch");
    fs::create_dir_all(options.out)?;
    let path = options.out.join(&name);
    fs::write(&path, &patch)?;
    ui::done(format!(
        "wrote {} ({}% of the archive)",
        ui::path(&path),
        (patch.len() as u64 * 100).div_ceil(bytes.len().max(1) as u64)
    ));
    let mut delta = flow_updater::Delta::default();
    delta.from = from.to_owned();
    delta.base = base;
    delta.url = match options.base_url {
        Some(url) => format!("{}/{name}", url.trim_end_matches('/')),
        None => name,
    };
    delta.sha256 = flow_updater::sha256(&patch);
    delta.size = patch.len() as u64;
    delta.result = result;
    Ok(Some(delta))
}

/// Unpacks an archive `flow package` made into `into`; the app in it.
fn unpack(archive: &Path, into: &Path) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(into)?;
    let file = fs::File::open(archive).with_context(|| format!("open {}", archive.display()))?;
    if archive.extension().is_some_and(|e| e == "zip") {
        zip::ZipArchive::new(file)?.extract(into)?;
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(into)?;
    }
    let mut apps = fs::read_dir(into)?
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with("._"))
        .map(|e| e.path())
        .collect::<Vec<_>>();
    match (apps.pop(), apps.is_empty()) {
        (Some(app), true) if app.is_dir() => Ok(app),
        _ => bail!("{}: expected one directory, the app", archive.display()),
    }
}

/// `--notes`: the default notes' text and the other languages' files, by
/// tag. Tagged ones need the default, the text for every other language.
/// The default notes, and the tagged ones' bytes by tag.
type Notes = (Option<String>, Vec<(String, Vec<u8>)>);

fn notes(args: &[String]) -> anyhow::Result<Notes> {
    let tag_is_good = |tag: &str| {
        !tag.is_empty()
            && tag
                .split('-')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
    };
    let mut default = None;
    let mut tagged: Vec<(String, Vec<u8>)> = Vec::new();
    for arg in args {
        match arg.split_once('=') {
            Some((tag, file)) => {
                if !tag_is_good(tag) || file.is_empty() {
                    bail!(
                        "--notes {arg}: expected <file> or <tag>=<file>, such as zh-TW=CHANGES.zh-TW.md"
                    );
                }
                if tagged
                    .iter()
                    .any(|(have, _)| have.eq_ignore_ascii_case(tag))
                {
                    bail!("--notes: {tag} given twice");
                }
                let text = fs::read_to_string(file).with_context(|| format!("read {file}"))?;
                tagged.push((tag.to_owned(), text.into_bytes()));
            }
            None => {
                if default.is_some() {
                    bail!("--notes: more than one file without a tag");
                }
                default = Some(fs::read_to_string(arg).with_context(|| format!("read {arg}"))?);
            }
        }
    }
    if !tagged.is_empty() && default.is_none() {
        bail!("--notes <tag>=<file> needs --notes <file> too: the text every other language shows");
    }
    Ok((default, tagged))
}

/// `flow update-manifest`.
pub(crate) fn manifest(options: ManifestOptions<'_>) -> anyhow::Result<()> {
    let entry = crate::entry::resolve(&dunce::canonicalize(options.entry)?)?;
    let config = crate::package::read_config(&entry)?;
    let (name, id) = crate::package::release_name_and_id(&entry, &config)?;
    let Some(runtime) = runtime_config(&config, &id)? else {
        bail!("flow.json has no \"updater\"");
    };
    let version = version(&config);
    let mut platforms = std::collections::BTreeMap::new();
    for archive in options.archives {
        let file = archive
            .file_name()
            .and_then(|f| f.to_str())
            .with_context(|| format!("{} has no file name", archive.display()))?;
        let Some(platform) = archive_platform(file, version) else {
            bail!(
                "{file}: expected <name>-{version}-<os>-<arch>.tar.gz or .zip, as `flow package` names them"
            );
        };
        let bytes = fs::read(archive).with_context(|| format!("read {}", archive.display()))?;
        let url = match options.base_url {
            Some(base) => format!("{}/{file}", base.trim_end_matches('/')),
            None => file.to_owned(),
        };
        let mut asset = Asset::default();
        asset.url = url;
        asset.sha256 = Some(flow_updater::sha256(&bytes));
        asset.size = Some(bytes.len() as u64);
        for previous in options.previous {
            let Some(from) = previous_version(previous, &name, &platform) else {
                continue;
            };
            fs::create_dir_all(options.out)?;
            if let Some(delta) = write_delta(previous, &from, archive, &bytes, &options)? {
                asset.deltas.push(delta);
            }
        }
        platforms.insert(platform, asset);
    }
    for link in options.links {
        let Some((platform @ ("ios" | "android"), url)) = link.split_once('=') else {
            bail!("--link {link}: expected ios=<url> or android=<url>");
        };
        let mut asset = Asset::default();
        asset.url = url.to_owned();
        platforms.insert(platform.to_owned(), asset);
    }
    let package = options
        .package
        .map(|path| package_asset(path, &runtime, options.base_url))
        .transpose()?;
    if options.archives.is_empty() && package.is_none() && options.links.is_empty() {
        bail!("nothing to describe: pass archives, --package or --link");
    }
    let (notes, tagged) = notes(options.notes)?;
    let mut localized_notes = std::collections::BTreeMap::new();
    let mut notes_files = Vec::new();
    for (tag, bytes) in tagged {
        let file = format!("notes.{tag}.md");
        let mut entry = flow_updater::NotesFile::default();
        entry.url = match options.base_url {
            Some(base) => format!("{}/{file}", base.trim_end_matches('/')),
            None => file.clone(),
        };
        entry.sha256 = flow_updater::sha256(&bytes);
        localized_notes.insert(tag, entry);
        notes_files.push((file, bytes));
    }
    let mut manifest = Manifest::default();
    manifest.id = id;
    manifest.version = version.to_owned();
    manifest.notes = notes;
    manifest.localized_notes = localized_notes;
    manifest.platforms = platforms;
    manifest.package = package;
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    fs::create_dir_all(options.out)?;
    for (file, bytes) in &notes_files {
        let path = options.out.join(file);
        fs::write(&path, bytes)?;
        ui::done(format!("wrote {}", ui::path(&path)));
    }
    let path = options.out.join(MANIFEST);
    fs::write(&path, &bytes)?;
    ui::done(format!("wrote {}", ui::path(&path)));
    match (options.key, &runtime.public_key) {
        (Some(key), Some(public)) => {
            let secret =
                fs::read_to_string(key).with_context(|| format!("read {}", key.display()))?;
            let signature = flow_updater::sign(&secret, &bytes)?;
            // Signed with the wrong key, every app would refuse the release.
            flow_updater::verify(public, &bytes, signature.as_bytes())
                .context("--key is not the key of flow.json's updater.publicKey")?;
            let path = options.out.join(SIGNATURE);
            fs::write(&path, format!("{signature}\n"))?;
            ui::done(format!("wrote {}", ui::path(&path)));
        }
        (None, Some(_)) => {
            bail!("flow.json has updater.publicKey: pass --key, or apps refuse this manifest")
        }
        (Some(_), None) => {
            bail!("--key without updater.publicKey in flow.json: apps check nothing")
        }
        (None, None) => {}
    }
    Ok(())
}

/// The manifest's entry of the signed package at `path`: checked as the
/// app will (its roots in `flow.json`, its id), so a release cannot offer a
/// package every app refuses.
fn package_asset(
    path: &Path,
    runtime: &Config,
    base_url: Option<&str>,
) -> anyhow::Result<PackageAsset> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let file = path
        .file_name()
        .and_then(|f| f.to_str())
        .with_context(|| format!("{} has no file name", path.display()))?;
    let header = flow_package::verify_signature(&bytes)
        .with_context(|| format!("{file} is not a signed package"))?;
    let app = header.app();
    if app.id != runtime.id {
        bail!(
            "{file} is a package of {}, the app is {}",
            app.id,
            runtime.id
        );
    }
    let roots = runtime.package_roots();
    if roots.is_empty() {
        ui::warn(
            "flow.json has no updater.packages.roots: apps of this build run no packages, newer \
             ones will",
        );
    } else {
        let mut trust = flow_package::TrustStore::new();
        for root in roots {
            trust.add_root(flow_package::PublicKey::from_base64(root)?);
        }
        trust.verify(&bytes, "").with_context(|| {
            format!("{file}: the app's roots (updater.packages.roots) refuse it")
        })?;
    }
    let mut asset = PackageAsset::default();
    asset.version = app.version.clone();
    asset.build = app.build;
    asset.url = match base_url {
        Some(base) => format!("{}/{file}", base.trim_end_matches('/')),
        None => file.to_owned(),
    };
    asset.sha256 = flow_updater::sha256(&bytes);
    asset.size = Some(bytes.len() as u64);
    asset.min_runtime = header.min_runtime().to_owned();
    Ok(asset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_keeps_the_channels_flow_json_names() {
        let key = "iojj3XQJ8ZX9UtstPLpdcspnCb8dlBIb83SIAbQPb1w=";
        let config = |channels: &str| -> AppConfig {
            serde_json::from_str(&format!(
                r#"{{ "version": "1.2.0", "updater": {{ "url": "https://x.dev/latest.json",
                    "channels": {channels}, "publicKey": "{key}" }} }}"#
            ))
            .unwrap()
        };
        let runtime = runtime_config(
            &config(r#"{ "beta": "https://x.dev/beta/latest.json" }"#),
            "dev.app",
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            runtime.channel("beta").unwrap().manifest_url(),
            "https://x.dev/beta/latest.json"
        );
        // Checked as `url` is, when the app is packaged.
        assert!(
            runtime_config(
                &config(r#"{ "beta": "http://x.dev/beta/latest.json" }"#),
                "dev.app"
            )
            .is_err()
        );
    }

    #[test]
    fn archives_name_their_platform() {
        assert_eq!(
            archive_platform("My-App-1.2.0-linux-x86_64.tar.gz", "1.2.0").as_deref(),
            Some("linux-x86_64")
        );
        assert_eq!(
            archive_platform("App-1.2.0-windows-aarch64.zip", "1.2.0").as_deref(),
            Some("windows-aarch64")
        );
        assert_eq!(
            archive_platform("App-1.1.0-linux-x86_64.tar.gz", "1.2.0"),
            None
        );
        assert_eq!(archive_platform("App-1.2.0-linux.dmg", "1.2.0"), None);
    }

    /// A package of `id` signed by a release key `root` certifies, in `dir`.
    fn signed_package(dir: &Path, root: &flow_package::SecretKey, id: &str) -> PathBuf {
        let release = flow_package::SecretKey::generate().unwrap();
        let cert = flow_package::certify(root, &release.public(), &["*".into()], 0, u64::MAX);
        let contents = flow_package::Contents {
            app: flow_package::App {
                id: id.into(),
                name: "App".into(),
                version: "1.2.1".into(),
                build: 7,
            },
            capabilities: None,
            source: "1".into(),
            bytecode: None,
            source_map: None,
            assets: Vec::new(),
            min_runtime: Some("0.1.0".into()),
        };
        let bytes = flow_package::build(&contents, &release, &cert).unwrap();
        let path = dir.join(format!("{id}-7.fpkg"));
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn previous_archives_name_their_version() {
        let version = |file: &str| previous_version(Path::new(file), "My App", "linux-x86_64");
        assert_eq!(
            version("My-App-1.2.0-linux-x86_64.tar.gz").as_deref(),
            Some("1.2.0")
        );
        assert_eq!(
            version("My-App-1.2.0-beta.1-linux-x86_64.zip").as_deref(),
            Some("1.2.0-beta.1")
        );
        assert_eq!(version("My-App-1.2.0-windows-x86_64.zip"), None);
        assert_eq!(version("Other-1.2.0-linux-x86_64.tar.gz"), None);
    }

    #[test]
    fn a_patch_from_the_previous_archive_rebuilds_the_new_one() {
        let dir = std::env::temp_dir().join(format!("flow-updater-delta-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let big: Vec<u8> = (0..300_000u32)
            .flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect();
        let archive = |version: &str, main: &[u8]| {
            let app = dir.join(version).join("App");
            fs::create_dir_all(app.join("assets")).unwrap();
            fs::write(app.join("app"), main).unwrap();
            fs::write(app.join("assets/version.txt"), version).unwrap();
            let path = dir.join(format!("App-{version}-linux-x86_64.tar.gz"));
            let gz = flate2::write::GzEncoder::new(
                fs::File::create(&path).unwrap(),
                flate2::Compression::default(),
            );
            let mut tar = tar::Builder::new(gz);
            tar.append_dir_all("App", &app).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
            (app, path)
        };
        let (old_app, old) = archive("1.0.0", &big);
        let mut newer = big.clone();
        newer[5000..5004].copy_from_slice(b"NEW!");
        let (_, new) = archive("1.1.0", &newer);
        let bytes = fs::read(&new).unwrap();
        let out = dir.join("out");
        let options = ManifestOptions {
            archives: &[],
            package: None,
            entry: &dir,
            key: None,
            notes: &[],
            links: &[],
            previous: &[],
            base_url: Some("https://x.dev/r"),
            out: &out,
        };
        let delta = write_delta(&old, "1.0.0", &new, &bytes, &options)
            .unwrap()
            .expect("a patch");
        assert_eq!(delta.from, "1.0.0");
        assert_eq!(
            delta.url,
            "https://x.dev/r/App-1.1.0-linux-x86_64.from-1.0.0.patch"
        );
        let patch = fs::read(out.join("App-1.1.0-linux-x86_64.from-1.0.0.patch")).unwrap();
        assert_eq!(patch.len() as u64, delta.size);
        assert!(
            patch.len() * 10 < bytes.len(),
            "patch {} of {}",
            patch.len(),
            bytes.len()
        );

        // The installed old app is the reference; the result is the new
        // archive's tar.
        let mut base = Vec::new();
        assert_eq!(
            flow_updater::delta::base(&old_app, &mut base).unwrap(),
            delta.base
        );
        let mut result = Vec::new();
        flow_updater::delta::apply(&base, &patch[..], &mut result, &delta.result).unwrap();
        let mut tar = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut tar)
            .unwrap();
        assert_eq!(result, tar);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifests_offer_a_package_the_app_trusts() {
        let dir = std::env::temp_dir().join(format!("flow-updater-package-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let root = flow_package::SecretKey::generate().unwrap();
        let mut runtime = Config::default();
        runtime.id = "com.example.app".into();
        runtime.version = "1.2.0".into();
        runtime.github = Some("owner/repo".into());
        let mut packages = Packages::default();
        packages.roots = vec![root.public().to_base64()];
        runtime.packages = Some(packages);
        let path = signed_package(&dir, &root, "com.example.app");

        let asset = package_asset(&path, &runtime, None).unwrap();
        assert_eq!((asset.version.as_str(), asset.build), ("1.2.1", 7));
        assert_eq!(asset.url, "com.example.app-7.fpkg");
        assert_eq!(asset.min_runtime, "0.1.0");
        assert_eq!(
            asset.sha256,
            flow_updater::sha256(&fs::read(&path).unwrap())
        );
        assert_eq!(asset.size, Some(fs::metadata(&path).unwrap().len()));
        let hosted = package_asset(&path, &runtime, Some("https://x.dev/r/")).unwrap();
        assert_eq!(hosted.url, "https://x.dev/r/com.example.app-7.fpkg");
        let mut manifest = Manifest::default();
        manifest.package = Some(asset);
        let json = serde_json::to_value(&manifest).unwrap();
        assert_eq!(json["package"]["minRuntime"], "0.1.0");
        assert_eq!(json["platforms"], serde_json::json!({}));

        // Another app's, signed under another root, tampered with.
        let other = signed_package(&dir, &root, "com.example.other");
        assert!(package_asset(&other, &runtime, None).is_err());
        let stranger = flow_package::SecretKey::generate().unwrap();
        let untrusted = signed_package(&dir, &stranger, "com.example.app");
        assert!(package_asset(&untrusted, &runtime, None).is_err());
        let mut bytes = fs::read(&path).unwrap();
        let at = bytes.len() / 2;
        bytes[at] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(package_asset(&path, &runtime, None).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notes_take_a_default_and_tagged_files() {
        let dir = std::env::temp_dir().join(format!("flow-updater-notes-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("CHANGES.zh-TW.md");
        fs::write(&file, "修復").unwrap();
        let path = file.display().to_string();
        let arg = |tag: &str| format!("{tag}={path}");

        let (default, tagged) = notes(&[path.clone(), arg("zh-TW"), arg("en")]).unwrap();
        assert_eq!(default.as_deref(), Some("修復"));
        assert_eq!(tagged[0], ("zh-TW".to_owned(), "修復".as_bytes().to_vec()));
        assert_eq!(tagged.len(), 2);
        assert_eq!(notes(&[]).unwrap(), (None, vec![]));
        // Tagged without the default, a bad tag or file, a tag twice, two defaults.
        assert!(notes(&[arg("en")]).is_err());
        for bad in [arg("zh_TW"), arg("en-"), "en=".to_owned()] {
            assert!(notes(&[path.clone(), bad.clone()]).is_err(), "{bad}");
        }
        assert!(
            notes(&[
                path.clone(),
                format!("en={}", dir.join("missing").display())
            ])
            .is_err()
        );
        assert!(notes(&[path.clone(), arg("en"), arg("EN")]).is_err());
        assert!(notes(&[path.clone(), path.clone()]).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_names_are_safe_in_urls() {
        let name = archive_name("My App", "1.2.0", "zip");
        assert!(name.starts_with("My-App-1.2.0-"), "{name}");
        assert_eq!(
            archive_platform(&name, "1.2.0").as_deref(),
            Some(flow_updater::platform().as_str())
        );
    }

    /// `com.apple.provenance` is on all a Mac writes, so without this every
    /// archive has them, `tar -t` hiding them.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_archives_hold_no_apple_double_files() {
        let dir = std::env::temp_dir().join(format!("flow-updater-archive-{}", std::process::id()));
        let contents = dir.join("App.app/Contents");
        fs::create_dir_all(&contents).unwrap();
        let file = contents.join("Info.plist");
        fs::write(&file, "x").unwrap();
        let status = Command::new("/usr/bin/xattr")
            .args(["-w", "dev.flow.test", "1"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let config: AppConfig =
            serde_json::from_str(r#"{ "version": "1.2.0", "updater": {} }"#).unwrap();

        // A universal app: the archive of both processors.
        let platforms = ["macos-aarch64".to_owned(), "macos-x86_64".to_owned()];
        archive_macos_app(&config, "App", &dir.join("App.app"), &dir, &platforms).unwrap();

        let intel = dir.join("App-1.2.0-macos-x86_64.tar.gz");
        assert_eq!(
            archive_platform("App-1.2.0-macos-x86_64.tar.gz", "1.2.0").as_deref(),
            Some("macos-x86_64")
        );
        let archive = dir.join("App-1.2.0-macos-aarch64.tar.gz");
        assert_eq!(fs::read(&intel).unwrap(), fs::read(&archive).unwrap());
        let gz = flate2::read::GzDecoder::new(fs::File::open(archive).unwrap());
        let mut tar = tar::Archive::new(gz);
        let names: Vec<String> = tar
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        let _ = fs::remove_dir_all(&dir);
        assert!(names.iter().any(|n| n.ends_with("Info.plist")), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("._")), "{names:?}");
    }
}
