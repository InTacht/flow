# OTA and signed-package trust

Native flow hosts run signed OTA packages with a trial run and rollback. This
note is the contract a host implements; the engine side lives in the root
`crates/` workspace.

## Engine features

These live in the engine (the root `crates/` workspace):

- Signed packages: `flow keygen`, `flow publish` (`.fpkg`), `flow revoke`.
- The trust store: a release key's certificate must chain to a trusted root,
  neither key nor package may be revoked, every file hash is checked, and a
  build older than the highest accepted one is refused (rollback floor).
- The verify/accept split
  on the iOS and Android embedders (`flow_trust_verify_package`,
  `flow_trust_accept_package`, `flow_trust_accepted_build`, JNI and Swift
  equivalents, package info accessors). Any native flow host uses it.

## Host projects

`flow native` host projects (`docs/native-hosts.md`) implement the host side
for iOS and Android: roots ship as `flow-roots.txt` from `flow.json`
`updater.packages.roots`; the host verifies, runs on trial, accepts once
healthy and rolls back; the load order is dev server, then verified package,
then shipped bundle; download and staging are `host.call("flow.updates.*")`.
Cohorts and channels are still open.

## The host contract

### 1. Root key baking

The root public key reaches the app at build time only, never from app code.
`FLOW_TRUST_ROOT_KEY` (base64 Ed25519, as `flow keygen` writes `<name>.pub`)
is written into the iOS Info.plist as `FlowTrustRootKey` and into the
Android manifest as meta-data `<applicationId>.TrustRootKey`. Unset: a
warning, nothing written, and every signed-package path refused while baked
assets and the dev server keep working. Changing the key means a rebuild.

### 2. Trust bridge

- A per-process registry of open trust stores keyed by handle. Open once,
  keep it.
- Default state dir shared by the bridge and the view, so both see the same
  accepted builds (revocations, accepted builds, extracted assets).
- `verify(path)`: every check (signature, certificate, revocation,
  integrity, rollback floor, minimum runtime) and records nothing, so an
  unhealthy package never raises the floor.
- `accept(path)`: re-verifies and records the build under one store lock,
  so it cannot race a revocation update or a swapped file.
- `acceptedBuild(appId)`, `updateRevocations(json)` (must be newer than the
  stored list; re-applying the same list rejects).
- Package info: `appId`, `appName`, `version`, `build`, `minRuntime`,
  `sha256`, `signerKeyId`, `signedAt`, `hasCompatibleBytecode`.
- Coded errors: `ERR_FLOW_RUNTIME_MISSING`, `ERR_FLOW_TRUST_KEY`,
  `ERR_FLOW_TRUST_OPEN`, `ERR_FLOW_TRUST_UNKNOWN`,
  `ERR_FLOW_PACKAGE_REFUSED` (message names the failed check),
  `ERR_FLOW_REVOCATIONS_REFUSED`.
- Capability flag `signedPackages`: false on builds without the runtime.
  Every OTA path gated on it, so newer app code on an older binary never
  asked for a package load.

### 3. View load order

`devServer` (ws dev loop) beats `packagePath` (signed package, re-verified
by the view itself, never trusting the caller's check) beats `assetBundle`
(baked bundle). A refused package reports an error and the running screen
stays. Host assets shadow the packaged starter bundle.

### 4. OTA resolution

The host owns download, install, and rollback of the JS bundle. Rules worth
keeping:

- Layout of an update: `flow/<name>.fpkg` per screen (default `main`)
  plus optional `flow/revocations.json`. Names match
  `^[A-Za-z0-9][A-Za-z0-9._-]*$`, no `..`.
- Fail closed: revoked, tampered, rolled back, or too-new-runtime packages
  never reach the view; the baked bundle runs and the refusal is surfaced.
- A missing package is normal (no flow payload in this update) and falls
  back quietly. A missing revocations file means no revocations; a present
  but invalid one fails verification.
- Resolve once per name per app run; a new run re-resolves.

The host owns the whole OTA lifecycle (download, staging, apply, rollback,
cohorts). Download, atomic swap, and crash rollback are host work.

### 5. Packaging and dev loop

- Engine artifacts: `FlowEngine.xcframework` (+ Dev) from
  `cargo xtask ios-embed --x86-64-simulator`, and `flow.aar` plus
  `flow-dev.aar` (arm64-v8a only, cleartext allowed for the dev server) from
  `cargo xtask android-embed`, both run at the repository root. `make artifacts`
  still builds both into `dist/engine/`.
- `flow init` scaffolds apps and `flow upgrade` upgrades the CLI; no framework
  package is vendored from the registry.
