# Changelog

All notable changes to `flow` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## 0.1.0 (unreleased)

### Added

- The engine in the root Cargo workspace, with `@intacht/flow` and `@intacht/flow/*` imports and the `@intacht/flow-ui` component kit.
- The `flow` CLI, one binary, with `flow native` and the iOS and Android host projects.
- Signed OTA packages (`.fpkg`) and the updater, with a trial run and rollback in each host.
- The example apps `starter`, `counter`, and `tasks`.
- The flow.xqua.dev static site.
- Engine crates under `crates/`, with one `Cargo.lock` and one `rust-toolchain.toml` (`crates/gpui` stays a workspace of its own), documentation in `docs/` and `docs/dev/`, and third-party attribution in `THIRD_PARTY_NOTICES.md`.
