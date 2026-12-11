# Repository reference

Reference for contributors; read the relevant section before changing its area.
Paths and shell commands below are relative to the repository root.
This page is loaded on demand, not imported as an agent instruction file.

## Layout

```
crates/
  flow-kernel/            Platform-independent core: typed units and geometry (`geometry/`, as GPUI's), shadow tree, styles (CSS semantics, React Native's defaults for what nothing sets), Taffy layout (flex + grid + block, on the core's own layout tree: `core/layout_tree.rs`), text merging, list virtualization,
                       mount items; CSS values (`css.rs`: colors, lengths, shadows, gradients, filters), effects (`effects.rs`), Tailwind (`tailwind/`);
                       shaders (`shader.rs`: apps' WGSL `shade(uv)` checked with naga, uniforms packed, GLSL ES for the web);
                       CSS environment variables in padding and margin (`env(safe-area-inset-*)`, `env(keyboard-inset-height)`: `Core::sync_env`);
                       what iOS and Android share (`mobile.rs`: `@intacht/flow/mobile`'s `TabBar`, a native component the two backends register);
                       the reactive graph both sides run on (`reactive.rs`, Solid's algorithm, generic over the host), the loads of
                       resources both faces share (`resource.rs`); opening URLs outside the app (`open_url.rs`: the check, the flow); the selection across the texts of a selectable view (`selection.rs`, the platforms run it);
                       overlays (`overlay.rs`: anchors and their placement; `core/overlay.rs`: shown in the root view, outside presses,
                       Escape / back; docs/dev/elements.md "Overlays"); the native animation graph (`animation/`: value / interpolate /
                       math nodes, timing / spring / decay drivers; the platforms evaluate it every frame; `Animator`: its
                       bindings to views, gestures and scroll views); what the desktop backends share, free of any toolkit:
                       pointer decisions (`input.rs`: what a pointer may start, presses, hover, hit areas, wheel latching),
                       navigation decisions (`navigation.rs`: stacks' screens, transitions' timing and motion, what going back
                       acts on), one view's transitions, layout animations and keyframes (`transition.rs`: curves,
                       interpolation, timing), scroll views' state and physics (`scroll.rs`);
                       Rust components that run once (`element/`: signals, elements, bindings, typed styles, design tokens;
                       `core/components.rs`, `core/views.rs`), classes TS uses with `new` (`element/class.rs`), JS's calls into
                       Rust and what comes back, typed (`element/call.rs`: ops carrying closures, the event stream, posts); UI sets as data for the
                       toolchain (`element/description.rs`: exports, declarations, files; JSON for apps' describe programs); the runtime's Rust
                       modules (`runtime/`: `@intacht/flow`'s `Keyboard` and `Image` functions, `@intacht/flow/mobile`'s BackHandler, ...; their JS face is made from their specs),
                       the standard modules among them (`runtime/fs.rs`: `fs/promises`, `runtime/process.rs`, `runtime/net.rs`,
                       `runtime/websocket.rs`, `runtime/os.rs`) on the `System` their calls get (capabilities, data directory, quotas, per-VM state)
  flow-base/            `@intacht/flow/base`: unstyled base components (behavior, state, focus, accessibility; the look is the
                       app's): navigation (`NavStack`, `NavPage`), `Dialog`, `AlertDialog`, `Button`, `Link`, `Checkbox`, `Radio` / `RadioGroup`, `Switch`, `Tab` / `Tabs`, `Carousel` and its parts (slides on a native scroll view snapping to the slides' laid-out starts, previous / next, a pagination with a followed indicator, keys, a seamless loop of runways and translations the animation graph computes from the scroll offset: `carousel.rs`), `Avatar` / `AvatarGroup` (`avatar.rs`: a picture with its image status tracked natively and a row that places its first `limit`), `Toggle` / `ToggleGroup` (a toggle button and a toolbar of them: `toggle.rs`), `Toolbar` / `ToolbarGroup` / `ToolbarSeparator` (a bar of buttons, toggles and links: `toolbar.rs`; `roving.rs` the roving focus `Tabs`, `RadioGroup`, `ToggleGroup` and `Toolbar` share, its items in tree order through the core's `watch_order`), `Select` and `Combobox` (`select.rs`, `combobox.rs` on `listbox.rs`, the list's state machine they share), `Calendar` (`calendar.rs`: views, disabled dates, the days' keys), `TimeField` (`time_field.rs`: segments over one native text field), `DatePicker` (`date_picker.rs`: a calendar and time field in a popup; `popup.rs`'s `dropdown` is the popup `Select`, `Combobox` and `DatePicker` share), `Collapsible`, `Accordion` and its parts (`accordion.rs`: items open by the app's `value`, one at a time or several, panels revealed as `Collapsible`'s), `Progress`, `Terminal` (a program's output and the keys sent back: `term/`, its emulator on `vte`, `TerminalEmulator` the app's replacement), `Command` (a command palette: a search field over commands filtered natively, virtualized: `command.rs`), `EmojiPicker` (a search field over every emoji in groups, a virtualized grid with 2D keys, the app's recent emoji, names and skin tone: `emoji_picker/`, its data `emoji.tsv` made by `cargo xtask emoji-data` from emojibase-data), `Tree` (items that hold items, virtualized, one Tab stop: `tree.rs`), `Slider` (a value or a range along a track: `slider.rs`, numbers' rules in `numeric.rs`, a focused control's keys in `keys.rs`), `Scrollbar` (a bar of the app's own over a scroll view or list it names: `scrollbar.rs`, on the core's `watch_scroll`), `NumberInput` (a number typed or stepped: `number_input.rs`), `ColorPicker` and its parts `ColorArea`, `ColorSlider`, `ColorField`, `ColorSwatch`, `ColorEyeDropper` (a color in RGB, HSL, HSB or OKLCH: `color_picker/`), `OtpInput`, `Table` and its parts (`table.rs`: a table's roles, the look the app's), the charts' parts in the submodule `@intacht/flow/base/plot` (`Plot`, `Line`, `Area`, `Grid`, `Pie`, `Arc`, `Treemap`: `plot/treemap/`), `Input` (a native text input, made by `flow-js`), the status
                       bar, `TextView` (Markdown / HTML documents: `text_view/`, docs/dev/text-view.md), `ResizablePanelGroup` / `ResizablePanel` (`resizable/`), `DockArea` (a dockable workspace: splits, tab groups and edge docks whose layout is
                       data, `dock/`, docs/dev/dock.md), `Editor` (a code editor: highlighting, several carets, folds, search, diagnostics;
                       `editor/`, docs/dev/editor.md), `DiffView` (the changes between two texts or of a patch, split or unified: `diff/`,
                       docs/dev/diff.md), `DataTable` (a table that scrolls both ways over any number of rows and columns: selection, sorting, resizing,
                       moving, fixed columns; `data_table/`, docs/dev/data-table.md), `RichEditor`'s headless kernel after ProseMirror
                       (schema-defined documents, steps, transactions, states, commands, history, formats; `rich_editor/`,
                       docs/dev/rich-editor.md),
                       the popups on the core's overlays (`Popover`, `HoverCard`, `Menu` / `ContextMenu` / `MenuItem` / `MenuSeparator` / `Submenu`,
                       `Tooltip`, `Sheet`; presented per device: docs/dev/components.md "Popups"), written in Rust (the navigation and `Dialog` in `flow-js`); JS face and declarations made from their specs;
                       the theme (`theme.rs`: shadcn/ui's tokens and their defaults, `neutral`, read from shadcn's `cssVars` theme
                       files, which the core keeps as design tokens and no component of `flow-base` draws with)
  flow-macros/          `#[component]`, derives of Rust components (`Props`, `PropEnum`, `Event`, `JsObject`), `#[methods]`, `#[module]`, `#[class]`,
                       `#[native_module("…")]` (an app crate's UI set, which `rust_app.rs`'s generated code calls),
                       `#[native_components(<platform>)]` (an app crate's native components, which the generated hosts register), `Styled`'s spacing methods;
                       `HostProps` (the host elements' props: decoding, defaults and TS), `JsOps` (recorded operations: canvas)
  flow-js/              QuickJS host and FLOW's runtime: console / timers, bytecode compilation and loading, limits (`sandbox.rs`);
                       the native modules apps import (`modules.rs`: module table and loader; docs/dev/js-modules.md), the
                       app's side of the channel with the embedding app (`host_channel.rs`: `@intacht/flow`'s `host`), the
                       renderer of compiled JSX (`dom.rs`, `flow:rt`), JS's reactive graph (`reactive.rs`: `flow-kernel`'s
                       graph with JS values: signals, memos, effects, owners, context), `resource` (`resource.rs`), Rust components' and modules' JS face (`components.rs`), navigation,
                       lists, canvas, animation (`navigation.rs`, `list.rs`, `canvas.rs`, `animated.rs`), touches and the
                       responder system (`touch.rs`), the environment (`env.rs`), hot module replacement (`hot.rs`),
                       Rust classes (`classes.rs`: on the web classes' machinery);
                       decoding JS values into core types (`protocol.rs`); the web APIs of TS apps (`web/`: fetch, streams,
                       Blob / FormData, URL, encoding, events), native classes; the standard modules' VM side (`standard/`:
                       the catalog and its loader, LLRT's `buffer` / `crypto` / `path` / `url` / `zlib`, `console`,
                       the globals `WebSocket`, `process` and `nextTick`); the TypeScript declarations of all of it
                       (`declarations.rs`, from the declaration next to each export and spec)
  flow-engine/          Engine thread: drives flow-js + flow-kernel and hands one MountBatch per frame to the platform;
                       feature `shader`: the native backends' shader renderer (`shader.rs`: shader views' WGSL rendered with
                       wgpu offscreen, read back asynchronously, never blocking the main thread; docs/dev/shaders.md)
  flow-package/         Signed packages (`.fpkg`): Ed25519 keys, release-key certificates, revocation lists, the trust store
  flow-updater/          App self-update: manifests and their signatures, verified downloads, replacing the installed app on the desktop (docs/dev/updater.md); `flow-kernel`'s `runtime/updater.rs` is its JS face, `@intacht/flow/updater`
  flow-kit/           FLOW's official modules, a flowm apps install with `flow add flow-kit --features <name>`: one Cargo feature
                       per module (`camera`: `Camera`, photos from the system's camera on iOS and Android; `location`: `Location`, the
                       device's position on macOS, iOS and the web; `photos`:
                       `Photos`, the recent photos of the user's library on iOS; `push`: `Push`,
                       remote notifications on iOS and, through a push service's binding, Android; `speech`:
                       `Speech`, speech recognized as the user talks on macOS, iOS, Android, Windows and the web), its code in
                       `src/<name>/` on the platform crates' extension points, what the packaged app needs under
                       `[package.metadata.flow.features.<name>]` (merged into packages by `flow-command`'s `module_meta.rs`)
  flow-bundler/         Bundler: rolldown + Oxc (TS stripping) + FLOW's JSX compiler (`jsx.rs`, docs/dev/native-pipeline.md) + source maps;
                       imports of the native modules stay imports (`plugin.rs`), so a bundle holds only the app's code;
                       the app's themes (flow.json `tailwind` / `theme`, checked, handed to the renderer by the entry) and the
                       unknown-class check (`classes.rs`); the warning of components taking their props apart (`props.rs`);
                       development bundles with hot module replacement (`hot.rs`); the bundler's part of `.flow/types`
                       (`types.rs`: asset imports); feature `bundle` (default off in the workspace; the CLI turns it on) is
                       all of that, without it only `compile_module` (`compile.rs`: one module, no rolldown) is left, which
                       also builds for WebAssembly (the website's playground)
  flow-dev/             Dev tooling: dev server protocol, server (CLI, feature `server`), client (host, feature `client`)
  flow-testing/         Headless tests: the driver (`headless/`: an engine without a window, display frames, a model of the views,
                       the steps, stand-in network and storage, fetch on ureq; no QuickJS, for Rust apps' `cargo test`); feature
                       `js`: `flow test`'s side, the `@intacht/flow/test` module test files import (`module.rs`, Rust), each test file on an
                       engine of its own and each app it opens on a headless one (`run.rs`; the web page's host module,
                       flow.json `web.host`, answers `@intacht/flow`'s `host` there: `page_host.rs`) or a real host (`driver.rs`, `--target`),
                       apps' headless runners (`runner.rs`); feature `bundle`: building entries in process (TSX entries of
                       `cargo test`, the CLI's compiler); feature `agent`: a real host's test agent (`agent.rs`, the dev hosts'),
                       which takes the steps with the platform's input
  flow-platform-ios/    UIKit backend (iOS / simulator / Mac Catalyst): native view mounting, CoreText text engine, input, AppView, standalone app;
                       feature `dev`: dev server client, log forwarding, error overlay; feature `embed`: the C ABI (`embed.rs`,
                       `include/flow.h`) under the `FlowEngine` Swift module (`swift/FlowEngine.swift`) iOS apps embed flow with
  flow-platform-android/ Android backend: `libflow.so` (JNI glue, StaticLayout text engine, batch encoding, UI-thread animator) + the Java
                       runtime in `java/dev/flow` (FlowView, Mounter, views, images, networking); feature `dev` as above
  flow-platform-web/    WebAssembly backend (published web apps, `flow run --target web`, the website's live demos): the engine on
                       the page's main thread (`LocalEngine`), text laid out with browser font metrics, batches as JSON + CSS
                       for the DOM runtime in `web/flow.js`, the animator on requestAnimationFrame, fetch over the browser's
                       (`net.rs`); app code runs on the browser's own JavaScript engine (feature `browser`: `src/browser/`
                       and `web/browser/`, no QuickJS in WebAssembly), feature `dev`: the development host's (`flow-dev.wasm`,
                       development bundles with hot updates, `web/browser/hot.js`, the model `flow test --target web` asks
                       about); `web/index.html` is the demo
                       player (`cargo xtask web`); feature `compiler`: the playground's TSX compiler (`flow-playground.wasm`)
                       (docs/dev/web.md)
  flow-platform-linux/  GTK 4 backend (Linux): one `FlowView` widget per node drawn with GSK, Pango text engine (typeset on the engine
                       thread, glyph runs drawn on the main thread), input, scroll views, navigation, video, native
                       components, AppView, standalone app; feature `dev`: dev server client, log forwarding, error overlay,
                       the test agent's platform part (`agent.rs`: `flow test --target linux`) (docs/dev/linux.md)
  flow-linux-host/      Development host on Linux (`flow run --target linux`): connects to a dev server or runs a bundle
  flow-linux-app/       Release runner on Linux: the executable of apps built by `flow package --target linux`
  flow-platform-apple/  Shared by the macOS and iOS backends: the notification center, how
                       drawn text splits into screen reader elements around its links and inline views, and
                       `unified_log`, the logger of the release runners and the iOS SDK (the unified log; stderr too
                       wherever it goes but /dev/null)
  flow-platform-macos/  AppKit backend (macOS): one flipped, layer-backed `NSView` per node decorated by Core Animation, CoreText text
                       (typeset on the engine thread), desktop input and scroll views as on Linux, navigation, video, web views,
                       native components, AppView, standalone app; feature `dev` as above (docs/dev/macos.md)
  flow-macos-host/      Development host on macOS (`flow run --target macos`): connects to a dev server or runs a bundle
  flow-macos-app/       Release runner on macOS: the executable of apps built by `flow package --target macos`
  flow-platform-windows/ Win32 backend (Windows): one retained `FlowView` per node, the tree drawn with Direct2D into a swap chain,
                       DirectWrite text engine (typeset on the engine thread, glyph runs drawn on the main thread), input
                       (mouse, touch, pen, wheel, precision touchpads), scroll views, FLOW's own text editor (IMM32 IME),
                       navigation, video (Media Foundation), web views (WebView2), native components, UI Automation,
                       AppView, standalone app; feature `dev` as above (docs/dev/windows.md)
  flow-windows-host/    Development host on Windows (`flow run --target windows`): connects to a dev server or runs a bundle
  flow-windows-app/     Release runner on Windows: the executable of apps built by `flow package --target windows`
  gpui/                The GPUI backend: a workspace of its own (`crates/gpui/Cargo.toml`, its own `Cargo.lock` and GPUI's dependencies),
                       excluded from the main one, so the main workspace's builds, tests and CI never build GPUI:
  gpui/flow-platform-gpui/ GPUI backend (macOS, Windows, Linux): the Windows backend's retained `FlowView` tree, input,
                       scrolling and editing logic, painted by one GPUI element per surface (`render.rs`: `SurfaceElement`,
                       `DrawCx` with the transform and opacity GPUI lacks), text shaped by GPUI's text system on the engine
                       thread, the main-thread queue (`rt.rs`), GPUI events (`events.rs`, keys as Windows VK codes);
                       `AppView` is a GPUI view for GPUI / GPUI Kit apps; features `webview` (wry), `video` (GStreamer),
                       `dev` as above, `shot` (screenshots on macOS / Windows: GPUI's test support), the runtime's
                       optional parts as the other platform crates (docs/dev/features.md); it is the
                       backend for embedding, standalone apps run on each OS's own backend (docs/dev/gpui.md)
  gpui/flow-gpui-host/  Development host on GPUI (`flow run --target gpui`): shows a TSX app as GPUI apps that embed it
                       show it; connects to a dev server or runs a bundle
  flow-ios-host/        Development host app (Catalyst / iOS simulator); connects to a dev server or runs a local bundle
  flow-ios-app/         Release runner: the executable of iOS apps built by `flow package`
  flow-command/             The `flow` command line (a binary): init / build / test / check / dev / run / package; keygen /
                       certify / publish / verify / revoke; apps with Rust components of their own (`rust_app.rs`: each crate
                       flow.json `"rust"` names, one or a list, has a `#[native_module("…")]` fn; a generated workspace in `.flow/rust`
                       with a `describe` program, which prints the sets as data for the CLI to bundle, compile and declare with, the
                       hosts and runners, and the headless runner of `flow test`; it takes flow's crates where the app's crates do:
                       crates.io at the CLI's version, or the checkout they depend on by path; docs/dev/tooling.md); web packages and the
                       browser host's pages (`web.rs`, `web/`); `flow test --target web`'s headless browser (`cdp.rs`, `test_web.rs`);
                       what it prints (`ui.rs`:
                       one line per step, tools' output only on failure, `-v` for everything; docs/dev/tooling.md "Output")
  xtask/               Maintainer tasks: `cargo xtask android` (Android runtime), `android-embed` (the Android SDK), `ios-embed` (the iOS SDK), `dist` (the distribution),
                       `web` (the WebAssembly runtime and the website's demos), `emoji-data` (`EmojiPicker`'s emoji from a release of emojibase-data), `compat` (runs `flow-compat` against this checkout;
                       `compat record <version>`: records a release there)
tests/compat/         The apps whose scripts check the API apps use (`flow-compat` builds and runs them): `cases/<domain>/` (one app per
                      domain, a module per case, `script.txt`), `<app>.txt` (the scripts of the compat apps)
skills/               The skills for coding agents that build apps with FLOW (`npx skills add InTacht/flow`): `skills/flow`, `skills/flow-design-guides`
docs/                 Documentation; `docs/dev/`: for developers of flow (architecture, internals, decisions, pitfalls)
website/              The static flow.xqua.dev site; see its README
examples/             The example apps: `starter` (the reference app), `counter`, and `tasks`; the showcase returns as `play`.
```

Website demos keep their internal styled UI in a shared source layer: components, icons, finishes, theme and table
part classes. Change shared visual rules there.

**Examples must be beautiful and refined.** An example app is what people judge FLOW by, so one is finished only when
it looks designed: colors from the theme's tokens (up and down, too, as `text-up` / `text-down`), restrained gradients
or real photographs instead of saturated placeholder tints, nothing clipped, even spacing and alignment, no leftover
boxes or debug-looking labels. Check a screenshot, in dark and light, before calling a demo done.

Dependency direction: `flow-kernel` ← `flow-js` ← `flow-engine` (also ← `flow-package`) ← `flow-platform-*` ←
`flow-ios-host` / `flow-ios-app` / `flow-linux-host` / `flow-linux-app` / `flow-macos-host` / `flow-macos-app` / `flow-windows-host` / `flow-windows-app` / `flow-gpui-host`; `flow-command` depends on `flow-bundler`, `flow-js` and `flow-engine`; `flow-bundler`'s feature `bundle` depends on `flow-js` (to check
imports against the names native modules export); `flow-base` depends on `flow-kernel` only and is used by the bundler
(declarations), the platforms and the CLI (registry). An app's own crates (its UI sets) depend on `flow-kernel` only and
are never linked into the CLI: it reads their UI sets as data (`flow_kernel::element::description`); the hosts and runners
`rust_app.rs` generates link them. `flow-kernel` must not depend on any platform or JS crate.

## Documentation

| Changing | Read |
|---|---|
| threads, the JS → native data flow, text pipeline | `docs/dev/architecture.md` |
| how apps are compiled and run: the JSX compiler, the renderer | `docs/dev/native-pipeline.md` |
| the native modules, where a new API goes, platform props | `docs/dev/js-modules.md` |
| API names: anything apps use, its props, events, slots and parts | `docs/dev/api-naming.md` |
| elements, touch, accessibility, the environment | `docs/dev/elements.md`, `text.md` |
| styles, Tailwind, effects | `docs/dev/styles.md` |
| units and geometry (`Points`, `Length`, `Bounds`, ...) | `docs/dev/geometry.md` |
| scroll views, zooming, `List` | `docs/dev/scrolling-and-lists.md` |
| animation, canvas, images | `docs/dev/animation.md`, `canvas.md`, `images.md` |
| shaders: WGSL views, the renderer | `docs/dev/shaders.md` |
| VM limits, capabilities, signed packages | `docs/dev/sandbox.md`, `signed-packages.md` |
| packaging, the iOS / Android SDKs, native components | `docs/dev/embedding.md` |
| `.flow/types`, the dev server, hot reload | `docs/dev/tooling.md` |
| the web runtime (`flow-platform-web`), the website's demos | `docs/dev/web.md`, `website/README.md` |
| the Linux backend (`flow-platform-linux`, GTK 4) | `docs/dev/linux.md` |
| the macOS backend (`flow-platform-macos`, AppKit) | `docs/dev/macos.md` |
| the Windows backend (`flow-platform-windows`, Win32 / Direct2D) | `docs/dev/windows.md` |
| the GPUI backend (`flow-platform-gpui`, macOS / Windows / Linux) | `docs/dev/gpui.md` |
| anything apps use: exports, `flow:rt`, props, events, style keys, Tailwind, declarations, behavior, formats | `docs/dev/compatibility.md` |
| a hot path | `docs/dev/performance.md` (baselines) |
| anything platform-specific | `docs/dev/pitfalls.md` (verified constraints, by area) |
| Rust components (`flow-base`'s, apps' UI sets) | `docs/dev/components.md` |
| `TextView`: Markdown / HTML documents, their parsers, parts and extensions | `docs/dev/text-view.md` |
| `DockArea` and `ResizablePanelGroup`: the layout data, render keys, drag and drop, compact presentation | `docs/dev/dock.md` |
| `Editor`: the code editor's model, display rows, input, keys, highlighting, search, diagnostics and parts | `docs/dev/editor.md` |
| `DiffView`: the line diff, pairing and inline changes, rows and separators, patches, parts | `docs/dev/diff.md` |
| platforms built outside FLOW: the extension points, `Environment::platform` (the platform's name beside the device's `Os`), external targets (`flow-platform-<name>`), the generated `flow_rust_app` | `docs/dev/platforms.md` |
| `DataTable`: columns, the virtual rows and columns, huge extents, selection, the layers | `docs/dev/data-table.md` |
| `RichEditor`: the schema, steps and transactions, positions, states, plugins, node views, formats | `docs/dev/rich-editor.md` |
| Rust classes TS uses (`#[class]`), module functions' kinds, callbacks, how calls and Rust components' props cross (typed) | `docs/dev/rust-classes.md`, `docs/dev/components.md` |

Keep them current: a change that alters documented behavior updates its page (or the module doc) in the same commit,
including the user-facing site in `website/`. User-facing pages and the README are written in
positive terms: what a platform or feature is and does, never what it is not or lacks, and name the product FLOW
(`flow` only in code).

Documentation lives in this repository across `docs/`, `docs/dev/`, `website/`, and each crate's module docs:
`docs/` and `website/` cover user-facing architecture, native hosts, and OTA trust boundaries, while `docs/dev/` and
crate module docs record engine mechanisms, data structures, invariants, commands, and verification.
