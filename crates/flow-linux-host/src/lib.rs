//! Development host on Linux: runs any flow app in a GTK window.
//!
//! - `flow-linux-host --dev-server ws://127.0.0.1:8790/ws [--trace]` loads
//!   bundles pushed by `flow dev` / `flow run` and reloads on every rebuild.
//! - `flow-linux-host --bundle <path> [--trace]` runs a built bundle (`.flowc`
//!   is QuickJS bytecode, anything else JS source).
//!
//! - `--window-size 390x844` sets the window size.
//! - `--fps` logs the performance monitor's readings once a second (frame
//!   rate, frame and commit costs, CPU, memory).
//! - `--data-dir <dir>` keeps the apps' data there instead of the system's
//!   data directory (`flow test --target` gives each app a fresh one).
//! - `--app-id <id>` sets the application id (`com.example.app`); `flow run`
//!   passes the app's (`flow.json` `"id"`). The app's data (`Storage` of `flow`)
//!   is kept under the id its bundle carries, in the system's data
//!   directory.
//! - `--name <name>` sets the window title (`flow.json` `"name"`). With
//!   `--icon <path>`, it also installs the development icon and a hidden
//!   desktop entry so the taskbar shows that name and icon.
//! - `--background` runs the app in the background where a user may type
//!   on the display: its windows show without taking the focus from the
//!   app the user works in, and the test agent's keys go to the widgets
//!   (`flow test --target linux` passes it; on Xvfb, with no keyboard but
//!   its own virtual ones, the app runs as in the foreground).
//!
//! Without arguments it connects to the dev server on this machine.
//!
//! A library so that an app with Rust components of its own (`flow.json`
//! `"rust"`) builds the development host with them: its `main` calls
//! `flow_platform_linux::set_ui_sets` and then [`main`].

/// Runs the development host (until its window closes).
#[cfg(target_os = "linux")]
pub fn main() -> std::process::ExitCode {
    use std::{env, path::PathBuf};

    use flow_platform_linux::{AppOptions, AppSource, AssetBase, Bundle, Limits, dev, run_app};

    dev::init_logging();
    let mut source = None;
    // As the release runner runs the app: on its own.
    let mut options = AppOptions {
        limits: Limits::standalone(),
        ..AppOptions::default()
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dev-server" => source = args.next().map(AppSource::DevServer),
            "--bundle" => {
                let path = PathBuf::from(args.next().unwrap_or_default());
                // SAFETY: the developer names the file to run on the
                // command line of this development host.
                let bundle = match unsafe { Bundle::read_trusted(&path) } {
                    Ok(bundle) => bundle,
                    Err(err) => {
                        log::error!("cannot read bundle {}: {err}", path.display());
                        return std::process::ExitCode::FAILURE;
                    }
                };
                // `flow build` copies imported assets next to the bundle.
                options.asset_base = path
                    .parent()
                    .map(|dir| AssetBase::Directory(dir.join("assets")));
                source = Some(AppSource::Bundle(bundle));
            }
            "--trace" => options.trace = true,
            // The performance monitor's readings, once a second.
            "--fps" => options.fps = true,
            "--background" => options.background = true,
            "--app-id" => {
                if let Some(id) = args.next().filter(|id| !id.is_empty()) {
                    options.app_id = id;
                }
            }
            "--name" => {
                if let Some(name) = args.next().filter(|name| !name.is_empty()) {
                    options.title = name;
                    options.dev_entry = true;
                }
            }
            "--icon" => {
                if let Some(path) = args.next().filter(|path| !path.is_empty()) {
                    options.icon = Some(PathBuf::from(path));
                    options.dev_entry = true;
                }
            }
            // The app's data directory (`flow test --target` gives each app a
            // fresh one); the one under its id in the system's otherwise.
            "--data-dir" => {
                options.data_dir = args.next().map(PathBuf::from);
                // Its caches too (downloaded images): a test's app starts with none.
                if let Some(dir) = &options.data_dir {
                    options.cache = flow_engine::CacheOptions::at(flow_engine::CacheLocation::Dir(
                        dir.join("cache"),
                    ));
                }
            }
            "--window-size" => {
                if let Some((w, h)) = args.next().as_deref().and_then(|s| s.split_once('x')) {
                    options.size = (w.parse().unwrap_or(390), h.parse().unwrap_or(844));
                }
            }
            // URL schemes that open the app (flow.json `schemes`): `flow run`
            // registers them for the development host.
            "--schemes" => {
                options.schemes = args
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            // A URL the desktop opened the app with: GApplication's `open`
            // hears it.
            other if other.contains("://") => {}
            other => log::warn!("unknown argument {other}"),
        }
    }
    let source = source.unwrap_or_else(|| {
        use flow_dev::protocol::{DEFAULT_PORT, WS_PATH};
        AppSource::DevServer(format!("ws://127.0.0.1:{DEFAULT_PORT}{WS_PATH}"))
    });
    // The desktop starts this host for the app's links: it names the app,
    // so the running host of the app hears them.
    if !options.schemes.is_empty() {
        flow_platform_linux::set_exec_args(vec![
            "--app-id".to_owned(),
            options.app_id.clone(),
            "--schemes".to_owned(),
            options.schemes.join(","),
        ]);
    }
    if run_app(source, options) == flow_platform_linux::gtk4::glib::ExitCode::SUCCESS {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// Not on Linux: says so and exits.
#[cfg(not(target_os = "linux"))]
pub fn main() -> std::process::ExitCode {
    eprintln!("flow-linux-host runs on Linux");
    std::process::ExitCode::FAILURE
}
