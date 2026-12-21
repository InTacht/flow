//! `flow inspect`: tree, layout, state, actions, clock, preferences, logs
//! and perf, on a headless app or a live loopback session.

use std::path::Path;

use anyhow::Context as _;
use serde_json::{Value, json};

use crate::visual;

pub(crate) struct InspectArgs<'a> {
    pub(crate) entry: Option<&'a Path>,
    pub(crate) attach: Option<&'a str>,
    pub(crate) json: bool,
    pub(crate) op: &'a str,
    pub(crate) selector: Option<&'a str>,
    pub(crate) text: Option<&'a str>,
    pub(crate) distance: Option<f32>,
    pub(crate) ms: Option<u64>,
    pub(crate) action: Option<&'a str>,
    pub(crate) scheme: Option<&'a str>,
    pub(crate) viewport: Option<&'a str>,
    pub(crate) reduced_motion: Option<bool>,
    pub(crate) x: Option<u32>,
    pub(crate) y: Option<u32>,
}

pub(crate) fn inspect(args: InspectArgs<'_>) -> anyhow::Result<()> {
    let value = args_json(&args);
    let result = if let Some(spec) = args.attach {
        let addr = visual::resolve_attach(spec, args.entry)?;
        flow_dev::call(addr, args.op, value).map_err(|e| anyhow::anyhow!(e))?
    } else {
        let entry = args.entry.context("inspect needs an entry, or --attach")?;
        let mut session = visual::open_headless(entry)?;
        visual::headless_value(&mut session, args.op, &value).map_err(|e| anyhow::anyhow!(e))?
    };
    if args.json {
        println!("{}", serde_json::to_string(&result)?);
    } else {
        println!("{}", serde_json::to_string_pretty(&result)?);
    }
    Ok(())
}

fn args_json(args: &InspectArgs<'_>) -> Value {
    let mut value = json!({});
    let map = value.as_object_mut().expect("object");
    if let Some(selector) = args.selector {
        map.insert("selector".into(), json!(selector));
    }
    if let Some(text) = args.text {
        map.insert("text".into(), json!(text));
    }
    if let Some(distance) = args.distance {
        map.insert("distance".into(), json!(distance));
    }
    if let Some(ms) = args.ms {
        map.insert("ms".into(), json!(ms));
    }
    if let Some(action) = args.action {
        map.insert("action".into(), json!(action));
    }
    if let Some(scheme) = args.scheme {
        map.insert("scheme".into(), json!(scheme));
    }
    if let Some(viewport) = args.viewport {
        map.insert("viewport".into(), json!(viewport));
    }
    if let Some(reduced) = args.reduced_motion {
        map.insert("reducedMotion".into(), json!(reduced));
    }
    if let Some(x) = args.x {
        map.insert("x".into(), json!(x));
    }
    if let Some(y) = args.y {
        map.insert("y".into(), json!(y));
    }
    value
}

/// `flow inspect <entry> <op>` or `flow inspect --attach <op>`.
pub(crate) fn split_args(
    attach: bool,
    args: &[String],
) -> anyhow::Result<(Option<String>, String)> {
    let known = |op: &str| {
        matches!(
            op,
            "tree"
                | "layout"
                | "state"
                | "press"
                | "type"
                | "scroll"
                | "hover"
                | "clock"
                | "prefer"
                | "logs"
                | "perf"
                | "color"
        )
    };
    match (attach, args) {
        (true, [op]) if known(op) => Ok((None, op.clone())),
        (true, [entry, op]) if known(op) => Ok((Some(entry.clone()), op.clone())),
        (false, [entry, op]) if known(op) => Ok((Some(entry.clone()), op.clone())),
        (false, [op]) if known(op) => {
            anyhow::bail!("inspect {op} needs an entry, or --attach")
        }
        _ => anyhow::bail!(
            "usage: flow inspect <entry> <tree|layout|state|press|type|scroll|hover|clock|prefer|logs|perf|color>"
        ),
    }
}
