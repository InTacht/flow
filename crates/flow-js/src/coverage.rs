//! Line hits for `flow test --coverage`.
//!
//! The engine thread arms a map, then the VM installs `__flowHit` before
//! the bundle runs. Instrumented bundles call it with a 1-based generated
//! line. The map stays with the caller, which joins it to the source map
//! after the engine stops.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use rquickjs::{Ctx, Function};

/// How many times each 1-based generated line ran.
pub type LineHits = Arc<Mutex<BTreeMap<u32, u64>>>;

thread_local! {
    static ARMED: RefCell<Option<LineHits>> = const { RefCell::new(None) };
}

/// The next VM created on this thread records into `hits`.
pub fn arm_coverage(hits: LineHits) {
    ARMED.with(|slot| *slot.borrow_mut() = Some(hits));
}

/// Installs `__flowHit` when [`arm_coverage`] ran on this thread.
pub(crate) fn install_armed(cx: &Ctx<'_>) -> Result<(), rquickjs::Error> {
    let Some(hits) = ARMED.with(|slot| slot.borrow_mut().take()) else {
        return Ok(());
    };
    let function = Function::new(cx.clone(), move |line: f64| {
        let line = line as u32;
        if line == 0 {
            return;
        }
        if let Ok(mut hits) = hits.lock() {
            *hits.entry(line).or_insert(0) += 1;
        }
    })?;
    cx.globals().set("__flowHit", function)?;
    Ok(())
}
