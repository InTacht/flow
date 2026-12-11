//! The development host with `@intacht/flow/base` (all of `@intacht/flow/base`).

fn main() -> std::process::ExitCode {
    // Runs any app's JS: every part of `@intacht/flow/base` it may import.
    #[cfg(target_os = "macos")]
    flow_platform_macos::set_ui_sets(vec![flow_base::registry()]);
    flow_macos_host::main()
}
