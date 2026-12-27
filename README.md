# Flow

[![CI](https://github.com/InTacht/flow/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/InTacht/flow/actions/workflows/ci.yml)
[![Website](https://img.shields.io/badge/website-flow.xqua.dev-blue)](https://flow.xqua.dev)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

Flow is a cross-platform application framework backed by Rust, TypeScript, and the [xqua](https://xqua.dev) toolchain: build standalone or embeddable native apps for iOS, Android, macOS, Windows, Linux, GPUI, terminal, and web from one codebase. This repository holds the engine, the `flow` CLI, the themed UI kit, the examples, the docs content, and the [flow.xqua.dev](https://flow.xqua.dev) site.

The engine is Flow's own code in this repository (`crates/`, the root Cargo workspace): a Rust runtime, reactive graph, layout, and native renderers per platform, with app screens in TSX run on QuickJS (or written in Rust). The framework overview is [docs/engine.md](docs/engine.md). Screens are Flow engine UI, not React.

## Platforms

| Target | Drawn with | Crate |
| --- | --- | --- |
| iOS | UIKit, CoreText | `flow-platform-ios` |
| Android | Android views, `StaticLayout` | `flow-platform-android` |
| macOS | AppKit, Core Animation, CoreText | `flow-platform-macos` |
| Windows | Win32, Direct2D, DirectWrite | `flow-platform-windows` |
| Linux | GTK 4, Pango | `flow-platform-linux` |
| Web | HTML, CSS | `flow-platform-web` |
| GPUI | GPUI | `flow-platform-gpui` (in the `crates/gpui` workspace) |
| Terminal | ratatui | `flow-platform-tui` |

`flow-platform-apple` is shared iOS and macOS support, not a target of its own. Details and requirements: [docs/engine.md](docs/engine.md).

## Install (app developers)

No clone of this repo, no Rust, no Node.js, no account. Once per machine:

```sh
curl -fsSL https://flow.xqua.dev/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://flow.xqua.dev/install.ps1 | iex
```

The scripts download the archive for the machine from the latest GitHub Release and check it against that release's `SHA256SUMS`. Later upgrades are `flow upgrade`, which reads the latest release and stays on the installed channel.

Then make an app, change it, test it and package it:

```sh
flow init my-app
cd my-app
flow run                      # a window; edit App.tsx and it updates
flow test                     # runs App.test.tsx
flow check                    # type check
flow package --target linux   # or macos, windows, web, android, ios
```

There are builds for macOS on Apple silicon, Linux on x86-64 and arm64, and Windows on x86-64. On Linux the CLI needs glibc 2.35 or newer, and app windows need GTK 4.14 or newer and WebKitGTK 6.0, so Ubuntu 24.04 or Debian 13: `sudo apt install libgtk-4-1 libwebkitgtk-6.0-4`. The runtimes for web, Android, iOS and the terminal are downloaded when a command first needs them.

## Layout

| Path | What |
| --- | --- |
| `crates/flow-command` | The `flow` CLI, one binary: build, run, check, test, package, publish, `update`, `upgrade`, and `native` with the iOS and Android host templates (`templates/native/`). Also builds the Windows `agent` shim. |
| `crates/flow-*` | The engine in the root Cargo workspace: `flow-kernel`, `flow-base`, `flow-js`, `flow-engine`, the platform crates, hosts and runners, `flow-kit` (camera, photos, location, push, speech), and `flow-updater`. `crates/gpui` is a workspace of its own. |
| `packages/ui` | `@intacht/flow-ui`: themed component kit, surface finishes (`finishes.json`), control looks (`src/look/`), and `theme.json`. |
| `examples/` | The example apps: `play` (the full multi-platform showcase), `starter` (the quickstart reference app), `counter`, and `tasks`. |
| `website/` | The flow.xqua.dev static site (Cloudflare Workers static assets) and the generated `theme.css`. |
| `scripts/` | `release.sh` (called by the Makefile), `sync-theme.ps1`, and `install/` (the installers the release publishes). |
| `.github/workflows/` | `ci.yml` (format, clippy, tests, platform checks), `release.yml` (archives, checksums, attestations, GitHub Release), and `website.yml` (Cloudflare Workers deploy for `flow.xqua.dev`). |
| `xqua.toml` | Workspace gates, protected scopes, and typed maintainer tasks (`site-build`, `verify`, example checks). |
| `docs/` | Design notes. `native-hosts.md`: the iOS and Android host projects (`flow native`). `ota-and-trust.md`: the OTA and signed-package contract. |

## Maintainer

Development, tagging, and packaging go through the [Makefile](Makefile).

```sh
make dev             # check and test examples/starter
make test            # workspace tests
make version
make bump BUMP=patch # or minor. Major stays 0 unless ALLOW_MAJOR=1. Does not commit.
make tag             # commit the version and tag vX.Y.Z
make release-dry     # print what make release would do
make release         # bump, tag, and build archives in dist/ (no upload)
```

`make release` and `make cli` stage the five archives, `SHA256SUMS`, and the installers in `dist/release/`; they need macOS for the cross-builds. They do not upload. Publishing is the release workflow's job: pushing a `v*` tag builds the same archives on GitHub-hosted runners, attests them, writes `SHA256SUMS`, and creates the GitHub Release with the archives and the two installers attached. No hosting credentials live in this repository. `make artifacts` stages the engine embed binaries (`FlowEngine.xcframework`, `flow.aar`) in `dist/engine/` for local host work; releases do not upload them yet.

The flow.xqua.dev site is built with `website/build.sh` (`xqua task run site-build`) and deployed to Cloudflare Workers on `main` via `.github/workflows/website.yml`.

## Quickstart (this repo)

Install Rust (rustup) and [xqua](https://xqua.dev), then build the CLI from the checkout:

```sh
xqua fetch
xqua build -p flow-command --bin flow
```

Then run directly or via `./target/debug/flow`:

```sh
xqua exec --sandbox off -p flow-command --bin flow -- run examples/starter
xqua task run verify
```

`flow run` needs Rust, LLVM/libclang, and the platform C++ toolchain. `--release` builds optimized.

## Native hosts

`flow native add` writes an Xcode project (`ios/`) and a Gradle project (`android/`, API 26+) next to an app's `flow.json`; `flow init --native` does it for a new app. `flow native build ios|android [--release] [--dev] [--run]` copies the engine's embed libraries in, bundles the app and builds. The hosts run signed OTA packages with a trial run and rollback. See [docs/native-hosts.md](docs/native-hosts.md).

## OTA and trust

Signed packages (`.fpkg`, from `flow publish`), the trust store, and the updater (`@intacht/flow/updater`) are engine features. The verify-only package API for native hosts (verify, then accept once the new code has run) is in the engine code. The OTA and signed-package contract is in [docs/ota-and-trust.md](docs/ota-and-trust.md).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md). Report security issues privately through GitHub's advisory form for `InTacht/flow`. Notable changes are in [CHANGELOG.md](CHANGELOG.md). Licensed under [Apache-2.0](LICENSE).

## Engine model

The engine is Flow's code. Change it in place, in normal commits. App code imports `@intacht/flow` and `@intacht/flow/*` (`@intacht/flow/base`, `@intacht/flow/mobile`, `@intacht/flow/desktop`, `@intacht/flow/web`, `@intacht/flow/updater`, ...); Flow's own UI kit is `@intacht/flow-ui`. App config is `flow.json`. Engine work follows `docs/dev/agents.md`.

## Decisions

- The engine is Flow's own code in this repository.
- Import paths are `@intacht/flow` and `@intacht/flow/*`; the UI kit is `@intacht/flow-ui`.
- Browser targets use the engine's WASM target.
- Device APIs (camera, push, location, biometrics, SQLite) ship one module at a time, phones first.
- AI-generated UI ships only through the harness: compile, type-check, headless test, then a human reviews anything that touches money, auth, or personal data.

## Acknowledgements

Flow is built on third-party work used as dependencies and prior art, including GPUI (Zed Industries), GPUI Kit, `lb-wry`, `rust-i18n`, QuickJS via `quickjs-jit`, LLRT type declarations, and the vendored browser polyfills. [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists each component with its copyright holder, license and link.

## Status

- The engine is in-repo at v0.1.0: camera, photos, location, push (iOS and Android), speech, the updater (OTA), share, local notifications, deep links, haptics, and the date picker.
- `flow init` scaffolds an app (`--template ts|mixed|rust`).
- iOS and Android host projects (`flow native`), with signed OTA packages, a trial run and rollback in each host.
- Next: cohort rollout and update channels, host templates for web, macOS and Linux, and a broader set of Flow device modules, one at a time.

---

Flow is made by InTacht Labs (https://intacht.com). Apache-2.0.
