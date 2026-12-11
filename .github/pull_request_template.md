## What and why

<!-- One focused change. Summarize what changed and why. -->

## Checks

<!-- Tick what you ran. CONTRIBUTING.md lists platform-specific checks as well. -->

- [ ] `cargo +nightly fmt --all -- --check`
- [ ] `cargo clippy --locked -p flow-kernel -p flow-js -p flow-engine -p flow-command -p flow-bundler -p flow-base -p flow-package -p flow-dev -p xtask`
- [ ] `cargo test --locked -p flow-kernel -p flow-js -p flow-engine -p flow-command -p flow-bundler -p flow-base -p flow-package -p flow-dev -p xtask`
- [ ] `make dev` (`examples/starter` check and headless test)
- [ ] Platform-specific checks if touching a desktop or mobile host (iOS, Android, macOS, Linux, Windows, Web)
- [ ] CHANGELOG.md updated under `[Unreleased]` if behavior changed
