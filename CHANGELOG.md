# Changelog

All notable changes to `flow` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-13

### Added

- The engine in the root Cargo workspace (`xqua.toml`), with `@intacht/flow` and `@intacht/flow/*` imports and the `@intacht/flow-ui` component kit.
- The `flow` CLI, one binary, with managed `xqua` toolchain discovery/bootstrap, `flow upgrade`, `flow update`, `flow update-manifest`, and `flow native` iOS and Android host projects.
- Signed OTA packages (`.fpkg`) and the updater, with a trial run and rollback in each host.
- The showcase app (`examples/play`) plus the `starter`, `counter`, and `tasks` example apps.
- Five-platform release archives (`linux-x86_64`, `linux-arm64`, `macos-arm64`, `macos-x86_64`, `windows-x86_64`) with `SHA256SUMS`, build provenance attestations, and `install.sh` / `install.ps1`.
- The `flow.xqua.dev` static site on Cloudflare Workers (`website.yml`) and 4-job cross-platform CI (`ci.yml`).
- Engine crates under `crates/`, with one `Cargo.lock` and one `rust-toolchain.toml` (`crates/gpui` stays a workspace of its own), documentation in `docs/` and `docs/dev/`, and third-party attribution in `THIRD_PARTY_NOTICES.md`.
