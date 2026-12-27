//! `flow screenshot`: a PNG of an app, headless, on a target host, or attached
//! to a running `flow run` / `flow dev` session.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, bail};
use base64::Engine as _;
use serde_json::json;

use crate::{
    run::Target,
    visual::{self, encode_png},
};

pub(crate) struct ScreenshotArgs<'a> {
    pub(crate) entry: Option<&'a Path>,
    pub(crate) target: Option<Target>,
    pub(crate) scheme: Option<&'a str>,
    pub(crate) viewport: Option<&'a str>,
    pub(crate) attach: Option<&'a str>,
    pub(crate) out: Option<&'a Path>,
    pub(crate) filmstrip: Option<u64>,
    pub(crate) step: Option<u64>,
}

pub(crate) fn screenshot(args: ScreenshotArgs<'_>) -> anyhow::Result<()> {
    let schemes = match args.scheme {
        Some(scheme) => visual::parse_schemes(scheme).map_err(|e| anyhow::anyhow!(e))?,
        None => vec!["light".to_owned()],
    };
    let viewport = args
        .viewport
        .map(visual::parse_viewport)
        .transpose()
        .map_err(|e| anyhow::anyhow!(e))?;
    if let Some(spec) = args.attach {
        return screenshot_attach(
            spec,
            args.entry,
            &schemes,
            viewport,
            args.out,
            args.filmstrip,
            args.step,
        );
    }
    let entry = args
        .entry
        .context("screenshot needs an entry, or --attach")?;
    if let Some(target) = args.target {
        return screenshot_target(
            entry,
            target,
            &schemes,
            viewport,
            args.out,
            args.filmstrip,
            args.step,
        );
    }
    screenshot_headless(
        entry,
        &schemes,
        viewport,
        args.out,
        args.filmstrip,
        args.step,
    )
}

fn screenshot_headless(
    entry: &Path,
    schemes: &[String],
    viewport: Option<(u32, u32)>,
    out: Option<&Path>,
    filmstrip: Option<u64>,
    step: Option<u64>,
) -> anyhow::Result<()> {
    let mut session = visual::open_headless(entry)?;
    crate::ui::note(
        "a sketch of the layout, in made-up colors and without text: `--target` or `--attach` for the real look",
    );
    if let Some((width, height)) = viewport {
        session
            .prefer(None, Some((width, height)), None)
            .map_err(|e| anyhow::anyhow!(e))?;
    }
    if schemes.len() > 1 && filmstrip.is_some() {
        bail!("--filmstrip takes one scheme; run it per scheme");
    }
    if let Some(duration) = filmstrip {
        let scheme = schemes.first().map(String::as_str).unwrap_or("light");
        session
            .prefer(Some(scheme), None, None)
            .map_err(|e| anyhow::anyhow!(e))?;
        let frames = session
            .filmstrip(duration, step.unwrap_or(100))
            .map_err(|e| anyhow::anyhow!(e))?;
        let png = visual::contact_sheet(&frames)?;
        let path = filmstrip_path(out);
        visual::write_png(&path, &png)?;
        println!("{}", path.display());
        return Ok(());
    }
    for scheme in schemes {
        session
            .prefer(Some(scheme), None, None)
            .map_err(|e| anyhow::anyhow!(e))?;
        let png = encode_png(&session.frame())?;
        let path = scheme_path(out, scheme, schemes.len() > 1);
        visual::write_png(&path, &png)?;
        println!("{}", path.display());
    }
    Ok(())
}

fn screenshot_target(
    entry: &Path,
    target: Target,
    schemes: &[String],
    viewport: Option<(u32, u32)>,
    out: Option<&Path>,
    filmstrip: Option<u64>,
    step: Option<u64>,
) -> anyhow::Result<()> {
    let host = visual::open_target(entry, target, viewport, filmstrip.is_some())?;
    // The host draws its first frame before a picture is taken.
    let _ = host.step(
        flow_dev::protocol::TestStep::Ready { timeout_ms: 10_000 },
        Duration::from_secs(30),
    );
    if let Some(duration) = filmstrip {
        let value = visual::dispatch_host(
            host.as_ref(),
            "filmstrip",
            &json!({ "durationMs": duration, "stepMs": step.unwrap_or(100) }),
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        let png = decode_png(&value)?;
        let path = filmstrip_path(out);
        visual::write_png(&path, &png)?;
        println!("{}", path.display());
        return Ok(());
    }
    for scheme in schemes {
        visual::dispatch_host(host.as_ref(), "prefer", &json!({ "scheme": scheme }))
            .map_err(|e| anyhow::anyhow!(e))?;
        let value = visual::dispatch_host(host.as_ref(), "screenshot", &json!({}))
            .map_err(|e| anyhow::anyhow!(e))?;
        let png = decode_png(&value)?;
        let path = scheme_path(out, scheme, schemes.len() > 1);
        visual::write_png(&path, &png)?;
        println!("{}", path.display());
    }
    Ok(())
}

fn screenshot_attach(
    spec: &str,
    entry: Option<&Path>,
    schemes: &[String],
    viewport: Option<(u32, u32)>,
    out: Option<&Path>,
    filmstrip: Option<u64>,
    step: Option<u64>,
) -> anyhow::Result<()> {
    let addr = visual::resolve_attach(spec, entry)?;
    if let Some((width, height)) = viewport {
        flow_dev::call(
            addr,
            "prefer",
            json!({ "viewport": format!("{width}x{height}") }),
        )
        .map_err(|e| anyhow::anyhow!(e))?;
    }
    if let Some(duration) = filmstrip {
        let value = flow_dev::call(
            addr,
            "filmstrip",
            json!({ "durationMs": duration, "stepMs": step.unwrap_or(100) }),
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        let png = decode_png(&value)?;
        let path = filmstrip_path(out);
        visual::write_png(&path, &png)?;
        println!("{}", path.display());
        return Ok(());
    }
    for scheme in schemes {
        flow_dev::call(addr, "prefer", json!({ "scheme": scheme }))
            .map_err(|e| anyhow::anyhow!(e))?;
        let value =
            flow_dev::call(addr, "screenshot", json!({})).map_err(|e| anyhow::anyhow!(e))?;
        let png = decode_png(&value)?;
        let path = scheme_path(out, scheme, schemes.len() > 1);
        visual::write_png(&path, &png)?;
        println!("{}", path.display());
    }
    Ok(())
}

fn decode_png(value: &serde_json::Value) -> anyhow::Result<Vec<u8>> {
    let text = value
        .get("base64")
        .and_then(|v| v.as_str())
        .context("attach screenshot has no png")?;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .context("attach screenshot is not base64")
}

fn scheme_path(out: Option<&Path>, scheme: &str, both: bool) -> PathBuf {
    match out {
        Some(path) if both => {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("screenshot");
            let name = format!("{stem}-{scheme}.png");
            path.with_file_name(name)
        }
        Some(path) => path.to_path_buf(),
        None if both => PathBuf::from(format!("screenshot-{scheme}.png")),
        None => PathBuf::from("screenshot.png"),
    }
}

fn filmstrip_path(out: Option<&Path>) -> PathBuf {
    out.map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("screenshot-filmstrip.png"))
}
