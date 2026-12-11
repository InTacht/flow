//! The development host with `@intacht/flow/base` (all of `@intacht/flow/base`).

fn main() {
    // Runs any app's JS: every part of `@intacht/flow/base` it may import.
    #[cfg(target_os = "ios")]
    flow_platform_ios::set_ui_sets(vec![flow_base::registry()]);
    flow_ios_host::main();
}
