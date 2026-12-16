//! `<MarkdownStream>`: Markdown that grows by `append`, with a controller
//! (`append`, `reset`, `finish`) and the blocks before the tail kept.

use flow_kernel::prelude::*;

use super::{MarkdownOptions, text_view};

/// The props of [`MarkdownStream`].
#[derive(Debug, Clone, Copy, PartialEq, Props)]
pub struct MarkdownStreamProps {
    /// The text the stream starts from. Later `append` and `reset` calls
    /// own it; a change of this prop replaces the text and opens streaming
    /// again.
    pub markdown: Prop<Option<SharedString>>,
    /// Syntax read beyond CommonMark. `streaming` follows the controller:
    /// on until [`MarkdownStreamController::finish`].
    #[prop(default)]
    pub options: Prop<MarkdownOptions>,
    /// Its texts can be selected. A selection inside a frozen prefix block
    /// stays across a tail append (default true).
    #[prop(default = true)]
    pub selectable: Prop<bool>,
}

/// The ref of a [`MarkdownStream`]: `append`, `reset`, `finish`.
pub struct MarkdownStreamController {
    source: Signal<SharedString>,
    finished: Signal<bool>,
}

#[methods]
impl MarkdownStreamController {
    /// Adds `text` at the end. The blocks that can no longer change stay.
    pub fn append(&self, text: String) {
        self.source.update(|s| {
            let mut next = s.to_string();
            next.push_str(&text);
            *s = next.into();
        });
    }

    /// Replaces the text (`None` clears it) and opens streaming again.
    pub fn reset(&self, text: Option<String>) {
        self.source.set(text.unwrap_or_default().into());
        self.finished.set(false);
    }

    /// The reply is complete: the tail is parsed as written, not repaired.
    pub fn finish(&self) {
        self.finished.set(true);
    }
}

/// A [`super::TextView`] fed by [`MarkdownStreamController`].
///
/// Pass `markdown` for the text already in hand. `ref` is the controller:
/// `append` grows the tail, `reset` replaces it, `finish` closes the
/// stream. Prefix blocks keep their identity, so a selection inside one
/// survives an append.
#[component(methods = MarkdownStreamController)]
pub fn MarkdownStream(props: MarkdownStreamProps, cx: Scope<NoEvent>) -> impl IntoElement {
    let source = signal(SharedString::default());
    let finished = signal(false);
    let incoming = props.markdown;
    let seeded = source;
    effect(move || {
        if let Some(markdown) = incoming.get() {
            seeded.set(markdown);
            finished.set(false);
        }
    });
    cx.methods(MarkdownStreamController { source, finished });
    let options = props.options;
    text_view()
        .markdown(move || Some(source.get()))
        .selectable(props.selectable)
        .options(move || {
            let mut options = options.get();
            options.streaming = !finished.get();
            options
        })
}

#[cfg(test)]
mod tests {
    use flow_kernel::element::reactive::{Runtime, create_root};

    use super::*;
    use crate::text_view::{Parser, markdown::Incremental};

    fn streaming() -> Parser {
        Parser::new().options(MarkdownOptions {
            streaming: true,
            ..MarkdownOptions::default()
        })
    }

    #[test]
    fn append_reset_and_finish_move_the_source() {
        let runtime = Runtime::default();
        let _entered = runtime.enter();
        let (_owner, ()) = create_root(|| {
            let controller = MarkdownStreamController {
                source: signal("Hi".into()),
                finished: signal(false),
            };
            controller.append(" there".into());
            assert_eq!(controller.source.get_untracked().as_ref(), "Hi there");
            controller.finish();
            assert!(controller.finished.get_untracked());
            controller.reset(Some("X".into()));
            assert_eq!(controller.source.get_untracked().as_ref(), "X");
            assert!(!controller.finished.get_untracked());
            controller.reset(None);
            assert!(controller.source.get_untracked().is_empty());
        });
    }

    #[test]
    fn a_frozen_prefix_keeps_its_block_when_the_tail_grows() {
        let parser = streaming();
        let mut read = Incremental::default();
        // A boundary freezes the blocks before a line that has ended. The
        // last paragraph is the open tail and is parsed again.
        let first = SharedString::from("Alpha paragraph.\n\nBeta stays.\n\nStill here.");
        let parsed = read.parse(&parser, &first);
        assert!(parsed.blocks.len() >= 2);
        let grown =
            SharedString::from("Alpha paragraph.\n\nBeta stays.\n\nStill here.\n\nGamma arrives.");
        let next = read.parse(&parser, &grown);
        assert!(next.blocks.len() > parsed.blocks.len());
        assert_eq!(
            next.blocks[0].alloc_id(),
            parsed.blocks[0].alloc_id(),
            "the frozen prefix keeps its allocation"
        );
        let tail = parsed.blocks.len() - 1;
        assert_ne!(
            next.blocks[tail].alloc_id(),
            parsed.blocks[tail].alloc_id(),
            "the open tail is parsed again"
        );
    }
}
