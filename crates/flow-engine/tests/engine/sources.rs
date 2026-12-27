//! `MarkdownStream` keeps a frozen prefix across `append`, and a
//! `ReadonlyListSource` virtualizes by `count` and `get`.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use crossbeam_channel::Receiver;
use flow_base::{MarkdownStream, markdown_stream};
use flow_engine::{App, Engine, EngineConfig, Environment};
use flow_kernel::{
    ApproxTextEngine, EventKind, EventPayload, MountBatch, MountItem, Size,
    element::Root,
    list_source::{ListSource, ListSourceChange, ReadonlyListSource},
    prelude::*,
};

use crate::ChannelSink;

fn start(root: Root) -> (Engine, Receiver<MountBatch>) {
    let (tx, rx) = crossbeam_channel::unbounded();
    let config = EngineConfig {
        app: App::Rust(root),
        viewport: Size::new(px(390.0), px(844.0)),
        trace: false,
        content_culling: false,
        network: None,
        websocket: None,
        refuse_connections: None,
        filesystem: None,
        assets: None,
        environment: Environment::default(),
        header_heights: (flow_kernel::Points(44.0), flow_kernel::Points(96.0)),
        limits: flow_engine::Limits::default(),
        ui_sets: Vec::new(),
        runtime: None,
        support_dir: None,
        cache: flow_engine::CacheOptions::off(),
        storage: None,
        clock: Default::default(),
        context: Default::default(),
        pinned: Default::default(),
        clipboard: None,
        host: Default::default(),
        picker: None,
        audio: None,
        windows: None,
        login_item: None,
        data_dir: None,
    };
    (
        Engine::start(config, || ApproxTextEngine, ChannelSink(tx)).unwrap(),
        rx,
    )
}

#[derive(Default)]
struct Seen {
    texts: HashMap<u32, String>,
}

impl Seen {
    /// Takes batches until every one of `parts` is shown (or 10 seconds
    /// passed), then until none arrives for 200 ms. The quiet period alone is
    /// no sign that the engine is done: on a busy machine the first batch
    /// itself can take longer.
    fn take_until(&mut self, rx: &Receiver<MountBatch>, parts: &[&str]) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while parts.iter().any(|part| self.id_of(part).is_none()) {
            let Ok(batch) = rx.recv_deadline(deadline) else {
                return;
            };
            self.add(batch);
        }
        while let Ok(batch) = rx.recv_timeout(Duration::from_millis(200)) {
            self.add(batch);
        }
    }

    fn add(&mut self, batch: MountBatch) {
        for item in batch.items {
            if let MountItem::Text { id, text, .. } = item {
                self.texts.insert(id, text.text.clone());
            }
        }
    }

    fn id_of(&self, part: &str) -> Option<u32> {
        self.texts
            .iter()
            .find(|(_, text)| text.contains(part))
            .map(|(id, _)| *id)
    }
}

#[component]
fn Stream() -> impl IntoElement {
    let handle = component_ref::<MarkdownStream>();
    view()
        .flex_1()
        .child(text("grow").on_press(move |_: &()| {
            if let Some(api) = handle.api::<flow_base::MarkdownStreamController>() {
                api.append("\n\nGamma arrives.".into());
            }
        }))
        .child(
            markdown_stream()
                .component_ref(&handle)
                .markdown("Alpha paragraph.\n\nBeta stays."),
        )
}

#[test]
fn a_stream_append_keeps_the_prefix_text() {
    let (engine, rx) = start(Root::of::<Stream>());
    let mut seen = Seen::default();
    seen.take_until(&rx, &["Alpha", "grow"]);
    let alpha = seen.id_of("Alpha").expect("the prefix is shown");
    let grow = seen.id_of("grow").expect("the append control");
    engine
        .control()
        .dispatch_event(grow, EventKind::Press, EventPayload::None);
    seen.take_until(&rx, &["Gamma"]);
    assert_eq!(seen.id_of("Alpha"), Some(alpha), "{:?}", seen.texts);
    assert!(
        seen.texts.values().any(|text| text.contains("Gamma")),
        "{:?}",
        seen.texts
    );
}

#[component]
fn Big() -> impl IntoElement {
    let source = ReadonlyListSource::from_vec((0..5_000).map(|i| format!("row {i}")).collect());
    let reading = source.clone();
    let editing = source.clone();
    let note = signal("notes 0".to_owned());
    let noted = note;
    view()
        .flex_1()
        .child(text(move || noted.get()).on_press(move |_: &()| {
            editing.batch(|| {
                let at = editing.count() as u32;
                editing.splice(at, 0, vec!["extra".into()]);
                editing.splice(at, 0, vec!["more".into()]);
                editing.update(0, 1);
                editing.update(1, 1);
            });
            let n = editing.last_flush().len();
            noted.set(format!("notes {n}"));
            assert_eq!(
                editing.last_flush(),
                vec![
                    ListSourceChange::Splice {
                        at: 5000,
                        removed: 0,
                        added: 2,
                    },
                    ListSourceChange::Update { at: 0, count: 2 },
                ]
            );
        }))
        .child(
            virtual_list(source.tracked_count(), move |at| {
                view()
                    .h(px(40.0))
                    .child(text(reading.get(at.index()).unwrap_or_default()))
            })
            .estimated_item_size(px(40.0))
            .flex_1(),
        )
}

#[test]
fn a_source_list_reads_the_visible_window() {
    let (engine, rx) = start(Root::of::<Big>());
    let mut seen = Seen::default();
    seen.take_until(&rx, &["row 0", "notes 0"]);
    assert!(seen.id_of("row 0").is_some(), "{:?}", seen.texts);
    assert!(
        seen.id_of("row 4999").is_none(),
        "the tail was materialized: {:?}",
        seen.texts.keys().count()
    );
    let notes = seen.id_of("notes").expect("the note");
    engine
        .control()
        .dispatch_event(notes, EventKind::Press, EventPayload::None);
    seen.take_until(&rx, &["notes 2"]);
    assert_eq!(seen.texts.get(&notes).map(String::as_str), Some("notes 2"));
}
