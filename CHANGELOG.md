# Changelog

All notable changes to `flow` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-27

### Added

- `flow doctor [ENTRY] [--target <target>] [--json]` checks `flow.json`, the build tools and the SDK of each target in under a second. It downloads and compiles nothing. A missing SDK of another platform is a warning, and an error only when `--target` names that platform. `flow mcp` has the same check as `dev_preflight` (#31).
- `flow build` and `flow package` run this check first and stop with the missing tool and how to install it. `--no-preflight` skips it (#31).
- `flow inspect tree` and `layout` name the source file, line and column of each view: `"source": {"file", "line", "col"}`. Only development and test bundles hold these; `--release` builds and packages do not (#32).
- `flow inspect color --x <x> --y <y>` returns the color of one pixel of a running app (`--attach`). `flow mcp` has it as `pick_color`. Without a window there are no real colors, so it says so (#33).
- Test selectors also find buttons, inputs and other controls by their accessible name, after `testID`, `accessibilityLabel` and visible text (#33).
- `flow dev --lan` serves devices on your network and protects the session with a new random token each time. The printed addresses contain it. `--lan-no-auth` turns the token off (#34).
- `@intacht/flow/setup` (`Setup.info`, `Setup.run`, `Setup.launch`, `Setup.close`) and the built-in `FLOWSTP1` Windows `Setup.exe` runtime in `flow-windows-app` (`--silent`, `--uninstall`, `--uninstall-clean`, `--repair`, `--dir`, shortcuts, `HKCU` uninstall registration, and `PATH` updates).

### Changed

- `flow package --target windows` now builds a self-extracting `Setup.exe` (`FLOWSTP1` with compiled setup TSX UI) by default instead of requiring Inno Setup; `"inno"` remains available when configured explicitly.
- Packaged artifacts use `{name}-["setup-"]{version}-{build}.{ext}` naming across targets (`-setup-` included only for setup installers).
- `flow screenshot` without `--target` or `--attach` says that its picture is a sketch of the layout, not the real look.
- `flow check` says when it passes, and shows the first download of the TypeScript compiler (#46).
- The installers show the download, say what to add to `PATH` and what to run next, name missing GTK 4 or WebKitGTK on Linux, and keep the old version when the new one does not start (#46).
- Building Flow from a checkout needs `xqua` 0.11.0 or newer; the managed `xqua` that `flow` installs when none is found is 0.11.1.
- macOS CI and release builds (macOS and iOS) run on the self-hosted Apple Silicon Mac runner with no GitHub-hosted fallback.

### Fixed

- `TimeField` and the time in `DatePicker`: a key typed right after another could count the earlier digit twice and set the wrong time.
- `flow inspect`, `flow screenshot` and `flow mcp` with `--attach` sometimes failed on Windows and macOS with a dropped connection.

### Known Limits

- No prebuilt binaries for Intel Macs or Windows on ARM.
- Desktop app windows on Linux require Ubuntu 24.04 or Debian 13 (GTK 4.14 and WebKitGTK 6.0).
- `flow dev --lan` traffic is not encrypted.

## [0.3.0] - 2026-12-21

### Added

- Reactivity and async UI: post-handler effect batching, `linkedSignal`, async `computed`, and `<Loading>` boundaries across kernel, JS, and web runtimes (#28).
- Static JSX template instantiation via `Op::CreateTemplate` across kernel, bundler, JS, and web runtimes (#27).
- Dev-loop ergonomics: incremental Rolldown HMR graph and transform cache, incremental `.flow/tsc.tsbuildinfo` type checks, HMR skip of unchanged asset rehashes, `--auto-reload` / `FLOW_AUTO_RELOAD` (additive `Hello.auto_reload`), and raising the soft open-file limit at CLI startup (#29).

### Changed

- Upgraded `wgpu` and `naga` to `30.0.2` and `quickjs-jit` / `quickjs-jit-stdlib` to `0.15.1` (`bc29` bytecode version) (#25).
- Engine performance: batched Rust prop runs in one commit batch, indexed event handlers with `O(released)` cleanup, dropped kept elements when `each` rows leave, and skipped idle JS GC during animations (#26).
- Infrastructure and release pipeline: split iOS builds into a parallel `build-ios` job on macOS (cutting `macos-arm64` release build time from 161m to 72m), pinned `xqua` to `0.8.0` across toolchain config and CI/Release workflows, removed stale `macos-x86_64` host mappings, and removed dead `phase_line` code (#24).
- Switched the `macOS` CI job to `blacksmith-6vcpu-macos-26` on same-repo runs after a GitHub-hosted runner acquisition failure (#27).
- Bumped `base64` to `0.23.1` (#23) and website `wrangler` to `4.176.0` (#20).

### Fixed

- Fixed the `@intacht/flow` module name in `crates/flow-platform-web/web/browser/hot.test.mjs` (#29).

## [0.2.1] - 2026-12-17

### Added

- Unified 7-target native delivery & updater architecture (#15):
  - Pure-Rust cross-platform PE32/PE32+ `.rsrc` icon writer (`RT_ICON` / `RT_GROUP_ICON`) preserving existing resources (`RT_MANIFEST`, `RT_VERSION`) on Linux, macOS, and Windows hosts (#16).
  - Backward-compatible `flow.json` `"installer"` and extended `"updater"` schemas plus Windows-only `Setup.exe` (`FLOWSTP1` zstd/SHA-256/Ed25519 self-extracting trailer, per-user zero-UAC default, `.lnk`, CLI `PATH`, Repair / Keep-Data / Clean Uninstall) (#17).
  - Branded macOS `--format dmg` + in-app lifecycle APIs (`moveToApplications()`, `installCliSymlink()`, `setLoginItem()`, `moveToTrash()`), pure-Rust Ubuntu `--format deb` + `integrateDesktop()`, and unified `@intacht/flow/updater` `useUpdater()` hook (Tier 1 strict JS/assets-only `.fpkg` OTA, Tier 2 zstd binary delta swap & rollback, mobile ABI-mismatch store handoff, Web/PWA Service Worker atomic swap & 5s boot guard) (#18).

### Fixed

- GitHub Releases now publish the web, iOS, Android, and terminal runtimes (`flow-web.tar.gz`, `flow-ios-macos-arm64.tar.gz`, `flow-android.tar.gz`, `flow-android-symbols.tar.gz`, and `flow-tui-<host>.tar.gz`) that `flow run` and `flow component add` download (#19).

### Changed

- Pinned `xqua` to `0.7.0`, migrated `flow check` to prefer `xqua`-managed TypeScript 7 (`tsgo`), moved macOS CI/Release runners to `macos-26`, and added Windows Defender exclusion on `%USERPROFILE%\.xqua`.
- Dropped `macos-x86_64` (Intel) from the Release matrix. Published host archives are `linux-x86_64`, `linux-arm64`, `macos-arm64`, and `windows-x86_64`.

## [0.2.0] - 2026-12-16

### Added

- `<AppletHost src="..." capabilities={...} />` sandboxed QuickJS isolate loading local `.tsx` and `.fpkg` views with live host `Theme` token inheritance and typed host bridge messages (#8).
- Explicit OTA `grantCeiling` enforcement (`Capabilities::exceeds` / `narrowed_to`, `verify_within`, and host grant ceiling checks) refusing capability escalation before staging or opening signed `.fpkg` updates.
- `<MarkdownStream>` and `MarkdownStreamController` (`append`, `reset`, `finish`) with 64-line chunked `syntect` checkpoints and frozen-prefix selection preservation.
- `ListSource` / `ReadonlyListSource<T>` with coalesced `reset` / `splice` / `update` notifications and JS/Web row source bridges.
- Core rendering and layout capabilities: `@container` queries (`@container`, `@container/<name>`, `@xs:`..`@2xl:`, `@min-[...]:`, `@max-[...]:`), scoped inherited `var(--token, fallback)` and linear `calc()`, interactive `GlassEffect` (`regular interactive`, `clear interactive`), animated `filter: blur()`, and `sharedElement` / `sharedTransition` cross-screen flights with `prefers-reduced-motion` cross-fade fallback.
- Collapsible `RichEditor` `Details` block (`toggleDetails`, Enter handling, HTML round-trip, undo/redo) wired into `examples/play`.
- `Core::commit` phase counters (`reactive_eval_us`, `style_resolve_us`, `layout_us`, `diff_mount_us`, layout/text cache hits) surfaced in `flow test --trace` and `flow inspect perf`, plus O(1) lazy virtualized list slot rebinding and definite-sized boundary relayout cutoffs.
- Web single-reflow batched DOM text measurement and content-hashed invariant runtime chunking (`flow-runtime.<hash>.js` + `flow.<hash>.wasm`).
- `flow test --coverage` emitting `lcov.info` and `coverage-summary.json` mapped back to `.ts`/`.tsx` via source maps.
- Apple public-API static CI gate (`scripts/check-apple-public-api.py`) wired into macOS CI and Release workflows.

### Changed

- Upgraded pinned `xqua` toolchain to `0.5.2` and migrated `cargo_metadata_command` to native `xqua metadata`.
- Completed nested `<Text>` span `testID` projection parity on Web (`data-testid`) and Android.

## [0.1.1] - 2026-12-16

### Added

- Loopback `127.0.0.1` inspect/attach sessions on `flow run` and `flow dev` with local session discovery.
- First-class agent visual and inspection CLI: `flow screenshot` (`--scheme light,dark`, `--viewport`, `--filmstrip`, `--step`, `--attach`), `flow inspect` (`--json` `tree`, `layout`, `state`, `press`/`type`/`scroll`/`hover`, `clock`, `prefer`, `logs` with >16 ms UI-thread stall journal, `perf`), `flow check --format json`, and `flow mcp` stdio server.
- `<Terminal>` `ansiColors` / `palette` props and live `theme.json` `terminal-ansi-*` tokens with light and dark defaults (#6).
- `detach` option on `process.run` / `process.spawn` to keep background daemons alive after natural exit while still terminating on kill, timeout, or VM teardown (#5).
- `[profile.balanced]` workspace build profile with hot-crate optimization overrides.

### Fixed

- Linux/WSLg `flow run` now passes `flow.json` `name` and `icon` to Linux and GPUI dev hosts and syncs the XDG icon and hidden `.desktop` entry (#9).
- `@intacht/flow/test` `process.spawn` mocks now return a child object synchronously matching real `process.spawn(...)` (#5).
- Enabled `TCP_NODELAY` on `flow-dev` server, site, and attach sockets; scheduled same-frame input paint and skipped empty shortcut matching on Linux; short-circuited empty `MountBatch` apply on macOS and iOS; skipped redundant `Op::SetProp` emissions for unchanged primitive props in `flow-js`.
- Restricted weekly grouped Cargo Dependabot PRs to `minor` and `patch` updates.

## [0.1.0] - 2026-12-13

### Added

- The engine in the root Cargo workspace (`xqua.toml`), with `@intacht/flow` and `@intacht/flow/*` imports and the `@intacht/flow-ui` component kit.
- The `flow` CLI, one binary, with managed `xqua` toolchain discovery/bootstrap, `flow upgrade`, `flow update`, `flow update-manifest`, and `flow native` iOS and Android host projects.
- Signed OTA packages (`.fpkg`) and the updater, with a trial run and rollback in each host.
- The showcase app (`examples/play`) plus the `starter`, `counter`, and `tasks` example apps.
- Five-platform release archives (`linux-x86_64`, `linux-arm64`, `macos-arm64`, `macos-x86_64`, `windows-x86_64`) with `SHA256SUMS`, build provenance attestations, and `install.sh` / `install.ps1`.
- The `flow.xqua.dev` static site on Cloudflare Workers (`website.yml`) and 4-job cross-platform CI (`ci.yml`).
- Engine crates under `crates/`, with one `Cargo.lock` and one `rust-toolchain.toml` (`crates/gpui` stays a workspace of its own), documentation in `docs/` and `docs/dev/`, and third-party attribution in `THIRD_PARTY_NOTICES.md`.
