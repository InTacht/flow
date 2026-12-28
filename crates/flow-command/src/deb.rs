//! Ubuntu `.deb` packages (`flow package --target linux --format deb`).
//!
//! The archive is `ar` members `debian-binary`, `control.tar.gz`, and
//! `data.tar.gz`, written in Rust. `control.tar.gz` holds `DEBIAN/control`.
//! `data.tar.gz` holds `/usr/bin/<cli>`, the desktop entry, and a hicolor
//! icon when one was given. An apt `Packages` record is optional.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, bail};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest as _, Sha256};

/// One `.deb` to write.
#[derive(Debug, Clone)]
pub(crate) struct DebSpec {
    /// Debian package name (lowercase).
    pub(crate) package: String,
    /// Debian version.
    pub(crate) version: String,
    /// `amd64`, `arm64`, or `armhf`.
    pub(crate) architecture: String,
    /// `Name <mail>`.
    pub(crate) maintainer: String,
    /// One-line description.
    pub(crate) description: String,
    /// Command installed at `/usr/bin/<cli>`.
    pub(crate) cli: String,
    /// The program's bytes.
    pub(crate) cli_bytes: Vec<u8>,
    /// `com.example.app.desktop`.
    pub(crate) desktop_id: String,
    /// Desktop entry text.
    pub(crate) desktop_entry: String,
    /// Icon file name under hicolor, and its PNG bytes.
    pub(crate) icon: Option<(String, Vec<u8>)>,
    /// Also return an apt `Packages` record.
    pub(crate) apt_packages: bool,
}

/// A `.deb` and, when requested, the apt `Packages` stanza.
pub(crate) struct DebOutput {
    pub(crate) deb: Vec<u8>,
    pub(crate) packages: Option<String>,
    pub(crate) file_name: String,
}

pub(crate) fn build(spec: &DebSpec) -> anyhow::Result<DebOutput> {
    let file_name = format!(
        "{}_{}_{}.deb",
        spec.package, spec.version, spec.architecture
    );
    let control = control_text(spec);
    let control_tar = tar_files(&[("DEBIAN/control", control.as_bytes(), 0o644)])?;
    let mut data_files = vec![
        (
            format!("usr/bin/{}", spec.cli),
            spec.cli_bytes.clone(),
            0o755,
        ),
        (
            format!("usr/share/applications/{}", spec.desktop_id),
            spec.desktop_entry.as_bytes().to_vec(),
            0o644,
        ),
    ];
    if let Some((name, bytes)) = &spec.icon {
        data_files.push((
            format!("usr/share/icons/hicolor/256x256/apps/{name}"),
            bytes.clone(),
            0o644,
        ));
    }
    let data_owned: Vec<(&str, Vec<u8>, u32)> = data_files
        .iter()
        .map(|(path, bytes, mode)| (path.as_str(), bytes.clone(), *mode))
        .collect();
    let data_refs: Vec<(&str, &[u8], u32)> = data_owned
        .iter()
        .map(|(path, bytes, mode)| (*path, bytes.as_slice(), *mode))
        .collect();
    let data_tar = tar_files(&data_refs)?;
    let deb = ar_archive(&[
        ("debian-binary", b"2.0\n"),
        ("control.tar.gz", &gzip(&control_tar)?),
        ("data.tar.gz", &gzip(&data_tar)?),
    ])?;
    let packages = spec
        .apt_packages
        .then(|| packages_text(spec, &file_name, &deb));
    Ok(DebOutput {
        deb,
        packages,
        file_name,
    })
}

/// Writes `spec` next to the other Linux artifacts.
#[cfg(test)]
pub(crate) fn write(out: &Path, spec: &DebSpec) -> anyhow::Result<PathBuf> {
    let built = build(spec)?;
    let path = out.join(&built.file_name);
    fs::write(&path, &built.deb).with_context(|| format!("write {}", path.display()))?;
    if let Some(packages) = &built.packages {
        let record = out.join("Packages");
        fs::write(&record, packages).with_context(|| format!("write {}", record.display()))?;
    }
    Ok(path)
}

/// Writes `spec` next to the other Linux artifacts using `file_name`.
pub(crate) fn write_named(out: &Path, spec: &DebSpec, file_name: &str) -> anyhow::Result<PathBuf> {
    let built = build(spec)?;
    let path = out.join(file_name);
    fs::write(&path, &built.deb).with_context(|| format!("write {}", path.display()))?;
    if let Some(packages) = &built.packages {
        let record = out.join("Packages");
        let rewritten = packages.replace(
            &format!("Filename: {}", built.file_name),
            &format!("Filename: {file_name}"),
        );
        fs::write(&record, rewritten).with_context(|| format!("write {}", record.display()))?;
    }
    Ok(path)
}

#[cfg(test)]
use std::io::Read;

#[cfg(test)]
use flate2::read::GzDecoder;

/// Members of an `ar` archive: `(name, bytes)`.
#[cfg(test)]
pub(crate) fn ar_members(archive: &[u8]) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let magic = b"!<arch>\n";
    if !archive.starts_with(magic) {
        bail!("deb: not an ar archive");
    }
    let mut cursor = magic.len();
    let mut members = Vec::new();
    while cursor + 60 <= archive.len() {
        let header = &archive[cursor..cursor + 60];
        cursor += 60;
        if &header[58..60] != b"`\n" {
            bail!("deb: ar member header is truncated");
        }
        let name = std::str::from_utf8(&header[..16])
            .context("deb: ar member name")?
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let size: usize = std::str::from_utf8(&header[48..58])
            .context("deb: ar member size")?
            .trim()
            .parse()
            .context("deb: ar member size")?;
        if cursor + size > archive.len() {
            bail!("deb: ar member {name} is short");
        }
        members.push((name, archive[cursor..cursor + size].to_vec()));
        cursor += size;
        if cursor % 2 == 1 {
            cursor += 1;
        }
    }
    Ok(members)
}

/// Files in a gzip-compressed tar: `(path, bytes)`.
#[cfg(test)]
pub(crate) fn tar_gz_files(bytes: &[u8]) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let mut decoder = GzDecoder::new(bytes);
    let mut tar_bytes = Vec::new();
    decoder.read_to_end(&mut tar_bytes).context("deb: gunzip")?;
    let mut archive = tar::Archive::new(tar_bytes.as_slice());
    let mut files = Vec::new();
    for entry in archive.entries().context("deb: tar")? {
        let mut entry = entry.context("deb: tar entry")?;
        let path = entry
            .path()
            .context("deb: tar path")?
            .to_string_lossy()
            .into_owned();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).context("deb: tar file")?;
        files.push((path, body));
    }
    Ok(files)
}

fn control_text(spec: &DebSpec) -> String {
    format!(
        "Package: {}\nVersion: {}\nArchitecture: {}\nMaintainer: {}\nDescription: {}\nSection: utils\nPriority: optional\n",
        spec.package, spec.version, spec.architecture, spec.maintainer, spec.description
    )
}

fn packages_text(spec: &DebSpec, file_name: &str, deb: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(deb);
    let sha = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!(
        "Package: {}\nVersion: {}\nArchitecture: {}\nMaintainer: {}\nFilename: {file_name}\nSize: {}\nSHA256: {sha}\nDescription: {}\n",
        spec.package,
        spec.version,
        spec.architecture,
        spec.maintainer,
        deb.len(),
        spec.description
    )
}

fn gzip(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?)
}

fn tar_files(files: &[(&str, &[u8], u32)]) -> anyhow::Result<Vec<u8>> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, bytes, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(*mode);
        header.set_size(bytes.len() as u64);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();
        builder
            .append_data(&mut header, path, *bytes)
            .with_context(|| format!("tar {path}"))?;
    }
    builder.finish()?;
    Ok(builder.into_inner()?)
}

fn ar_archive(members: &[(&str, &[u8])]) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(b"!<arch>\n");
    for (name, bytes) in members {
        if name.len() > 16 {
            bail!("deb: ar member name {name} is longer than 16 bytes");
        }
        let mut header = [b' '; 60];
        header[..name.len()].copy_from_slice(name.as_bytes());
        write_field(&mut header[16..28], "0");
        write_field(&mut header[28..34], "0");
        write_field(&mut header[34..40], "0");
        write_field(&mut header[40..48], "100644");
        write_field(&mut header[48..58], &bytes.len().to_string());
        header[58] = b'`';
        header[59] = b'\n';
        out.extend_from_slice(&header);
        out.extend_from_slice(bytes);
        if bytes.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    Ok(out)
}

fn write_field(slot: &mut [u8], value: &str) {
    let bytes = value.as_bytes();
    let n = bytes.len().min(slot.len());
    slot[..n].copy_from_slice(&bytes[..n]);
}

/// Debian architecture name for this host.
pub(crate) fn host_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "armhf",
        other => other,
    }
}

pub(crate) fn package_name(id: &str) -> String {
    let mut name = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "+.-".contains(c) {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();
    if name.is_empty()
        || !name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        name.insert(0, 'a');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DebSpec {
        DebSpec {
            package: "com.example.pal".into(),
            version: "1.2.0".into(),
            architecture: "amd64".into(),
            maintainer: "Pal <pal@example.com>".into(),
            description: "Pal".into(),
            cli: "pal".into(),
            cli_bytes: b"#!/bin/sh\necho pal\n".to_vec(),
            desktop_id: "com.example.pal.desktop".into(),
            desktop_entry: "[Desktop Entry]\nType=Application\nName=Pal\nExec=/usr/bin/pal\n"
                .into(),
            icon: Some(("com.example.pal.png".into(), b"\x89PNG".to_vec())),
            apt_packages: true,
        }
    }

    #[test]
    fn a_deb_round_trips_control_data_and_apt_metadata() {
        let built = build(&sample()).unwrap();
        assert_eq!(built.file_name, "com.example.pal_1.2.0_amd64.deb");
        let members = ar_members(&built.deb).unwrap();
        let names: Vec<_> = members.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["debian-binary", "control.tar.gz", "data.tar.gz"]);
        assert_eq!(members[0].1, b"2.0\n");
        let control = tar_gz_files(&members[1].1).unwrap();
        let control_text = String::from_utf8(control[0].1.clone()).unwrap();
        assert_eq!(control[0].0, "DEBIAN/control");
        assert!(
            control_text.contains("Package: com.example.pal\n"),
            "{control_text}"
        );
        assert!(control_text.contains("Version: 1.2.0\n"), "{control_text}");
        assert!(
            control_text.contains("Architecture: amd64\n"),
            "{control_text}"
        );
        let data = tar_gz_files(&members[2].1).unwrap();
        let paths: Vec<_> = data.iter().map(|(path, _)| path.as_str()).collect();
        assert!(paths.contains(&"usr/bin/pal"), "{paths:?}");
        assert!(
            paths.contains(&"usr/share/applications/com.example.pal.desktop"),
            "{paths:?}"
        );
        assert!(
            paths.contains(&"usr/share/icons/hicolor/256x256/apps/com.example.pal.png"),
            "{paths:?}"
        );
        let cli = data.iter().find(|(path, _)| path == "usr/bin/pal").unwrap();
        assert_eq!(cli.1, b"#!/bin/sh\necho pal\n");
        let packages = built.packages.unwrap();
        assert!(
            packages.contains("Filename: com.example.pal_1.2.0_amd64.deb\n"),
            "{packages}"
        );
        assert!(
            packages.contains(&format!("Size: {}\n", built.deb.len())),
            "{packages}"
        );
        assert!(packages.contains("SHA256: "), "{packages}");
    }

    #[test]
    fn the_second_build_parses_the_same_members() {
        let once = build(&sample()).unwrap();
        let twice = build(&sample()).unwrap();
        let left = ar_members(&once.deb).unwrap();
        let right = ar_members(&twice.deb).unwrap();
        assert_eq!(
            left.iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>(),
            right
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(left[0].1, right[0].1);
        let dir = std::env::temp_dir().join(format!("flow-deb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = write(&dir, &sample()).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(ar_members(&bytes).is_ok());
        assert!(dir.join("Packages").is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
