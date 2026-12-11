//! Runs FLOW's development host in the terminal.

fn main() -> std::process::ExitCode {
    match flow_tui_host::main() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("flow-tui-host: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
