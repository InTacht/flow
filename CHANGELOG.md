# Changelog

All notable changes to `flow` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
