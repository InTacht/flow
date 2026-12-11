//! The development host with `@intacht/flow/base` (all of `@intacht/flow/base`).

fn main() -> std::process::ExitCode {
    // Runs any app's JS: every part of `@intacht/flow/base` it may import.
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    flow_platform_gpui::set_ui_sets(vec![flow_base::registry()]);
    flow_gpui_host::main()
}
