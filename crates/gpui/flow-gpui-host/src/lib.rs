//! Development host on GPUI: runs a TSX app in a GPUI window, on macOS,
//! Windows and Linux, as GPUI apps that embed it show it.
//!
//! - `flow-gpui-host --dev-server ws://127.0.0.1:8790/ws [--trace]` loads
//!   bundles pushed by `flow dev` / `flow run` and reloads on every rebuild.
//! - `flow-gpui-host --bundle <path> [--trace]` runs a built bundle (`.flowc`
//!   is QuickJS bytecode, anything else JS source).
//! - `--window-size 1200x800` sets the window size.
//! - `--fps` logs frame statistics once a second (`flow::fps fps …`).
//! - `--app-id <id>` sets the application id (`com.example.app`); `flow run`
//!   passes the app's (`flow.json` `"id"`). The app's data (`Storage` of `flow`)
//!   is kept under the id its bundle carries, in the system's data
//!   directory.
//! - `--name <name>` sets the window title (`flow.json` `"name"`).
//! - `--icon <path>` is accepted so `flow run` can pass the app's icon.
//!   On Linux the CLI installs that icon for the taskbar before the host
//!   starts. The window's app id is still `--app-id`.
//! - `--background` runs the app in the background: it never becomes the
//!   active app and its window shows without taking the keyboard from the
//!   app the user works in (`flow test --target gpui` passes it; the test
//!   agent's input goes to the window directly).
//! - `--display <n>` centers the windows on display `n`: 1 is the primary
//!   display (on macOS the one with the menu bar), 2 the next, and so on;
//!   the primary one when there is no such display. `--display secondary`
//!   (what `flow test` passes unless told a display) centers them on the
//!   first display besides the primary one that does not mirror it, the
//!   primary one when there is no other.
//! - `--keep-window-size` keeps the windows at their size on a display
//!   they do not fit on (what `flow test` passes: a test's window is the
//!   size the test asks for).
//!
//! Without arguments it connects to the dev server on this machine.
//!
//! A library so that an app with Rust components of its own (`flow.json`
//! `"rust"`) builds the development host with them: its `main` calls
//! `flow_platform_gpui::set_ui_sets` and then [`main`].

/// Runs the development host (until its window closes).
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn main() -> std::process::ExitCode {
    use std::{env, path::PathBuf};

    use flow_platform_gpui::{
        AppOptions, AppSource, AssetBase, Bundle, Limits, WindowDisplay, dev, run_app,
    };

    dev::init_logging();
    let mut source = None;
    // As an app on its own, like the desktop runners run it.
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
            "--app-id" => {
                if let Some(id) = args.next().filter(|id| !id.is_empty()) {
                    options.app_id = id;
                }
            }
            "--name" => {
                if let Some(name) = args.next().filter(|name| !name.is_empty()) {
                    options.title = name;
                }
            }
            "--icon" => {
                let _ = args.next();
            }
            "--fps" => options.fps = true,
            "--background" => options.background = true,
            // A test's windows keep off the screen in use, at the size the
            // test asks for.
            "--display" => match args.next().as_deref() {
                Some("secondary") => options.display = Some(WindowDisplay::Secondary),
                Some(n) => match n.parse::<usize>() {
                    Ok(n) if n > 0 => options.display = Some(WindowDisplay::Index(n - 1)),
                    _ => log::warn!("--display takes a display's number, from 1, or `secondary`"),
                },
                None => log::warn!("--display takes a display's number, from 1, or `secondary`"),
            },
            "--keep-window-size" => options.keep_size = true,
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
                    options.size = (w.parse().unwrap_or(1200), h.parse().unwrap_or(800));
                }
            }
            other => log::warn!("unknown argument {other}"),
        }
    }
    let source = source.unwrap_or_else(|| {
        use flow_dev::protocol::{DEFAULT_PORT, WS_PATH};
        AppSource::DevServer(format!("ws://127.0.0.1:{DEFAULT_PORT}{WS_PATH}"))
    });
    run_app(source, options)
}

/// Not on the desktop: says so and exits.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn main() -> std::process::ExitCode {
    eprintln!("flow-gpui-host runs on macOS, Windows and Linux");
    std::process::ExitCode::FAILURE
}
