# Development commands

Reference for contributors; read the relevant section before changing its area.
Paths and shell commands below are relative to the repository root.
This page is loaded on demand, not imported as an agent instruction file.

## Commands

```sh
cargo run [-- <app>] [-- --target macos|linux|windows|ios|android|gpui|catalyst]  # the gallery; default: this machine's backend (macos / linux / windows), hot reload; rebuilt and restarted on Rust changes
cargo run -- accordion [--section settings]                                        # the gallery opened at one demo (by name), only its section with that title: no taps or scrolling
FLOW_GALLERY_DEMO=accordion FLOW_GALLERY_SECTION=settings ./target/debug/flow test examples/play/App.tsx --target linux   # the same under flow test (steps on stdin)
cargo xtask [<app>] [--target macos|linux|windows|ios|android|gpui|catalyst] [-v] # the same without cargo's own two lines; -v (any flow / xtask command): all output
cargo build -p flow-command                                                             # build the flow CLI
./target/debug/flow init my-app --template ts|rust|mixed                            # new app: TSX, Rust (a Cargo project, "root"), or TSX that is also a crate ("rust": "."); asks on a terminal without --template
cargo build -p flow-ios-host --target aarch64-apple-ios-macabi                          # the Catalyst development host (flow run builds it in a checkout)
cargo build -p flow-ios-host --target aarch64-apple-ios-sim                             # the iOS simulator host (`flow run --target ios`)
cargo build -p flow-ios-app --target aarch64-apple-ios-sim                              # the release runner (`flow package --target ios-simulator`)
cargo build -p flow-linux-host                                                          # the Linux (GTK) development host (`flow run` on Linux builds it in a checkout)
cargo build -p flow-macos-host                                                          # the macOS (AppKit) development host (`flow run --target macos` builds it in a checkout)
cargo build -p flow-windows-host                                                        # the Windows development host (`flow run` on Windows builds it in a checkout)
cargo build --manifest-path crates/gpui/Cargo.toml --target-dir target -p flow-gpui-host                    # the GPUI development host (`flow run --target gpui` builds it in a checkout)
cargo build --manifest-path crates/gpui/Cargo.toml --target-dir target -p flow-gpui-host --features flow-gpui-host/runtime-shaders   # the same on a Mac without Xcode's Metal Toolchain (GPUI compiles its shaders at run time)
./target/debug/flow test examples/counter/App.tsx --trace                    # headless run: prints mount items and the time of every commit
echo 'await app.scroll("id:photos", 3000)' | ./target/release/flow test examples/play/Bench.tsx --trace   # headless scrolling (10pt per frame): per-frame list cost
echo 'await app.press("+1")' | ./target/debug/flow test examples/counter/App.tsx --trace   # steps from stdin (`app`: @intacht/flow/test's App)
./target/debug/flow test examples/play                                   # the app's tests (`*.test.tsx`, `@intacht/flow/test`), headless; --trace prints batches
./target/debug/flow test examples/play --target macos                    # the same tests in macOS windows: native input at the views (`flow_testing::agent`)
./target/debug/flow test examples/play --target web                      # in a headless Chrome / Edge / Chromium (found, or --browser <PATH>): trusted input over CDP
xvfb-run -a ./target/debug/flow test examples/play --target linux        # in GTK windows (a virtual display here); also windows, gpui
./target/debug/flow test examples/play --target ios                      # in an iOS simulator: a finger's touches and the keyboard's typing, as UIKit gets them
./target/debug/flow test examples/play --target android                  # on the device --device / ANDROID_SERIAL names, else the first adb lists: MotionEvents and KeyEvents at the window's views
echo 'await app.screenshot("a.png"); await app.press("label:Navigation"); await app.screenshot("b.png")' | ./target/debug/flow test examples/play/App.tsx --target macos   # check a platform change: steps from stdin in its window
./target/debug/flow check examples/tasks                                    # type check (TypeScript 7's native tsc, downloaded once; no Node), warning of what flow.json is ignored or refused
./target/debug/flow run examples/counter --trace                            # dev server + this desktop's native host, hot reload on save
./target/debug/flow run examples/play --target ios                       # in an iOS simulator (boots one; needs the flow-ios-host sim build)
./target/debug/flow run examples/play --target android                   # on an emulator / device (needs `cargo xtask android --dev`)
./target/debug/flow run examples/play --target linux                     # in a GTK window (the default on Linux)
./target/debug/flow run examples/play --target windows                   # in a Win32 window, 1200×800 (the default on Windows)
./target/debug/flow run examples/play --target gpui                      # in a GPUI window (macOS, Windows, Linux), as GPUI apps embed it
./target/debug/flow run examples/play --target web                       # in the browser (the dev server serves the page)
./target/debug/flow package examples/play --target web --run             # a static site (files named by content), served on this machine
./target/debug/flow package examples/play --target ios-simulator --run   # installable app (.app / .ipa / .apk)
cargo xtask android [--release] [--dev]                                            # Android runtime into target/android/<profile>[-dev]
cargo xtask android-embed [--no-dev] [--abi <abi>]                                 # flow.aar and flow-dev.aar into dist/flow/embed/android
cargo xtask dist                                                                   # the distribution in dist/flow
./target/debug/flow dev examples/counter --server-only                      # dev server only (for simulators / devices); prints local and LAN URLs
./target/debug/flow build examples/counter --release                        # writes bundle.js / bundle.flowc
./target/debug/flow keygen keys/root && ./target/debug/flow keygen keys/release      # signing keys (.secret / .pub)
./target/debug/flow certify --root keys/root.secret --key keys/release.pub --apps 'com.example.*' -o keys/release.cert
./target/debug/flow publish examples/counter --key keys/release.secret --cert keys/release.cert --build 2
./target/debug/flow publish ci.fpkg --key keys/platform.secret --cert keys/platform.cert -o out.fpkg   # a package signed again by another release key, contents kept
./target/debug/flow verify out/com.example.counter-2.fpkg --root keys/root.pub     # as a device would check it
./target/debug/flow revoke --root keys/root.secret --sequence 1 --package <sha256> -o revocations.json

cargo test --workspace
cargo test --release -p flow-engine --test engine bench_gallery_scroll -- --ignored --nocapture   # gallery scroll benchmark (JS + core)
cargo test --release -p flow-kernel bench_ -- --ignored --nocapture                # row / cell relayout benchmarks
cargo +nightly fmt --all                                                        # .rustfmt.toml uses nightly options
cargo clippy --workspace --all-targets
cargo clippy -p flow-platform-ios -p flow-ios-host -p flow-ios-app -p flow-kit --target aarch64-apple-ios-macabi --features flow-platform-ios/embed,flow-platform-ios/dev,flow-kit/camera,flow-kit/photos,flow-kit/push,flow-kit/speech
cargo xtask ios-embed [--dynamic] [--x86-64-simulator] [--no-catalyst] [--no-dev]   # FlowEngine(Dev).xcframework into dist/flow/embed/ios
cargo xtask web                                                                 # flow.wasm + player + website demos into website/public/play
cargo xtask compat                                                              # tests/compat's apps, and the API every recorded release froze (flow-compat)
cargo xtask compat record <version>                                             # record this checkout as a release in flow-compat (at release time)
cargo clippy -p flow-platform-web --target wasm32-unknown-unknown --features compiler   # the web backend (empty off WebAssembly)
cargo clippy -p flow-kit --target wasm32-unknown-unknown --features flow-kit/speech   # flow-kit's web code (empty off WebAssembly)
cargo clippy -p flow-platform-linux -p flow-linux-host -p flow-linux-app --all-targets      # the Linux backend (on Linux; empty elsewhere)
cargo clippy -p flow-platform-macos -p flow-macos-host -p flow-macos-app -p flow-kit --all-targets --features flow-platform-macos/dev,flow-kit/speech   # the macOS backend (on macOS)
cargo clippy -p flow-platform-windows -p flow-windows-host -p flow-windows-app -p flow-kit --all-targets --features flow-kit/speech   # the Windows backend (on Windows; empty elsewhere)
cargo test -p flow-platform-windows -p flow-windows-host -p flow-windows-app               # its tests (on Windows; they open no window)
(cd crates/gpui && cargo clippy --all-targets --features flow-platform-gpui/dev)        # the GPUI backend, its own workspace (empty off the desktops)
(cd crates/gpui && cargo test && cargo +nightly fmt --all)                              # its tests (they open no window) and formatting
cd website && bun run dev                                                       # the documentation site (builds the player too)
```

`flow-platform-ios` only compiles for `target_os = "ios"` (iOS devices, the iOS simulator and Catalyst); on a macOS
host it is an empty crate, so always run clippy on platform code with the Catalyst target. That target is for
compiling; to run an app on macOS use the default AppKit host, and `--target catalyst` only for Catalyst-specific work. Likewise
`flow-platform-android` is empty off Android: check it with `cargo xtask android` (which sets up the NDK linker, `CC`,
`AR` and bindgen's sysroot) and `cargo xtask clippy-android`. `flow-platform-linux` and its hosts are empty off Linux:
check them on Linux, with the GTK 4 (≥ 4.14) and GStreamer (core and base plug-ins, for sounds) development packages
installed. `flow-platform-macos` and its hosts are
empty off macOS (`target_os = "macos"`, not Catalyst). `flow-platform-windows` and its hosts are empty off Windows:
check them on Windows, with the MSVC Build Tools, the Windows SDK and LLVM (libclang for QuickJS' bindings);
`RUST_MIN_STACK=268435456` if rustc overflows its stack on the `windows` crate. The GPUI backend (`crates/gpui`) is
a workspace of its own: the main workspace's `cargo test --workspace` and clippy never build it, so build it when
it changes. Its crates build on all three desktops and are empty elsewhere; on Linux they need GPUI's X11 /
Wayland / xkbcommon / fontconfig packages plus GTK 3, WebKitGTK 4.1 (feature `webview`, on by default) and GStreamer
1.20+ with its base plug-ins (feature `video`, the host's); on macOS Xcode's Metal Toolchain, or the
feature `runtime-shaders` (`docs/dev/gpui.md`), which the CLI turns on when `xcrun metal` fails. It builds into the
repository's `target/`; dependencies only it uses are declared in `crates/gpui/Cargo.toml`, not the root. `.cargo/config.toml` sets
`IPHONEOS_DEPLOYMENT_TARGET = 15.0` for Rust and C alike.

## Verification after changes

1. `cargo test --workspace`, plus fmt and clippy as listed above (including the Catalyst target, the macOS crates, `cargo xtask clippy-android`, on Linux the Linux crates, on Windows the Windows crates; for changes in `crates/gpui` or to what it uses, its own tests and clippy there).
2. Changes to the runtime (`flow-js`), engine or core: run `flow test --trace` and check item counts and timings. Changes to
   anything apps use: `cargo xtask compat` passes, and `tests/compat/` checks the change (`docs/dev/compatibility.md`).
3. Changes to the platform layer: launch with `flow run`, check screenshots and simulate input where needed (the terminal needs the Screen
   Recording and Accessibility permissions; while the screen is locked the frontmost app is `loginwindow` and the
   system's clicks fail, but window screenshots still work, and `flow test --target macos` runs as unlocked: it is the way
   to check a macOS change while the screen is locked). iOS simulator: `xcrun simctl io booted screenshot`, `xcrun simctl ui booted appearance dark`.
   Android: `adb exec-out screencap -p`, `adb shell input tap|swipe|text|keyevent` (all work with the screen locked).
   The desktops: `flow test <entry> --target macos|linux|windows|gpui` with steps on standard input
   (`await app.screenshot("a.png"); await app.press("label:Plan")`) opens the app in the platform's window, acts with
   its input at the views the selectors name and takes screenshots, without touching the screen; the app's tests run
   there the same way (`docs/dev/tooling.md` "On a real platform"). Linux: under Xvfb (`xvfb-run -a`) on a machine
   without a display (`docs/dev/linux.md`). GPUI on Linux: on a rootful Xwayland display of its own started with
   `-shm` (`DISPLAY=:N`, `WEBKIT_DISABLE_DMABUF_RENDERER=1` for web views); screenshots are read from the X server
   (`docs/dev/gpui.md`).
