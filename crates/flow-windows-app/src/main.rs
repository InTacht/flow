//! The release runner with `flow/base` (all of `flow/base`).

// A windowed program: no console opens with it.
#![windows_subsystem = "windows"]

fn main() -> std::process::ExitCode {
    // Runs any app's JS: every part of `flow/base` it may import.
    #[cfg(windows)]
    flow_platform_windows::set_ui_sets(vec![flow_base::registry()]);
    flow_windows_app::main()
}
