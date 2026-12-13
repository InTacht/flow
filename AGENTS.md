# Flow agents

Repo law for this tree. Zero em dashes. Opened alone, `Repo: .` or a missing Repo binds this file. Portable agents, rules, and `/loop*` skills live in `.agents/`, `.cursor/`, and `.claude/`.

## Role

Flow is a standalone app framework backed by Rust and TypeScript (iOS, Android, web, macOS, Linux, Windows, GPUI, and the terminal from one codebase): engine, CLI, SDK, examples, and the flow.xqua.dev site. Releases are GitHub Releases of this repository; there is no package registry. `website.yml` deploys the static site to Cloudflare Workers on `main`.

## Canon

`README.md` (layout and maintainer targets), `docs/engine.md` (framework overview), `docs/dev/agents.md` (engine engineering guidance), `Makefile`, this file. Temporary in-flight specs live in `.agents/specs/<slug>.md` (gitignored) until verified, then are pruned once absorbed into code, tests, and docs.

## Engine law

The engine is Flow's own code in this repository, in the root Cargo workspace (edition 2024, one `Cargo.lock` and one `rust-toolchain.toml`). `crates/gpui` stays a workspace of its own. Naming: crates are `flow-*`, app imports are `@intacht/flow` and `@intacht/flow/*`, the command line is `crates/flow-command` with one binary named `flow`, packages are `.fpkg`, config is `flow.json`. Edit the engine in place. Follow `docs/dev/agents.md` for engine work. Workspace members are the engine crates (`crates/flow-*`, `crates/xtask`); `crates/flow-command` is the CLI. No SDK crate yet.

## App language

App code is TypeScript only. An app's `flow.json` `entry` and every module its build resolves inside the app directory (outside `node_modules/` and `.flow/`) must be `.ts` or `.tsx`; a `.js`, `.jsx`, `.mjs` or `.cjs` app module fails the build and names the file. Generated `tsconfig` files keep `"strict": true` and never set `allowJs` or `checkJs`. JavaScript packages from npm can be imported. Rust apps (`flow.json` `root`) are unaffected. Enforced in `crates/flow-bundler` (`app_dir.rs`, `language.rs`, `plugin.rs`) with tests.

## Platforms

Eight run targets, one platform crate each: `flow-platform-ios` (iOS), `flow-platform-android`, `flow-platform-macos`, `flow-platform-windows`, `flow-platform-linux`, `flow-platform-web`, `flow-platform-tui`, and `flow-platform-gpui` (inside the `crates/gpui` workspace). `flow-platform-apple` is shared iOS and macOS support, not a target of its own. Each platform crate has a host and runner crate beside it where one is needed (`flow-ios-host`, `flow-ios-app`, and so on).

## Layout

`crates/flow-command` (the `flow` command, one binary: build, run, check, test, package, publish, `upgrade`, and `flow native` with the iOS and Android host templates in `templates/native/`; also the Windows `agent` shim), `crates/flow-*` (the engine: runtime, platforms, hosts, and the `flow-engine` runtime; `crates/gpui` is its own workspace), `packages/ui` (`@intacht/flow-ui`), `examples/` (`play`: the full multi-platform showcase app; `starter`: the quickstart reference app; `counter` and `tasks`), `website/` (the flow.xqua.dev static site, with the generated `theme.css`), `scripts/` (`release.sh`, `install/`), `docs/` (`native-hosts.md`: the iOS and Android host projects; `ota-and-trust.md`: the OTA and trust contract; `dev/`: maintainer docs), `xqua.toml`, `.github/workflows/` (`ci.yml`, `release.yml`, `website.yml`).

## Boundaries

Do not stand up a hosted control plane in this repo. The public releases are GitHub Releases; there is no package registry, and no hosting credentials belong in this tree.

## Build

Maintainer loop: `make dev`, `make test`, `xqua task run verify`. CLI check: `xqua check -p flow-command --json` and `xqua test -p flow-command --json`. End users install from the GitHub Releases of `InTacht/flow` and never run the Makefile; later upgrades are `flow upgrade`.
