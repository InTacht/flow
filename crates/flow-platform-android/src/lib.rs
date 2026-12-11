//! Android backend for flow.
//!
//! Built as `libflow.so`, loaded by the Java runtime in `java/dev/flow`. The
//! split mirrors the Apple backend:
//!
//! - The engine thread runs JS and layout. Text is typeset there with
//!   `StaticLayout` (through JNI), and every commit is encoded into one
//!   `byte[]` (+ an object array for strings and layouts) that a single JNI
//!   call hands to the UI thread, where `Mounter.java` applies it.
//! - Native animations (flow-kernel's `animation` graph) run on the UI thread in Rust:
//!   `Choreographer` ticks call in, and changed values come back as a
//!   compact array.
//! - Selections across the texts of a selectable view use flow-kernel's model
//!   on the UI thread too (`selectable_view.rs`, `SelectableView.java`).
//!
//! On non-Android targets this crate is empty.

#![cfg(target_os = "android")]

pub mod activity;
#[cfg(feature = "dev")]
mod agent;
mod animation;
mod component;
mod context;
#[cfg(feature = "dev")]
mod dev;
mod encode;
mod host;
mod java;
mod keymap;
mod logger;
mod net;
pub mod notifications;
#[cfg(feature = "js")]
mod package;
pub mod permissions;
pub mod picker;
pub mod proxy;
mod selectable_view;
mod shader;
mod svg;
mod text;

use std::ffi::c_void;

pub use component::{ComponentContext, ComponentFactory, Components, NativeComponent};
/// What [`root!`] gives.
pub use flow_engine::Root;
/// What [`ui_sets!`] gives.
pub use flow_kernel::element::Registry;
pub use host::{run_root, set_runtime};

/// The UI sets apps import ([`set_ui_sets`]; by default `@intacht/flow/base`).
static UI_SETS: std::sync::RwLock<Option<Vec<flow_kernel::element::Registry>>> =
    std::sync::RwLock::new(None);

/// Sets the UI sets the engines started from now on serve: `@intacht/flow/base`
/// and an app's own Rust components (`flow.json` `"rust"`), which a host
/// built for the app passes before it starts.
pub fn set_ui_sets(sets: Vec<flow_kernel::element::Registry>) {
    *UI_SETS.write().unwrap_or_else(|e| e.into_inner()) = Some(sets);
}

/// The UI sets engines serve: [`set_ui_sets`]'s, else those of an app
/// library built with [`ui_sets!`], else `@intacht/flow/base`.
fn ui_sets() -> Vec<flow_kernel::element::Registry> {
    if let Some(sets) = UI_SETS.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return sets;
    }
    // SAFETY: looks up a symbol of the loaded libraries; [`ui_sets!`]
    // defines it with this signature, in a library built with this crate.
    let app = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"flow_app_ui_sets".as_ptr()) };
    if !app.is_null() {
        // SAFETY: as above.
        let sets: fn() -> Vec<flow_kernel::element::Registry> = unsafe { std::mem::transmute(app) };
        return sets();
    }
    vec![flow_base::registry()]
}

/// Returns the crate component registration callback exported via [`components!`].
pub(crate) fn app_components_fn() -> Option<fn(&Components)> {
    // SAFETY: looks up a symbol of the loaded libraries; [`components!`]
    // defines it with this signature in a library built with this crate.
    let app = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"flow_app_components".as_ptr()) };
    if app.is_null() {
        return None;
    }
    // SAFETY: as above.
    Some(unsafe { std::mem::transmute::<*mut c_void, fn(&Components)>(app) })
}

/// Registers the app crate's native components (`#[native_components(android)]`)
/// on every `FlowView` created from this `libflow.so`.
#[macro_export]
macro_rules! components {
    ($register:expr) => {
        #[unsafe(no_mangle)]
        fn flow_app_components(components: &$crate::Components) {
            ($register)(components);
        }
    };
}

/// Makes this library an app's `libflow.so` that serves `$sets` (an
/// expression giving the `Vec<Registry>` of `@intacht/flow/base` and the app's
/// own Rust components): `flow run` builds one for apps with `"rust"` in
/// `flow.json`.
#[macro_export]
macro_rules! ui_sets {
    ($sets:expr) => {
        #[unsafe(no_mangle)]
        fn flow_app_ui_sets() -> ::std::vec::Vec<$crate::Registry> {
            $sets
        }
    };
}
/// Makes `$root` (an expression giving a [`Root`]) the root of
/// an app of Rust only (`flow.json` `"root"`) in this development library:
/// what it runs when its dev server publishes the app as the host's root
/// (`flow test --target android` of such an app) instead of a bundle.
#[macro_export]
macro_rules! root {
    ($root:expr) => {
        #[unsafe(no_mangle)]
        fn flow_app_root() -> $crate::Root {
            $root
        }
    };
}

/// The app's Rust root, if this library has one ([`root!`]).
#[cfg(feature = "dev")]
fn app_root() -> Option<Root> {
    // SAFETY: looks up a symbol of the loaded libraries; [`root!`] defines
    // it with this signature, in a library built with this crate.
    let root = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"flow_app_root".as_ptr()) };
    if root.is_null() {
        return None;
    }
    // SAFETY: as above.
    let root: fn() -> Root = unsafe { std::mem::transmute(root) };
    Some(root())
}

/// The JNI bindings [`main`] expands to.
pub use jni;

/// Runs `f` with the current thread's JNI env (attaching the thread to the
/// VM for good), inside a local frame, for Rust code that calls into Java
/// ([`activity`], a flowm's own calls): what `f` returns, or why it failed
/// (a Java exception is described to the log and cleared, so later calls
/// work). Any thread, once the library is loaded.
pub fn with_env<R>(
    f: impl FnOnce(&mut jni::JNIEnv<'_>) -> jni::errors::Result<R>,
) -> jni::errors::Result<R> {
    java::try_with_env(f)
}
use jni::{JavaVM, sys::jint};

/// Called by the VM when `System.loadLibrary("flow")` runs.
#[unsafe(no_mangle)]
pub extern "system" fn JNI_OnLoad(vm: JavaVM, _: *mut c_void) -> jint {
    logger::init();
    if let Err(err) = java::init(vm) {
        log::error!("flow: JNI setup failed: {err}");
    }
    jni::sys::JNI_VERSION_1_6
}

/// Makes this library a Rust app's `libflow.so` (built by
/// `flow package --rust`): defines `Native.runRust`, which `AppActivity`
/// calls to run `$root` (a [`flow_engine::Root`]).
#[macro_export]
macro_rules! main {
    ($root:expr) => {
        #[unsafe(no_mangle)]
        extern "system" fn Java_dev_flow_Native_runRust(
            _: $crate::jni::JNIEnv<'_>,
            _: $crate::jni::objects::JClass<'_>,
            handle: $crate::jni::sys::jlong,
        ) {
            $crate::run_root(handle, $root);
        }
    };
}
