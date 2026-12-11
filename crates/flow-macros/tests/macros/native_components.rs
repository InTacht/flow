//! `#[native_components]`'s entries, called as the hosts flow generates call
//! them (`flow-command` `rust_app.rs`, `app_components()`): through a glob of the
//! crate in a block over FLOW's stand-in, which a crate without native
//! components leaves in place.

use std::cell::RefCell;

#[cfg(windows)]
use flow_kernel::element::__private::no_native_components as __flow_native_components_windows;
#[cfg(target_os = "linux")]
use flow_kernel::element::__private::no_native_components as __flow_native_components_linux;
#[cfg(target_os = "macos")]
use flow_kernel::element::__private::no_native_components as __flow_native_components_macos;
#[cfg(target_os = "android")]
use flow_kernel::element::__private::no_native_components as __flow_native_components_android;

/// A crate without `#[native_components]`.
mod without {}

/// Calls this platform's entry, whichever is in scope.
macro_rules! register {
    ($components:expr) => {
        #[cfg(windows)]
        __flow_native_components_windows($components);
        #[cfg(target_os = "linux")]
        __flow_native_components_linux($components);
        #[cfg(target_os = "macos")]
        __flow_native_components_macos($components);
        #[cfg(target_os = "android")]
        __flow_native_components_android($components);
    };
}

#[test]
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn the_hosts_register_a_crates_native_components_through_its_entry() {
    // Not `components`: the glob below imports the function of that name.
    let registered = RefCell::new(Vec::new());
    {
        // The entry at the crate's root (`main.rs`), which calls the
        // function named as its parameter.
        #[allow(unused_imports)]
        use crate::*;
        register!(&registered);
    }
    assert_eq!(*registered.borrow(), [std::env::consts::OS]);
    {
        #[allow(unused_imports)]
        use without::*;
        register!(&registered);
    }
    assert_eq!(
        *registered.borrow(),
        [std::env::consts::OS],
        "the stand-in registers nothing"
    );
}
