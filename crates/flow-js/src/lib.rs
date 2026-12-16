//! QuickJS host for flow.
//!
//! [`Host`] owns one QuickJS runtime and context, installs the globals
//! apps use (`console`, timers, web APIs such as `fetch`), serves flow's
//! native modules (`flow`, `flow:rt`, `flow/*`: the reactive graph, the
//! renderer, components), queues what the app changes as
//! [`flow_kernel::Op`]s and dispatches native events back into JS.
//!
//! A host is single-threaded (`!Send`): create and use it on the engine
//! thread.

mod animated;
mod applet;
mod bytecode;
mod canvas;
mod chunks;
mod classes;
mod clock;
mod components;
mod console;
mod coverage;
mod declarations;
mod desktop;
mod dom;
mod env;
mod error;
mod host;
mod host_channel;
mod hot;
mod i18n;
mod keymap;
mod list;
mod modules;
mod navigation;
mod net;
mod platform_modules;
mod protocol;
mod reactive;
mod rejections;
mod resource;
mod sandbox;
mod standard;
mod state;
mod timers;
mod touch;
mod updater;
mod web;
#[cfg(test)]
mod web_evaluation;
mod web_page;
mod window;

// The typed API check (docs/dev/geometry.md, "Typed API"): the scan is
// flow-kernel's; this crate's lists are `unitless.txt` and `untyped.txt`.
#[cfg(test)]
#[path = "../../flow-kernel/src/geometry/unit_scan.rs"]
mod unit_scan;

#[cfg(test)]
#[test]
fn public_api_is_typed() {
    unit_scan::check(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), &[]);
}

pub use flow_kernel::{
    js::Limits,
    platform::{ColorScheme, Environment, Idiom, Os},
};

pub use crate::{
    applet::{Loader, Program},
    bytecode::{
        BUNDLE_NAME, BYTECODE_VERSION, Strip, compile_bytecode, compile_bytecode_with,
        compile_chunk_bytecode,
    },
    coverage::{LineHits, arm_coverage},
    declarations::type_definitions,
    error::JsError,
    host::{ErrorHandler, Host, HostOptions, LineExtentMeasurer, TextMeasurer},
    net::{FetchEvent, FetchOp, HttpBody, HttpHead, HttpRequest, NetworkQueue, RequestId},
};

/// Marks an engine context to mount plain JS roots on the host's surface
/// instead of opening an implicit desktop window. Explicit windows and
/// the platform environment are unchanged.
#[doc(hidden)]
#[must_use]
pub fn with_inline_root(
    context: flow_kernel::element::EngineContext,
) -> flow_kernel::element::EngineContext {
    context.with(dom::InlineRoot)
}

/// The names native module `specifier` exports, if it is one: flow's own
/// modules, the runtime's and those of `ui_sets` (a bundler checks named
/// imports against them).
pub fn native_module_exports(
    specifier: &str,
    ui_sets: &[flow_kernel::element::description::SetDescription],
) -> Option<Vec<String>> {
    modules::ModuleTable::compiling(ui_sets).export_names(specifier)
}
