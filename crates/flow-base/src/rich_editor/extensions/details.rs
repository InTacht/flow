//! The collapsible `details` block (`<details>` / `<summary>`): a summary
//! line and the blocks under it, open or closed.

use serde_json::Value;

use super::extension::Extension;
use crate::rich_editor::{
    commands::{Dispatch, command, tiptap},
    model::{AttrSpec, Attrs, DomOutputSpec, Fragment, NodeSpec, ParseRule, Schema},
    state::EditorState,
};

fn attr(default: Option<Value>) -> AttrSpec {
    AttrSpec {
        default,
        rendered: false,
        // `to_dom` writes `open`; the HTML reader must not replace the
        // boolean `get_attrs` stored with the raw attribute text.
        parse_html: Some(crate::rich_editor::model::AttrParse::Skip),
        ..Default::default()
    }
}

fn details_spec() -> NodeSpec {
    NodeSpec {
        to_dom: Some(DomOutputSpec::render(|src| {
            let mut tag = DomOutputSpec::tag("details");
            if src.attr("open").and_then(Value::as_bool).unwrap_or(false) {
                tag = tag.attr("open", "open");
            }
            tag.hole()
        })),
        parse_dom: vec![ParseRule::tag("details").with_get_attrs(|input| {
            let open = input.element()?.attr("open").is_some();
            let mut attrs = Attrs::new();
            attrs.insert("open".into(), Value::Bool(open));
            Some(attrs)
        })],
        content: Some("summary block*".into()),
        group: Some("block".into()),
        defining: true,
        attrs: vec![("open".into(), attr(Some(Value::Bool(false))))],
        ..Default::default()
    }
}

fn summary_spec() -> NodeSpec {
    NodeSpec {
        to_dom: Some(DomOutputSpec::tag("summary").hole()),
        parse_dom: vec![ParseRule::tag("summary")],
        content: Some("inline*".into()),
        defining: true,
        attrs: Vec::new(),
        ..Default::default()
    }
}

/// `details` and `summary`. `toggleDetails` flips `open` when the selection
/// is inside a details block, and otherwise inserts an open one. Enter in
/// the summary toggles it.
pub fn details() -> Extension {
    Extension::node("details", |_| details_spec())
        .add_extensions(|_| vec![Extension::node("summary", |_| summary_spec())])
        .add_keyboard_shortcuts(|_| vec![("Enter".into(), command(enter_summary))])
        .add_commands(|_| vec![("toggleDetails".into(), toggle_command())])
}

fn toggle_command() -> crate::rich_editor::commands::CommandFactory {
    std::sync::Arc::new(|_: &Value, _: &Schema| Ok(command(toggle_details)))
}

fn open_of(node: &crate::rich_editor::model::Node) -> bool {
    node.attrs()
        .get("open")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The details block around the selection: its position and whether it is
/// open.
fn details_at(state: &EditorState) -> Option<(usize, bool)> {
    let at = state.selection().resolved_from();
    for depth in (0..=at.depth).rev() {
        let node = at.node(depth);
        if node.ty().name() == "details" {
            return Some((at.before(depth), open_of(node)));
        }
    }
    None
}

fn toggle_details(state: &EditorState, dispatch: Dispatch<'_>) -> bool {
    if let Some((pos, open)) = details_at(state) {
        let mut tr = state.tr();
        if tr
            .set_node_attribute(pos, "open", Value::Bool(!open))
            .is_err()
        {
            return false;
        }
        if let Some(dispatch) = dispatch {
            dispatch(tr);
        }
        return true;
    }
    insert_details(state, dispatch)
}

fn enter_summary(state: &EditorState, dispatch: Dispatch<'_>) -> bool {
    let at = state.selection().resolved_from();
    if at.parent().ty().name() != "summary" {
        return false;
    }
    toggle_details(state, dispatch)
}

fn insert_details(state: &EditorState, dispatch: Dispatch<'_>) -> bool {
    let Some(node) = fresh_details(state.schema()) else {
        return false;
    };
    let selection = state.selection();
    let mut tr = state.tr();
    if !tiptap::insert_content_in(
        &mut tr,
        selection.from(),
        selection.to(),
        &Fragment::from(node),
        tiptap::InsertContentOptions::default(),
    ) {
        return false;
    }
    if let Some(dispatch) = dispatch {
        dispatch(tr);
    }
    true
}

fn fresh_details(schema: &Schema) -> Option<crate::rich_editor::model::Node> {
    let details = schema.node_type("details")?;
    let summary = schema.node_type("summary")?;
    let paragraph = schema.node_type("paragraph")?;
    let summary = summary
        .create(None, Fragment::from(schema.text("Details", vec![])), vec![])
        .ok()?;
    let paragraph = paragraph.create(None, Fragment::empty(), vec![]).ok()?;
    let mut attrs = Attrs::new();
    attrs.insert("open".into(), Value::Bool(true));
    details
        .create(
            Some(attrs),
            Fragment::from(vec![summary, paragraph]),
            vec![],
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich_editor::{
        commands::Dispatch,
        extensions::{ExtensionManager, history, kit},
        formats::{DomParser, ParseOptions, doc_to_html},
        state::{EditorState, EditorStateConfig, TextSelection, Transaction},
    };

    fn open(doc: &crate::rich_editor::model::Node) -> bool {
        let details = doc.child(0);
        assert_eq!(details.ty().name(), "details", "{}", doc_to_html(doc));
        open_of(&details)
    }

    fn run(state: &EditorState, command: fn(&EditorState, Dispatch<'_>) -> bool) -> EditorState {
        let mut out = None;
        assert!(command(state, Some(&mut |tr: Transaction| out = Some(tr))));
        state.apply(out.expect("dispatched")).unwrap()
    }

    #[test]
    fn toggle_html_round_trip_and_undo() {
        let manager = ExtensionManager::with_core(vec![kit::starter_kit(), details()]).unwrap();
        let schema = manager.schema().clone();
        let parser = DomParser::from_schema(&schema);
        let html = "<details open=\"open\"><summary>Hi</summary><p>Body</p></details>";
        let doc = parser.parse(html, &ParseOptions::default());
        assert!(open(&doc), "{}", doc_to_html(&doc));
        assert_eq!(doc.child(0).child(0).ty().name(), "summary");
        let written = doc_to_html(&doc);
        assert!(written.contains("open"), "{written}");
        assert!(written.contains("<summary>Hi</summary>"), "{written}");
        let again = parser.parse(&written, &ParseOptions::default());
        assert!(open(&again));
        assert_eq!(again.text_content(), doc.text_content());

        let closed = parser.parse(
            "<details><summary>Hi</summary><p>Body</p></details>",
            &ParseOptions::default(),
        );
        assert!(!open(&closed));
        let selection = TextSelection::create(&closed, 2, None);
        let state = EditorState::create(
            EditorStateConfig::new(schema)
                .doc(closed)
                .selection(selection)
                .plugins(manager.plugins()),
        )
        .unwrap();
        assert!(enter_summary(&state, None));
        let opened = run(&state, toggle_details);
        assert!(open(opened.doc()));
        let undone = run(&opened, history::undo);
        assert!(!open(undone.doc()));
        let redone = run(&undone, history::redo);
        assert!(open(redone.doc()));
    }
}
