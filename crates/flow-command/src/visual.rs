//! Shared inspect, screenshot and attach helpers.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, bail};
use base64::Engine as _;
use flow_dev::{
    AttachReply, AttachRequest, AttachServer, Discovery, StepPort, parse_addr,
    protocol::{ClockChange, TestStep},
};
use flow_kernel::{Size, geometry::px};
use flow_testing::{
    Host, TreeNode,
    inspect::{
        Frame, InspectSession, LayoutReport, PerfReport, STALL_MS, Stall, StateReport, open_tsx,
    },
};
use serde_json::{Value, json};

use crate::run::Target;

/// One log line kept for a live session.
#[derive(Debug, Clone)]
pub(crate) struct JournalLine {
    pub(crate) level: String,
    pub(crate) target: String,
    pub(crate) message: String,
}

/// The loopback attach listener `flow run` / `flow dev` keeps up.
pub(crate) struct LiveAttach {
    server: AttachServer,
    record_path: PathBuf,
}

impl LiveAttach {
    /// The bound `127.0.0.1` address.
    pub(crate) fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
}

impl Drop for LiveAttach {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.record_path);
    }
}

/// Starts the loopback attach server and writes its discovery record.
pub(crate) fn start_live(
    entry: &Path,
    port: StepPort,
    journal: Arc<Mutex<Vec<JournalLine>>>,
) -> anyhow::Result<LiveAttach> {
    let server = AttachServer::bind(move |request| reply_live(&port, &journal, request))
        .context("bind the loopback inspect session")?;
    let addr = server.addr();
    let record = Discovery {
        addr: addr.to_string(),
        entry: entry.display().to_string(),
        pid: std::process::id(),
    };
    let path = discovery_dir()?.join(format!("attach-{}.json", addr.port()));
    flow_dev::write_discovery(&path, &record).context("write the inspect session record")?;
    Ok(LiveAttach {
        server,
        record_path: path,
    })
}

fn reply_live(
    port: &StepPort,
    journal: &Mutex<Vec<JournalLine>>,
    request: AttachRequest,
) -> AttachReply {
    match dispatch_live(port, journal, &request.op, &request.args) {
        Ok(value) => AttachReply {
            id: request.id,
            ok: true,
            value: Some(value),
            error: None,
        },
        Err(error) => AttachReply {
            id: request.id,
            ok: false,
            value: None,
            error: Some(error),
        },
    }
}

pub(crate) fn discovery_dir() -> anyhow::Result<PathBuf> {
    Ok(crate::check::cache()?.join("dev-sessions"))
}

/// `--attach` with an address, or the single live session on this machine.
pub(crate) fn resolve_attach(spec: &str, entry: Option<&Path>) -> anyhow::Result<SocketAddr> {
    if !spec.is_empty() {
        return parse_addr(spec).map_err(|e| anyhow::anyhow!(e));
    }
    let dir = discovery_dir()?;
    let mut found = Vec::new();
    if let Ok(read) = std::fs::read_dir(&dir) {
        for item in read.flatten() {
            let name = item.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with("attach-") && name.ends_with(".json")) {
                continue;
            }
            let Ok(record) = flow_dev::read_discovery(&item.path()) else {
                continue;
            };
            if let Some(entry) = entry {
                let want = entry.display().to_string();
                if !record.entry.ends_with(want.as_str()) && record.entry != want {
                    continue;
                }
            }
            let Ok(addr) = parse_addr(&record.addr) else {
                continue;
            };
            if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
                found.push(addr);
            }
        }
    }
    match found.as_slice() {
        [addr] => Ok(*addr),
        [] => bail!(
            "no loopback inspect session is running; start the app with `flow run` or pass --attach host:port"
        ),
        many => bail!(
            "{} inspect sessions are running ({}); pass --attach host:port",
            many.len(),
            many.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub(crate) fn open_headless(entry: &Path) -> anyhow::Result<InspectSession> {
    let entry = prepare_entry(entry)?;
    let sets = crate::own_sets().to_vec();
    open_tsx(&entry, sets).map_err(|e| anyhow::anyhow!(e))
}

fn prepare_entry(entry: &Path) -> anyhow::Result<PathBuf> {
    let entry = crate::entry::resolve(entry)?;
    crate::package::check_flow_version(&entry)?;
    crate::init::write_types_for(&entry);
    Ok(entry)
}

pub(crate) fn open_target(
    entry: &Path,
    target: Target,
    viewport: Option<(u32, u32)>,
    manual_clock: bool,
) -> anyhow::Result<Box<dyn Host>> {
    let entry = prepare_entry(entry)?;
    let work = entry
        .parent()
        .context("entry has no directory")?
        .join(".flow");
    let start = crate::test_host::starter(target, None, &work, false, None, None, false, false)?;
    let mut environment = flow_dev::protocol::TestEnvironment::default();
    environment.live_network = Some(true);
    if manual_clock {
        environment.clock = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs_f64() * 1000.0);
    }
    let size = viewport.map(|(w, h)| Size::new(px(w as f32), px(h as f32)));
    let mut options = flow_testing::HostOptions::default();
    options.size = size;
    options.environment = environment;
    start(&entry, &options).map_err(|e| anyhow::anyhow!(e))
}

const STEP: Duration = Duration::from_secs(30);

pub(crate) fn dispatch_live(
    port: &StepPort,
    journal: &Mutex<Vec<JournalLine>>,
    op: &str,
    args: &Value,
) -> Result<Value, String> {
    let lines = journal.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if op == "logs" || op == "perf" {
        return Ok(journal_json(&lines));
    }
    if !port.has_tester() {
        return Err("no host that takes test steps is connected".into());
    }
    dispatch_steps(|step| port.step(step, STEP), &lines, op, args)
}

pub(crate) fn dispatch_host(host: &dyn Host, op: &str, args: &Value) -> Result<Value, String> {
    let journal = Vec::new();
    dispatch_steps(|step| host.step(step, STEP), &journal, op, args)
}

fn dispatch_steps(
    mut step: impl FnMut(TestStep) -> Result<Value, String>,
    journal: &[JournalLine],
    op: &str,
    args: &Value,
) -> Result<Value, String> {
    match op {
        "tree" => {
            let selector = arg_str(args, "selector");
            step(TestStep::Accessibility { selector })
        }
        "layout" => {
            let selector =
                arg_str(args, "selector").ok_or("layout on a live host needs --selector")?;
            step(TestStep::Layout { selector })
        }
        "state" => {
            let texts = step(TestStep::Texts)?;
            let window = step(TestStep::WindowState { id: "main".into() })?;
            Ok(json!({ "texts": texts, "window": window }))
        }
        "press" => {
            let selector = required(args, "selector")?;
            step(TestStep::Press { selector })
        }
        "type" => {
            let selector = required(args, "selector")?;
            let text = required(args, "text")?;
            step(TestStep::Type { selector, text })
        }
        "scroll" => {
            let selector = required(args, "selector")?;
            let distance = args
                .get("distance")
                .and_then(Value::as_f64)
                .ok_or("scroll needs --distance")? as f32;
            step(TestStep::Scroll { selector, distance })
        }
        "hover" => {
            let selector = required(args, "selector")?;
            step(TestStep::Hover { selector })
        }
        "clock" => {
            let action = required(args, "action")?;
            let ms = args.get("ms").and_then(Value::as_u64).unwrap_or(0);
            match action.as_str() {
                "pause" | "resume" | "settle" => Ok(json!({ "action": action, "ms": ms })),
                "advance" => step(TestStep::Clock {
                    change: ClockChange::RunFor { ms },
                }),
                other => Err(format!(
                    "clock action `{other}` is not pause, advance, settle or resume"
                )),
            }
        }
        "prefer" => {
            if let Some(scheme) = arg_str(args, "scheme") {
                let dark = match scheme.as_str() {
                    "dark" => true,
                    "light" => false,
                    other => return Err(format!("color scheme `{other}` is not light or dark")),
                };
                step(TestStep::SetColorScheme { dark })?;
            }
            if let Some(viewport) = arg_str(args, "viewport") {
                let (width, height) = parse_viewport(&viewport)?;
                step(TestStep::SetViewport {
                    width: width as f32,
                    height: height as f32,
                })?;
            }
            Ok(json!({ "ok": true }))
        }
        "perf" => Ok(journal_json(journal)),
        "screenshot" => {
            let png = png_of(step(TestStep::Screenshot)?)?;
            Ok(png_json(&png))
        }
        "filmstrip" => {
            let duration = args.get("durationMs").and_then(Value::as_u64).unwrap_or(0);
            let step_ms = args
                .get("stepMs")
                .and_then(Value::as_u64)
                .unwrap_or(100)
                .max(1);
            let count = if duration == 0 {
                1
            } else {
                (duration / step_ms).max(1)
            };
            let mut frames = Vec::new();
            for index in 0..count {
                if index > 0 {
                    step(TestStep::Clock {
                        change: ClockChange::RunFor { ms: step_ms },
                    })?;
                }
                frames.push(frame_of(png_of(step(TestStep::Screenshot)?)?)?);
            }
            let sheet = contact_sheet(&frames).map_err(|e| e.to_string())?;
            Ok(png_json(&sheet))
        }
        "logs" => Ok(journal_json(journal)),
        "color" => {
            let (x, y) = parse_point(args)?;
            let frame = frame_of(png_of(step(TestStep::Screenshot)?)?)?;
            pick_color_json(&frame, x, y)
        }
        other => Err(format!("unknown inspect op `{other}`")),
    }
}

/// What picking a color without a window answers.
pub(crate) const NO_HEADLESS_COLOR: &str = "an app without a window has no real colors: start it with `flow run`, then pick the color with `--attach` (`attach` in `flow mcp`)";

pub(crate) fn headless_value(
    session: &mut InspectSession,
    op: &str,
    args: &Value,
) -> Result<Value, String> {
    match op {
        "tree" => Ok(tree_json(&session.tree())),
        "layout" => Ok(layout_json(
            &session.layout(arg_str(args, "selector").as_deref())?,
        )),
        "state" => Ok(state_json(&session.state())),
        "press" => {
            session.press(&required(args, "selector")?)?;
            Ok(Value::Null)
        }
        "type" => {
            session.type_text(&required(args, "selector")?, &required(args, "text")?)?;
            Ok(Value::Null)
        }
        "scroll" => {
            let distance = args
                .get("distance")
                .and_then(Value::as_f64)
                .ok_or("scroll needs --distance")? as f32;
            session.scroll(&required(args, "selector")?, distance)?;
            Ok(Value::Null)
        }
        "hover" => {
            session.hover(&required(args, "selector")?)?;
            Ok(Value::Null)
        }
        "clock" => {
            let action = required(args, "action")?;
            let ms = args.get("ms").and_then(Value::as_u64);
            session.clock(&action, ms)?;
            Ok(state_json(&session.state()))
        }
        "prefer" => {
            let scheme = arg_str(args, "scheme");
            let viewport = arg_str(args, "viewport")
                .map(|v| parse_viewport(&v))
                .transpose()?;
            let reduced = args.get("reducedMotion").and_then(Value::as_bool);
            session.prefer(scheme.as_deref(), viewport, reduced)?;
            Ok(state_json(&session.state()))
        }
        "logs" => Ok(logs_json(session)),
        "perf" => Ok(perf_json(&session.perf())),
        "color" => {
            // `InspectSession::frame` sketches the layout in made-up colors.
            Err(NO_HEADLESS_COLOR.to_owned())
        }
        other => Err(format!("unknown inspect op `{other}`")),
    }
}

pub(crate) fn pick_color_json(frame: &Frame, x: u32, y: u32) -> Result<Value, String> {
    if x >= frame.width || y >= frame.height {
        return Err(format!(
            "point ({x}, {y}) is outside {}x{}",
            frame.width, frame.height
        ));
    }
    let offset = ((y as usize) * (frame.width as usize) + (x as usize)) * 4;
    if offset + 4 > frame.rgba.len() {
        return Err(format!(
            "point ({x}, {y}) is outside frame buffer ({} bytes)",
            frame.rgba.len()
        ));
    }
    let r = frame.rgba[offset];
    let g = frame.rgba[offset + 1];
    let b = frame.rgba[offset + 2];
    let a = frame.rgba[offset + 3];
    Ok(json!({
        "x": x,
        "y": y,
        "width": frame.width,
        "height": frame.height,
        "r": r,
        "g": g,
        "b": b,
        "a": a,
        "hex": format!("#{r:02x}{g:02x}{b:02x}"),
        "hexa": format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        "rgba": format!("rgba({r}, {g}, {b}, {:.3})", f32::from(a) / 255.0),
    }))
}

fn parse_point(args: &Value) -> Result<(u32, u32), String> {
    let x = args
        .get("x")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    let y = args
        .get("y")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    match (x, y) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err("color needs --x and --y".into()),
    }
}

pub(crate) fn parse_viewport(text: &str) -> Result<(u32, u32), String> {
    let (w, h) = text
        .split_once(['x', 'X', '×'])
        .ok_or_else(|| format!("viewport `{text}` is not WxH"))?;
    let width: u32 = w
        .trim()
        .parse()
        .map_err(|_| format!("viewport `{text}` is not WxH"))?;
    let height: u32 = h
        .trim()
        .parse()
        .map_err(|_| format!("viewport `{text}` is not WxH"))?;
    if width == 0 || height == 0 {
        return Err(format!("viewport `{text}` is empty"));
    }
    Ok((width, height))
}

pub(crate) fn parse_schemes(text: &str) -> Result<Vec<String>, String> {
    let schemes: Vec<String> = text
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if schemes.is_empty() {
        return Err("scheme is empty".into());
    }
    for scheme in &schemes {
        if scheme != "light" && scheme != "dark" {
            return Err(format!("color scheme `{scheme}` is not light or dark"));
        }
    }
    Ok(schemes)
}

pub(crate) fn tree_json(node: &TreeNode) -> Value {
    let mut obj = json!({
        "id": node.id,
        "kind": node.kind,
        "testID": node.test_id,
        "role": node.role,
        "label": node.label,
        "name": node.name,
        "text": node.text,
        "x": node.x,
        "y": node.y,
        "width": node.width,
        "height": node.height,
        "hidden": node.hidden,
        "disabled": node.disabled,
        "selected": node.selected,
        "children": node.children.iter().map(tree_json).collect::<Vec<_>>(),
    });
    if let Some(source) = &node.source {
        obj.as_object_mut().expect("object").insert(
            "source".into(),
            json!({ "file": source.file, "line": source.line, "col": source.col }),
        );
    }
    obj
}

fn layout_json(layout: &LayoutReport) -> Value {
    match layout {
        LayoutReport::One {
            selector,
            source,
            x,
            y,
            width,
            height,
            hidden,
            clipped,
        } => {
            let mut obj = json!({
                "selector": selector,
                "x": x,
                "y": y,
                "width": width,
                "height": height,
                "hidden": hidden,
                "clipped": clipped,
            });
            if let Some(source) = source {
                obj.as_object_mut().expect("object").insert(
                    "source".into(),
                    json!({ "file": source.file, "line": source.line, "col": source.col }),
                );
            }
            obj
        }
        LayoutReport::Tree(tree) => tree_json(tree),
    }
}

fn state_json(state: &StateReport) -> Value {
    json!({
        "viewport": { "width": state.width, "height": state.height },
        "colorScheme": state.scheme,
        "clock": { "paused": state.paused },
        "texts": state.texts,
        "window": state.window,
    })
}

fn logs_json(session: &InspectSession) -> Value {
    let (lines, stalls) = session.logs();
    json!({
        "lines": lines.iter().map(|l| json!({
            "level": l.level,
            "target": l.target,
            "message": l.message,
        })).collect::<Vec<_>>(),
        "stalls": stalls.iter().map(stall_json).collect::<Vec<_>>(),
    })
}

fn stall_json(stall: &Stall) -> Value {
    json!({ "ms": stall.ms, "detail": stall.detail })
}

fn perf_json(perf: &PerfReport) -> Value {
    json!({
        "commits": perf.commits.iter().map(|c| json!({
            "ms": c.ms,
            "ops": c.ops,
            "mounts": c.mounts,
            "reactiveEvalUs": c.reactive_eval_us,
            "styleResolveUs": c.style_resolve_us,
            "layoutUs": c.layout_us,
            "diffMountUs": c.diff_mount_us,
            "layoutCacheHits": c.layout_cache_hits,
            "textCacheHits": c.text_cache_hits,
        })).collect::<Vec<_>>(),
        "mountOps": perf.mount_ops,
        "commitCount": perf.commits.len(),
    })
}

fn journal_json(lines: &[JournalLine]) -> Value {
    let stalls: Vec<Value> = lines
        .iter()
        .filter_map(|line| {
            stall_ms(&line.message)
                .filter(|ms| *ms > STALL_MS)
                .map(|ms| json!({ "ms": ms, "detail": line.message, "target": line.target }))
        })
        .collect();
    json!({
        "lines": lines.iter().map(|l| json!({
            "level": l.level,
            "target": l.target,
            "message": l.message,
        })).collect::<Vec<_>>(),
        "stalls": stalls,
    })
}

fn stall_ms(message: &str) -> Option<f64> {
    let mut end = 0;
    let bytes = message.as_bytes();
    while end + 2 <= bytes.len() {
        if message[end..].starts_with("ms") {
            let start = message[..end]
                .rfind(|c: char| !c.is_ascii_digit() && c != '.')
                .map(|i| i + 1)
                .unwrap_or(0);
            if let Ok(ms) = message[start..end].parse::<f64>() {
                return Some(ms);
            }
        }
        end += 1;
    }
    None
}

fn arg_str(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn required(args: &Value, key: &str) -> Result<String, String> {
    arg_str(args, key).ok_or_else(|| format!("{key} is required"))
}

pub(crate) fn encode_png(frame: &Frame) -> anyhow::Result<Vec<u8>> {
    encode_rgba(frame.width, frame.height, &frame.rgba)
}

pub(crate) fn contact_sheet(frames: &[Frame]) -> anyhow::Result<Vec<u8>> {
    if frames.is_empty() {
        bail!("filmstrip has no frames");
    }
    let width = frames[0].width;
    let height = frames[0].height;
    let mut sheet = vec![0u8; (width as usize) * (frames.len()) * (height as usize) * 4];
    for (index, frame) in frames.iter().enumerate() {
        if frame.width != width || frame.height != height {
            bail!("filmstrip frames differ in size");
        }
        for y in 0..height as usize {
            let src = y * (width as usize) * 4;
            let dst = (y * (width as usize) * frames.len() + index * (width as usize)) * 4;
            let len = (width as usize) * 4;
            sheet[dst..dst + len].copy_from_slice(&frame.rgba[src..src + len]);
        }
    }
    encode_rgba(width * frames.len() as u32, height, &sheet)
}

fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> anyhow::Result<Vec<u8>> {
    use image::ImageEncoder as _;
    let mut bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    encoder
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .context("encode png")?;
    Ok(bytes)
}

fn png_json(png: &[u8]) -> Value {
    json!({
        "mimeType": "image/png",
        "base64": base64::engine::general_purpose::STANDARD.encode(png),
        "bytes": png.len(),
    })
}

fn png_of(value: Value) -> Result<Vec<u8>, String> {
    let text = value
        .as_str()
        .ok_or("the host's screenshot was not base64 text")?;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| format!("the host sent a broken picture: {e}"))
}

fn frame_of(png: Vec<u8>) -> Result<Frame, String> {
    let image = image::load_from_memory(&png)
        .map_err(|e| format!("the host sent a broken picture: {e}"))?;
    let rgba = image.to_rgba8();
    Ok(Frame {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

pub(crate) fn write_png(path: &Path, png: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, png).with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filmstrip_contact_sheet_is_one_png_wide_as_its_frames() {
        let frame = |pixel: u8| Frame {
            width: 2,
            height: 1,
            rgba: vec![pixel, 0, 0, 255, pixel, 0, 0, 255],
        };
        let png = contact_sheet(&[frame(10), frame(20)]).unwrap();
        assert_eq!(
            &png[..8],
            &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']
        );
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((image.width(), image.height()), (4, 1));
        assert_eq!(image.get_pixel(0, 0).0[0], 10);
        assert_eq!(image.get_pixel(2, 0).0[0], 20);
    }

    #[test]
    fn stall_journal_keeps_only_costs_over_16ms() {
        let lines = vec![
            JournalLine {
                level: "warn".into(),
                target: "runtime".into(),
                message: "ui stall 20ms in layout".into(),
            },
            JournalLine {
                level: "info".into(),
                target: "flow::perf".into(),
                message: "commit 4ms".into(),
            },
        ];
        let json = journal_json(&lines);
        assert_eq!(json["lines"].as_array().unwrap().len(), 2);
        let stalls = json["stalls"].as_array().unwrap();
        assert_eq!(stalls.len(), 1);
        assert!(stalls[0]["ms"].as_f64().unwrap() > 16.0);
    }

    #[test]
    fn schemes_and_viewports_parse() {
        assert_eq!(parse_schemes("light,dark").unwrap(), ["light", "dark"]);
        assert!(parse_schemes("blue").is_err());
        assert_eq!(parse_viewport("390x844").unwrap(), (390, 844));
        assert!(parse_viewport("390").is_err());
    }

    #[test]
    fn pick_color_samples_rgba_and_checks_bounds() {
        let frame = Frame {
            width: 2,
            height: 2,
            rgba: vec![
                10, 20, 30, 255, // (0,0)
                40, 50, 60, 128, // (1,0)
                70, 80, 90, 255, // (0,1)
                17, 34, 51, 255, // (1,1)
            ],
        };
        let picked = pick_color_json(&frame, 1, 1).unwrap();
        assert_eq!(picked["r"], 17);
        assert_eq!(picked["g"], 34);
        assert_eq!(picked["b"], 51);
        assert_eq!(picked["a"], 255);
        assert_eq!(picked["hex"], "#112233");
        assert_eq!(picked["hexa"], "#112233ff");
        assert!(pick_color_json(&frame, 2, 0).is_err());
        assert!(pick_color_json(&frame, 0, 2).is_err());
    }
}
