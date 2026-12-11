# Contributor workflow

Reference for contributors; read the relevant section before changing its area.
Paths and shell commands below are relative to the repository root.
This page is loaded on demand, not imported as an agent instruction file.

## Commits and pull requests

Details and examples: "Commits and pull requests" in `CONTRIBUTING.md`.

- **All changes go through a pull request. Never push commits directly to `main`.** This includes code,
  documentation, release / version updates and CI / workflow fixes. Create a topic branch, push it and open a PR
  targeting `main`; merge through the PR after required checks pass. Do not use administrator bypass to skip this
  workflow. A request to release or push changes does not authorize a direct push to `main`.

- Subjects and PR titles are `<area>: <What the change does>`: the area in lower case (a crate without `flow-`:
  `core`, `js`, `engine`, `bundler`, `cli`, ...; never `base`: a change to `flow-base` names its component in snake
  case, `rich_editor`, `editor`, `input`, `data_table`, ...; one platform: `ios`, `android`, `macos`, `windows`,
  `linux`; `desktop` for macOS, Windows and Linux together, `mobile` for iOS and Android together; `runtime`, a module;
  `tailwind`, `text`, `docs`, `examples`, `gallery`). One area only, never several separated by commas: for a change
  that spans parts, judge it as a whole and name the part it is mostly about (a feature the core adds and the platforms
  carry out is `core`); then an imperative sentence starting with a capital letter, no trailing period, about 72 characters in all. Say what it does for FLOW's users, not which
  files changed. Never conventional prefixes (`fix:`, `feat:`); check `git log` and match it.
- The body explains why (wrapped at 72 columns); hot path changes include their before / after `flow test --trace` numbers.
- One commit / PR does one thing; no unrelated refactors, cleanup or formatting.
- A PR that adds, changes or removes public API (Rust items, JS exports, elements, props, style keys, Tailwind
  utilities, `flow.json` keys, CLI flags, SDK APIs) lists every item under `## Public API` with its signature and one
  line on its purpose; changes to existing items also go under `## Breaking Changes` with `diff` blocks.
- A PR review presents, in order: the PR's purpose (the problem and the scope of the changes), whether the requirement
  and approach are reasonable, then concrete findings, the validation performed and its limits.
- **Scope comes first.** FLOW stays a lightweight GUI framework, not an all-in-one platform. Fixes, performance,
  refinements of existing behavior and options of an existing component that are common in its domain are welcome;
  a new feature an app can build in Rust (its own crate, native components, platform APIs) or with existing APIs,
  that one app needs, or that does not work the same on every platform is not accepted, and one that would need a new
  section or page of the website's documentation opens a new direction, the hardest to accept (`CONTRIBUTING.md`
  "Scope: what FLOW accepts"). A PR adding a new feature without a maintainer's agreement on an issue is flagged before its
  code is reviewed, and its review recommends closing it rather than polishing it.

## CI

CI is not enabled in this repository yet. Run the checks locally before a pull request: `make test`, `cargo check`
for the crates you touched, and `cargo xtask compat` when the compatibility surface changes. When workflows land,
they will run the same checks on pull requests and on `main`, and the releases described in `docs/dev/tooling.md`
("Releases") will move onto them.

## Parallel agents

Subagents and teammates never run `cargo build`, `cargo test`, `cargo clippy`, `cargo xtask` or `flow test` (several
at once overload the machine); at most an occasional `cargo check -p <crate>` for compile errors. They write the
code and its tests and report which tests to run; the main session runs builds and tests itself, one at a time.

## Review and parallel workspaces

For PR reviews and work involving multiple agents, give each agent a Git worktree beside the repository
(`git worktree add ../flow.worktrees/<name>`). Read-only reviews that need no isolated workspace can inspect the checkout or Git objects
directly. Preserve the existing parallel-agent build and test limits. Keep source changes in Git and submit them through
pull requests.
