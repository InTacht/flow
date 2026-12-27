//! `flow mcp`: a JSON-RPC 2.0 stdio server for agents.
//!
//! Tools: `screenshot` (inline base64 PNG), `inspect`, `check`, `dev_preflight`, and `pick_color`.

use std::{
    io::{BufRead, Write},
    path::PathBuf,
};

use anyhow::Context as _;
use base64::Engine as _;
use serde_json::{Value, json};

use crate::{check, doctor, visual};

pub(crate) fn serve() -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.context("read mcp stdin")?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle_line(&line) {
            stdout.write_all(reply.as_bytes())?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

pub(crate) fn handle_line(line: &str) -> Option<String> {
    let message: Value = serde_json::from_str(line).ok()?;
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error(
            message.get("id").cloned(),
            -32600,
            "not json-rpc 2.0",
        ));
    }
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    id.as_ref()?;
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "flow", "version": env!("FLOW_VERSION_TEXT") }
        })),
        "tools/list" => Ok(tools()),
        "tools/call" => call_tool(&params),
        "ping" => Ok(json!({})),
        _ => Err((-32601, format!("unknown method `{method}`"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string(),
        Err((code, message)) => error(id, code, &message),
    })
}

fn tools() -> Value {
    json!({
        "tools": [
            tool("screenshot", "Capture a PNG of an app. Returns an image block and metadata. Without `attach` it is a sketch of the layout: boxes in made-up colors, no text.", json!({
                "type": "object",
                "properties": {
                    "entry": { "type": "string" },
                    "attach": { "type": "string" },
                    "scheme": { "type": "string", "description": "light, dark, or light,dark" },
                    "viewport": { "type": "string" },
                    "filmstrip": { "type": "integer" },
                    "step": { "type": "integer" }
                }
            })),
            tool("inspect", "Read or drive an app: tree, layout, state, press, type, scroll, hover, clock, prefer, logs, perf.", json!({
                "type": "object",
                "properties": {
                    "entry": { "type": "string" },
                    "attach": { "type": "string" },
                    "op": { "type": "string" },
                    "selector": { "type": "string" },
                    "text": { "type": "string" },
                    "distance": { "type": "number" },
                    "action": { "type": "string" },
                    "ms": { "type": "integer" },
                    "scheme": { "type": "string" },
                    "viewport": { "type": "string" }
                },
                "required": ["op"]
            })),
            tool("check", "Typecheck an app. Returns the JSON diagnostics report.", json!({
                "type": "object",
                "properties": {
                    "entry": { "type": "string" }
                },
                "required": ["entry"]
            })),
            tool("dev_preflight", "Run fast read-only host toolchain and target SDK prerequisite checks without downloading or compiling.", json!({
                "type": "object",
                "properties": {
                    "entry": { "type": "string" },
                    "target": { "type": "string", "description": "all, linux, macos, windows, ios, android, web, or tui" }
                }
            })),
            tool("pick_color", "Sample the rendered RGBA and hex color at pixel (x, y) of a running app (`attach`, \"\" for the only one).", json!({
                "type": "object",
                "properties": {
                    "entry": { "type": "string" },
                    "attach": { "type": "string" },
                    "x": { "type": "integer", "minimum": 0 },
                    "y": { "type": "integer", "minimum": 0 },
                    "scheme": { "type": "string" },
                    "viewport": { "type": "string" }
                },
                "required": ["attach", "x", "y"]
            }))
        ]
    })
}

fn tool(name: &str, description: &str, schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
    })
}

fn call_tool(params: &Value) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call needs a name".into()))?;
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    match name {
        "screenshot" => screenshot_tool(&args).map(|content| json!({ "content": content })),
        "inspect" => inspect_tool(&args).map(|value| {
            json!({
                "content": [{ "type": "text", "text": value.to_string() }]
            })
        }),
        "check" => check_tool(&args).map(|value| {
            json!({
                "content": [{ "type": "text", "text": value.to_string() }]
            })
        }),
        "dev_preflight" => dev_preflight_tool(&args).map(|value| {
            json!({
                "content": [{ "type": "text", "text": value.to_string() }]
            })
        }),
        "pick_color" => pick_color_tool(&args).map(|value| {
            json!({
                "content": [{ "type": "text", "text": value.to_string() }]
            })
        }),
        other => Err((-32602, format!("unknown tool `{other}`"))),
    }
}

fn screenshot_tool(args: &Value) -> Result<Vec<Value>, (i32, String)> {
    let schemes = match args.get("scheme").and_then(Value::as_str) {
        Some(scheme) => visual::parse_schemes(scheme).map_err(|e| (-32602, e))?,
        None => vec!["light".to_owned()],
    };
    let viewport = args
        .get("viewport")
        .and_then(Value::as_str)
        .map(visual::parse_viewport)
        .transpose()
        .map_err(|e| (-32602, e))?;
    let mut blocks = Vec::new();
    if let Some(spec) = args.get("attach").and_then(Value::as_str) {
        let entry = args.get("entry").and_then(Value::as_str).map(PathBuf::from);
        let addr =
            visual::resolve_attach(spec, entry.as_deref()).map_err(|e| (-32000, e.to_string()))?;
        for scheme in &schemes {
            flow_dev::call(
                addr,
                "prefer",
                json!({ "scheme": scheme, "viewport": viewport_text(viewport) }),
            )
            .map_err(|e| (-32000, e))?;
            let value = flow_dev::call(addr, "screenshot", json!({})).map_err(|e| (-32000, e))?;
            blocks.push(image_block(&value, scheme)?);
        }
        return Ok(blocks);
    }
    let entry = entry_of(args)?;
    let mut session = visual::open_headless(&entry).map_err(|e| (-32000, e.to_string()))?;
    if let Some(size) = viewport {
        session
            .prefer(None, Some(size), None)
            .map_err(|e| (-32000, e))?;
    }
    if let Some(duration) = args.get("filmstrip").and_then(Value::as_u64) {
        let step = args.get("step").and_then(Value::as_u64).unwrap_or(100);
        let frames = session.filmstrip(duration, step).map_err(|e| (-32000, e))?;
        let png = visual::contact_sheet(&frames).map_err(|e| (-32000, e.to_string()))?;
        blocks.push(image_png(
            &png,
            &json!({ "filmstrip": true, "frames": frames.len() }),
        )?);
        return Ok(blocks);
    }
    for scheme in &schemes {
        session
            .prefer(Some(scheme), None, None)
            .map_err(|e| (-32000, e))?;
        let png = visual::encode_png(&session.frame()).map_err(|e| (-32000, e.to_string()))?;
        blocks.push(image_png(
            &png,
            &json!({ "scheme": scheme, "bytes": png.len() }),
        )?);
    }
    Ok(blocks)
}

fn image_block(value: &Value, scheme: &str) -> Result<Value, (i32, String)> {
    let text = value
        .get("base64")
        .and_then(Value::as_str)
        .ok_or((-32000, "screenshot has no png".into()))?;
    let png = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| (-32000, e.to_string()))?;
    image_png(&png, &json!({ "scheme": scheme, "bytes": png.len() }))
}

fn image_png(png: &[u8], meta: &Value) -> Result<Value, (i32, String)> {
    Ok(json!({
        "type": "image",
        "data": base64::engine::general_purpose::STANDARD.encode(png),
        "mimeType": "image/png",
        "meta": meta,
    }))
}

fn inspect_tool(args: &Value) -> Result<Value, (i32, String)> {
    let op = args
        .get("op")
        .and_then(Value::as_str)
        .ok_or((-32602, "inspect needs op".into()))?;
    if let Some(spec) = args.get("attach").and_then(Value::as_str) {
        let entry = args.get("entry").and_then(Value::as_str).map(PathBuf::from);
        let addr =
            visual::resolve_attach(spec, entry.as_deref()).map_err(|e| (-32000, e.to_string()))?;
        return flow_dev::call(addr, op, args.clone()).map_err(|e| (-32000, e));
    }
    let entry = entry_of(args)?;
    let mut session = visual::open_headless(&entry).map_err(|e| (-32000, e.to_string()))?;
    visual::headless_value(&mut session, op, args).map_err(|e| (-32000, e))
}

fn check_tool(args: &Value) -> Result<Value, (i32, String)> {
    let entry = entry_of(args)?;
    let dir = entry
        .parent()
        .ok_or((-32602, "entry has no directory".into()))?;
    if !dir.join("tsconfig.json").is_file() {
        return Err((-32602, format!("{} has no tsconfig.json", dir.display())));
    }
    let tsc = check::typescript_path().map_err(|e| (-32000, e.to_string()))?;
    let report = check::check_report(&tsc, dir, &[]).map_err(|e| (-32000, e.to_string()))?;
    serde_json::to_value(&report).map_err(|e| (-32000, e.to_string()))
}

fn dev_preflight_tool(args: &Value) -> Result<Value, (i32, String)> {
    let target = match args.get("target").and_then(Value::as_str) {
        Some(name) => doctor::DoctorTarget::parse_name(name).map_err(|e| (-32602, e))?,
        None => doctor::DoctorTarget::All,
    };
    let entry = args.get("entry").and_then(Value::as_str).map(PathBuf::from);
    let report = doctor::diagnose(entry.as_deref(), target);
    serde_json::to_value(&report).map_err(|e| (-32000, e.to_string()))
}

fn pick_color_tool(args: &Value) -> Result<Value, (i32, String)> {
    let x = args
        .get("x")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or((-32602, "x is required".into()))?;
    let y = args
        .get("y")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or((-32602, "y is required".into()))?;
    let scheme = args.get("scheme").and_then(Value::as_str);
    let viewport = args
        .get("viewport")
        .and_then(Value::as_str)
        .map(visual::parse_viewport)
        .transpose()
        .map_err(|e| (-32602, e))?;
    if let Some(spec) = args.get("attach").and_then(Value::as_str) {
        let entry = args.get("entry").and_then(Value::as_str).map(PathBuf::from);
        let addr =
            visual::resolve_attach(spec, entry.as_deref()).map_err(|e| (-32000, e.to_string()))?;
        if scheme.is_some() || viewport.is_some() {
            flow_dev::call(
                addr,
                "prefer",
                json!({ "scheme": scheme, "viewport": viewport_text(viewport) }),
            )
            .map_err(|e| (-32000, e))?;
        }
        return flow_dev::call(addr, "color", json!({ "x": x, "y": y })).map_err(|e| (-32000, e));
    }
    Err((-32000, visual::NO_HEADLESS_COLOR.to_owned()))
}

fn entry_of(args: &Value) -> Result<PathBuf, (i32, String)> {
    args.get("entry")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or((-32602, "entry is required".into()))
}

fn viewport_text(viewport: Option<(u32, u32)>) -> Value {
    match viewport {
        Some((w, h)) => json!(format!("{w}x{h}")),
        None => Value::Null,
    }
}

fn error(id: Option<Value>, code: i32, message: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_lists_tools_and_a_call_returns_content() {
        let init =
            handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        let init: Value = serde_json::from_str(&init).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(init["result"]["serverInfo"]["name"], "flow");
        assert_eq!(init["id"], 1);

        let list = handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
        let list: Value = serde_json::from_str(&list).unwrap();
        let names: Vec<_> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"screenshot"));
        assert!(names.contains(&"inspect"));
        assert!(names.contains(&"check"));
        assert!(names.contains(&"dev_preflight"));
        assert!(names.contains(&"pick_color"));

        let missing_color = handle_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"pick_color","arguments":{"x":1,"y":2}}}"#,
        )
        .unwrap();
        let missing_color: Value = serde_json::from_str(&missing_color).unwrap();
        assert!(missing_color.get("error").is_some(), "{missing_color}");
        // Without a window there is no color to give, only a made-up one.
        assert!(
            missing_color.to_string().contains("no real colors"),
            "{missing_color}"
        );

        let preflight = handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"dev_preflight","arguments":{"target":"web"}}}"#,
        )
        .unwrap();
        let preflight: Value = serde_json::from_str(&preflight).unwrap();
        let text = preflight["result"]["content"][0]["text"].as_str().unwrap();
        let report: Value = serde_json::from_str(text).unwrap();
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["target"], "web");

        let missing = handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"inspect","arguments":{"op":"tree"}}}"#,
        )
        .unwrap();
        let missing: Value = serde_json::from_str(&missing).unwrap();
        assert!(missing.get("error").is_some(), "{missing}");

        let shot = image_png(&[0x89, b'P', b'N', b'G'], &json!({ "scheme": "light" })).unwrap();
        assert_eq!(shot["type"], "image");
        assert_eq!(shot["mimeType"], "image/png");
        assert!(shot["data"].as_str().unwrap().len() > 4);
        assert_eq!(shot["meta"]["scheme"], "light");
    }
}
