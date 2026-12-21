//! Headless inspect: the tree, layout, state, actions, clock, preferences,
//! logs and commit timings `flow inspect` and `flow screenshot` read.
//!
//! The clock is manual, so a filmstrip can seek it. A UI-thread cost above
//! [`STALL_MS`] is kept in the stall journal.

use std::time::{Duration, Instant, SystemTime};

use flow_engine::EngineConfig;
use flow_kernel::{Points, Size, geometry::px, time::Clock};

use crate::{Headless, TreeNode};

/// UI-thread work slower than this is a stall (one display frame at 60 Hz).
pub const STALL_MS: f64 = 16.0;

/// One console or runtime line.
#[derive(Debug, Clone, PartialEq)]
pub struct LogLine {
    /// `info`, `warn` or `error`.
    pub level: String,
    /// `js`, `runtime`, or another target.
    pub target: String,
    /// The text.
    pub message: String,
}

/// A UI-thread stall longer than [`STALL_MS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Stall {
    /// How long it took, in milliseconds.
    pub ms: f64,
    /// What was running.
    pub detail: String,
}

/// One commit the inspect session timed.
#[derive(Debug, Clone, PartialEq)]
pub struct CommitStat {
    /// Milliseconds.
    pub ms: f64,
    /// Mount ops applied.
    pub ops: u32,
    /// Mount items in the commit.
    pub mounts: u32,
    /// [`flow_kernel::CommitPhases::reactive_eval_us`].
    pub reactive_eval_us: u64,
    /// [`flow_kernel::CommitPhases::style_resolve_us`].
    pub style_resolve_us: u64,
    /// [`flow_kernel::CommitPhases::layout_us`].
    pub layout_us: u64,
    /// [`flow_kernel::CommitPhases::diff_mount_us`].
    pub diff_mount_us: u64,
    /// [`flow_kernel::CommitPhases::layout_cache_hits`].
    pub layout_cache_hits: u64,
    /// [`flow_kernel::CommitPhases::text_cache_hits`].
    pub text_cache_hits: u64,
}

/// A raster of the current tree, one pixel per point.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// RGBA, top to bottom, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// A headless app opened for inspect and screenshot.
pub struct InspectSession {
    app: Headless,
    paused: bool,
    scheme: String,
    width: u32,
    height: u32,
    logs: Vec<LogLine>,
    stalls: Vec<Stall>,
    commits: Vec<CommitStat>,
}

impl InspectSession {
    /// Opens `config` on a manual clock and waits for the first render.
    pub fn open_config(mut config: EngineConfig) -> Result<Self, String> {
        if !config.clock.is_manual() {
            config.clock = Clock::manual(SystemTime::UNIX_EPOCH).with_frames();
        }
        let width = px_len(config.viewport.width.0);
        let height = px_len(config.viewport.height.0);
        let mut app =
            Headless::start(config).map_err(|e| format!("the engine did not start: {e}"))?;
        let started = Instant::now();
        app.first_render()?;
        let mounts = u32::try_from(app.applied()).unwrap_or(u32::MAX);
        let mut session = Self {
            app,
            paused: true,
            scheme: "light".to_owned(),
            width,
            height,
            logs: Vec::new(),
            stalls: Vec::new(),
            commits: Vec::new(),
        };
        session.note(started, mounts, mounts, "open");
        Ok(session)
    }

    /// The semantic tree, including accessibility and `testID`.
    pub fn tree(&mut self) -> TreeNode {
        self.app.screen().semantic_tree()
    }

    /// Layout of `selector`, or of every view when `selector` is empty.
    pub fn layout(&mut self, selector: Option<&str>) -> Result<LayoutReport, String> {
        match selector.filter(|s| !s.is_empty()) {
            Some(selector) => {
                let layout = self
                    .app
                    .screen()
                    .layout(selector)?
                    .ok_or_else(|| format!("`{selector}` matches nothing on screen"))?;
                let source = self.app.screen().source(selector)?;
                Ok(LayoutReport::One {
                    selector: selector.to_owned(),
                    source,
                    x: layout.bounds.origin.x.0,
                    y: layout.bounds.origin.y.0,
                    width: layout.bounds.size.width.0,
                    height: layout.bounds.size.height.0,
                    hidden: layout.hidden,
                    clipped: layout.clipped,
                })
            }
            None => Ok(LayoutReport::Tree(self.tree())),
        }
    }

    /// Viewport, color scheme, clock and the texts on screen.
    pub fn state(&mut self) -> StateReport {
        let texts: Vec<String> = self
            .app
            .screen()
            .texts()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let window = self.app.window_state("main").ok().flatten().map(|state| {
            format!(
                "{}x{} @ {},{}",
                state.bounds.size.width.0,
                state.bounds.size.height.0,
                state.bounds.origin.x.0,
                state.bounds.origin.y.0
            )
        });
        StateReport {
            width: self.width,
            height: self.height,
            scheme: self.scheme.clone(),
            paused: self.paused,
            texts,
            window,
        }
    }

    /// Presses `selector`.
    pub fn press(&mut self, selector: &str) -> Result<(), String> {
        let started = Instant::now();
        self.app.press(selector)?;
        self.note(started, 1, 0, "press");
        Ok(())
    }

    /// Types `text` into `selector`.
    pub fn type_text(&mut self, selector: &str, text: &str) -> Result<(), String> {
        let started = Instant::now();
        self.app.type_text(selector, text)?;
        self.note(started, 1, 0, "type");
        Ok(())
    }

    /// Scrolls `selector` by `distance` points.
    pub fn scroll(&mut self, selector: &str, distance: f32) -> Result<(), String> {
        let started = Instant::now();
        self.app.scroll(selector, Points(distance))?;
        self.note(started, 1, 0, "scroll");
        Ok(())
    }

    /// Moves the pointer over `selector`.
    pub fn hover(&mut self, selector: &str) -> Result<(), String> {
        let started = Instant::now();
        self.app.hover(selector)?;
        self.note(started, 1, 0, "hover");
        Ok(())
    }

    /// `pause`, `advance` (`ms`), `settle`, or `resume`.
    pub fn clock(&mut self, action: &str, ms: Option<u64>) -> Result<(), String> {
        match action {
            "pause" => {
                self.paused = true;
                Ok(())
            }
            "resume" => {
                self.paused = false;
                Ok(())
            }
            "advance" => {
                let ms = ms.ok_or("clock advance needs milliseconds")?;
                let started = Instant::now();
                self.app.run_for(Duration::from_millis(ms))?;
                self.note(started, 1, 0, "clock.advance");
                Ok(())
            }
            "settle" => {
                let started = Instant::now();
                self.app.run_for(Duration::ZERO)?;
                self.note(started, 1, 0, "clock.settle");
                Ok(())
            }
            other => Err(format!(
                "clock action `{other}` is not pause, advance, settle or resume"
            )),
        }
    }

    /// Color scheme (`light` or `dark`), viewport `WxH`, and reduced motion.
    pub fn prefer(
        &mut self,
        scheme: Option<&str>,
        viewport: Option<(u32, u32)>,
        reduced_motion: Option<bool>,
    ) -> Result<(), String> {
        if let Some(scheme) = scheme {
            let dark = match scheme {
                "dark" => true,
                "light" => false,
                other => {
                    return Err(format!("color scheme `{other}` is not light or dark"));
                }
            };
            self.app
                .set_environment(&format!("setColorScheme({scheme})"), |env| {
                    env.color_scheme = if dark {
                        flow_kernel::platform::ColorScheme::Dark
                    } else {
                        flow_kernel::platform::ColorScheme::Light
                    };
                })?;
            self.scheme = scheme.to_owned();
        }
        if let Some(reduced) = reduced_motion {
            self.app
                .set_environment("prefer reducedMotion", |env| env.reduce_motion = reduced)?;
        }
        if let Some((width, height)) = viewport {
            self.app
                .set_viewport(Size::new(px(width as f32), px(height as f32)))?;
            self.width = px_len(width as f32);
            self.height = px_len(height as f32);
        }
        Ok(())
    }

    /// Console lines, runtime warnings and the stall journal.
    pub fn logs(&self) -> (&[LogLine], &[Stall]) {
        (&self.logs, &self.stalls)
    }

    /// Commit timings and mount op counts.
    pub fn perf(&self) -> PerfReport {
        let mount_ops = self.commits.iter().map(|c| u64::from(c.ops)).sum();
        PerfReport {
            commits: self.commits.clone(),
            mount_ops,
        }
    }

    /// Records a console or runtime line.
    pub fn record_log(&mut self, level: &str, target: &str, message: &str) {
        self.logs.push(LogLine {
            level: level.to_owned(),
            target: target.to_owned(),
            message: message.to_owned(),
        });
    }

    /// Records a UI-thread cost. Costs above [`STALL_MS`] join the stall journal.
    pub fn record_stall(&mut self, ms: f64, detail: &str) {
        self.commits.push(CommitStat {
            ms,
            ops: 1,
            mounts: 1,
            reactive_eval_us: 0,
            style_resolve_us: 0,
            layout_us: 0,
            diff_mount_us: 0,
            layout_cache_hits: 0,
            text_cache_hits: 0,
        });
        if ms > STALL_MS {
            self.stalls.push(Stall {
                ms,
                detail: detail.to_owned(),
            });
        }
    }

    /// A picture of the current tree.
    pub fn frame(&mut self) -> Frame {
        raster(&self.tree(), self.width, self.height, &self.scheme)
    }

    /// Frames from a paused clock, one every `step_ms`, covering `duration_ms`.
    pub fn filmstrip(&mut self, duration_ms: u64, step_ms: u64) -> Result<Vec<Frame>, String> {
        self.clock("pause", None)?;
        let step_ms = step_ms.max(1);
        let count = if duration_ms == 0 {
            1
        } else {
            (duration_ms / step_ms).max(1)
        };
        let mut frames = Vec::with_capacity(count as usize);
        for index in 0..count {
            if index > 0 {
                self.clock("advance", Some(step_ms))?;
            }
            frames.push(self.frame());
        }
        self.clock("settle", None)?;
        Ok(frames)
    }

    fn note(&mut self, started: Instant, ops: u32, mounts: u32, detail: &str) {
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        self.record_stall_parts(ms, ops, mounts, detail);
    }

    fn record_stall_parts(&mut self, ms: f64, ops: u32, mounts: u32, detail: &str) {
        self.commits.push(CommitStat {
            ms,
            ops,
            mounts,
            reactive_eval_us: 0,
            style_resolve_us: 0,
            layout_us: 0,
            diff_mount_us: 0,
            layout_cache_hits: 0,
            text_cache_hits: 0,
        });
        if ms > STALL_MS {
            self.stalls.push(Stall {
                ms,
                detail: detail.to_owned(),
            });
        }
    }
}

/// [`InspectSession::layout`].
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutReport {
    /// One view.
    One {
        /// The selector.
        selector: String,
        /// Dev-mode JSX source location, if available.
        source: Option<crate::screen::SourceLocation>,
        /// Left.
        x: f32,
        /// Top.
        y: f32,
        /// Width.
        width: f32,
        /// Height.
        height: f32,
        /// Hidden.
        hidden: bool,
        /// Clipped by a view around it.
        clipped: bool,
    },
    /// The whole tree.
    Tree(TreeNode),
}

/// [`InspectSession::state`].
#[derive(Debug, Clone, PartialEq)]
pub struct StateReport {
    /// Viewport width in points.
    pub width: u32,
    /// Viewport height in points.
    pub height: u32,
    /// `light` or `dark`.
    pub scheme: String,
    /// The manual clock is paused.
    pub paused: bool,
    /// Texts on screen, in order.
    pub texts: Vec<String>,
    /// The main window, when the platform reports one.
    pub window: Option<String>,
}

/// [`InspectSession::perf`].
#[derive(Debug, Clone, PartialEq)]
pub struct PerfReport {
    /// Timed commits, oldest first.
    pub commits: Vec<CommitStat>,
    /// Sum of commit op counts.
    pub mount_ops: u64,
}

impl PerfReport {
    /// JSON for `flow test --trace` and the inspect `perf` op.
    pub fn json(&self) -> String {
        let commits: Vec<String> = self
            .commits
            .iter()
            .map(|c| {
                format!(
                    "{{\"ms\":{},\"ops\":{},\"mounts\":{},\"reactiveEvalUs\":{},\"styleResolveUs\":{},\"layoutUs\":{},\"diffMountUs\":{},\"layoutCacheHits\":{},\"textCacheHits\":{}}}",
                    c.ms,
                    c.ops,
                    c.mounts,
                    c.reactive_eval_us,
                    c.style_resolve_us,
                    c.layout_us,
                    c.diff_mount_us,
                    c.layout_cache_hits,
                    c.text_cache_hits
                )
            })
            .collect();
        format!(
            "{{\"commits\":[{}],\"mountOps\":{},\"commitCount\":{}}}",
            commits.join(","),
            self.mount_ops,
            self.commits.len()
        )
    }
}

/// Opens the TSX entry `entry` for inspect.
#[cfg(feature = "bundle")]
pub fn open_tsx(
    entry: &std::path::Path,
    ui_sets: Vec<flow_kernel::element::Registry>,
) -> Result<InspectSession, String> {
    let bundle = crate::compile_tsx(entry, &ui_sets)?;
    let config = EngineConfig {
        ui_sets,
        ..EngineConfig::new(bundle)
    };
    InspectSession::open_config(config)
}

fn px_len(points: f32) -> u32 {
    points.round().clamp(1.0, 2000.0) as u32
}

fn raster(tree: &TreeNode, width: u32, height: u32, scheme: &str) -> Frame {
    let mut rgba = vec![0; (width as usize) * (height as usize) * 4];
    let bg = if scheme == "dark" {
        [0x1c, 0x1b, 0x19, 255]
    } else {
        [0xf7, 0xf6, 0xf3, 255]
    };
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&bg);
    }
    paint(tree, &mut rgba, width, height, scheme == "dark");
    Frame {
        width,
        height,
        rgba,
    }
}

fn paint(node: &TreeNode, rgba: &mut [u8], width: u32, height: u32, dark: bool) {
    if node.id != 0 && !node.hidden && node.width > 0.0 && node.height > 0.0 {
        let mut color = fill_of(node);
        if dark {
            color[0] /= 3;
            color[1] /= 3;
            color[2] /= 3;
        }
        let x0 = node.x.round().max(0.0) as u32;
        let y0 = node.y.round().max(0.0) as u32;
        let x1 = (node.x + node.width).round().max(0.0) as u32;
        let y1 = (node.y + node.height).round().max(0.0) as u32;
        for y in y0..y1.min(height) {
            for x in x0..x1.min(width) {
                let at = ((y as usize) * (width as usize) + (x as usize)) * 4;
                rgba[at..at + 4].copy_from_slice(&color);
            }
        }
    }
    for child in &node.children {
        paint(child, rgba, width, height, dark);
    }
}

fn fill_of(node: &TreeNode) -> [u8; 4] {
    let key = node
        .test_id
        .as_deref()
        .or(node.role.as_deref())
        .unwrap_or(node.kind.as_str());
    let mut hash = 17u32;
    for byte in key.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(u32::from(byte));
    }
    [
        ((hash >> 16) & 0xff) as u8,
        ((hash >> 8) & 0xff) as u8,
        (hash & 0xff) as u8,
        255,
    ]
}

#[cfg(test)]
mod tests {
    use flow_engine::EngineConfig;
    use flow_kernel::prelude::*;

    use super::*;
    use crate::windowed_root;

    #[component]
    fn Probe() -> impl IntoElement {
        let n = signal(0);
        view().test_id("root").child(
            text(move || format!("n={}", n.get()))
                .test_id("count")
                .on_press(move |_: &()| {
                    n.update(|v| *v += 1);
                }),
        )
    }

    fn session() -> InspectSession {
        InspectSession::open_config(EngineConfig::new(windowed_root::<Probe>())).unwrap()
    }

    fn find<'a>(node: &'a TreeNode, test_id: &str) -> Option<&'a TreeNode> {
        if node.test_id.as_deref() == Some(test_id) {
            return Some(node);
        }
        node.children.iter().find_map(|child| find(child, test_id))
    }

    #[test]
    fn tree_layout_state_clock_logs_and_perf() {
        let mut app = session();
        let tree = app.tree();
        let count = find(&tree, "count").expect("testID count");
        assert_eq!(count.kind, "text");
        assert!(count.name.contains("n=0") || count.text.as_deref() == Some("n=0"));
        let layout = app.layout(Some("id:count")).unwrap();
        let LayoutReport::One { width, height, .. } = layout else {
            panic!("one layout");
        };
        assert!(width > 0.0 && height > 0.0);

        let state = app.state();
        assert_eq!(state.scheme, "light");
        assert!(state.paused);
        assert!(state.texts.iter().any(|t| t.contains("n=0")));

        app.press("count").unwrap();
        assert!(app.state().texts.iter().any(|t| t.contains("n=1")));

        app.clock("advance", Some(32)).unwrap();
        app.clock("settle", None).unwrap();
        app.clock("resume", None).unwrap();
        assert!(!app.state().paused);
        app.clock("pause", None).unwrap();

        app.prefer(Some("dark"), Some((200, 120)), Some(true))
            .unwrap();
        let state = app.state();
        assert_eq!(state.scheme, "dark");
        assert_eq!((state.width, state.height), (200, 120));

        app.record_log("warn", "js", "watch the name field");
        app.record_stall(4.0, "fast commit");
        app.record_stall(20.0, "layout");
        let (lines, stalls) = app.logs();
        assert!(lines.iter().any(|l| l.level == "warn" && l.target == "js"));
        assert!(
            stalls
                .iter()
                .any(|s| s.detail == "layout" && s.ms > STALL_MS)
        );
        assert!(!stalls.iter().any(|s| s.detail == "fast commit"));

        let perf = app.perf();
        assert!(!perf.commits.is_empty());
        assert!(perf.mount_ops >= 1);

        let light = {
            app.prefer(Some("light"), None, None).unwrap();
            app.frame()
        };
        let dark = {
            app.prefer(Some("dark"), None, None).unwrap();
            app.frame()
        };
        assert_eq!(
            light.rgba.len(),
            (light.width as usize) * (light.height as usize) * 4
        );
        assert_ne!(light.rgba[..4], dark.rgba[..4]);

        let frames = app.filmstrip(40, 20).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].width, frames[1].width);
    }

    #[test]
    fn perf_json_names_phase_counters() {
        let report = PerfReport {
            commits: vec![CommitStat {
                ms: 1.5,
                ops: 2,
                mounts: 3,
                reactive_eval_us: 4,
                style_resolve_us: 5,
                layout_us: 6,
                diff_mount_us: 7,
                layout_cache_hits: 8,
                text_cache_hits: 9,
            }],
            mount_ops: 2,
        };
        let json = report.json();
        assert!(json.contains("\"reactiveEvalUs\":4"));
        assert!(json.contains("\"textCacheHits\":9"));
        assert!(json.contains("\"commitCount\":1"));
    }

    #[test]
    fn dev_bundle_records_source_location_on_tree_and_layout() {
        let dir = std::env::temp_dir().join(format!("flow-inspect-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let entry = dir.join("App.tsx");
        std::fs::write(
            &entry,
            "import { mount, View, Text } from \"@intacht/flow\";\n\
             function App() {\n\
               return <View testID=\"root-box\"><Text testID=\"hello\">Hi</Text></View>;\n\
             }\n\
             mount(App);\n",
        )
        .unwrap();
        let mut session = open_tsx(&entry, vec![flow_base::registry()]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let tree = session.tree();
        let hello = find_test_id(&tree, "hello").expect("hello node");
        let src = hello.source.as_ref().expect("source location");
        assert_eq!(src.file, "App.tsx");
        assert_eq!(src.line, 3);
        let layout = session.layout(Some("id:hello")).unwrap();
        match layout {
            LayoutReport::One { source, .. } => {
                let s = source.expect("layout source");
                assert_eq!(s.file, "App.tsx");
                assert_eq!(s.line, 3);
            }
            LayoutReport::Tree(_) => panic!("expected LayoutReport::One"),
        }
    }

    fn find_test_id<'a>(node: &'a TreeNode, id: &str) -> Option<&'a TreeNode> {
        if node.test_id.as_deref() == Some(id) {
            return Some(node);
        }
        node.children.iter().find_map(|c| find_test_id(c, id))
    }
}
