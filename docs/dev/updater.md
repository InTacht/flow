# App updates

`@intacht/flow/updater` lets a packaged app replace itself. The rules are in `crates/flow-updater` (no network, no UI), the JS face
in `crates/flow-kernel/src/runtime/updater.rs`, and the toolchain's side in `crates/flow-command/src/updater.rs`.

## Flow

1. `flow.json`'s `"updater"` (`github` or `url`, `channels`, `publicKey`) is checked by `flow package`, which adds it with the app's
   id and version to the package's assets as `flow-updater.json`, and leaves `<name>-<version>-<os>-<arch>.<ext>`.
2. `flow update-manifest` writes `latest.json` and `latest.json.sig` for one version's archives; with `--previous`,
   a zstd patch per platform from the previous version (`Asset::deltas`, `flow_updater::delta`).
3. `checkForUpdate` reads the asset, gets the manifest, checks the signature, the id and that the version is newer.
   With `{ channel }` it reads that channel's manifest instead (`Config::channel`); a name the asset does not declare
   rejects before any request.
4. `downloadUpdate` streams the asset into `<data dir>/updates/download-<sha256>.part` (resuming an existing partial
   with HTTP `Range`), checks its size and SHA-256, and renames it to `download-<sha256>`. When `Available::delta`
   offers a patch from the running version it goes first: the installed app written as the patch's reference
   (`delta::base`: entries sorted, no modes, owners or times, so publisher and app write the same bytes) must hash to
   `base`, the patch downloads resumably as `delta-<result>.patch`, and what it makes, a `.tar` of the new app, must
   hash to `result`; any failure logs and downloads the archive.
5. `installAndRestart` unpacks next to the app, checks the new app, swaps it in, then restarts the app as
   `Application.restart()` does (`DesktopCommand::Restart`): this run quits, and the new version starts once it has
   exited (`flow_kernel::restart`). Or `installOnQuit` unpacks and checks it now (`Installation::stage`) and leaves the
   swap (`Staged::finish`) for when the app quits: the desktop runners call `flow_kernel::restart::run_at_exit` once
   their run has ended, before a restart, and the user's next start opens the new version.

HTTP is the platform's `Network`, as `fetch`'s, through `UpdaterHost`, which the engine gives `System`: no second HTTP
or TLS stack, and it works on iOS and Android, where `ureq` is not linked. These requests are not subject to the app's
`capabilities.network`: the app's code cannot choose where they go.

## OTA updates

OTA (over-the-air) updates: a release that only changes the app's TSX reaches installed apps, iOS and Android
included, as a signed package (`docs/dev/signed-packages.md`) instead of a new app; only a change to the runtime
needs a new app build. "OTA" is the docs' name for this; "hot
update" means the dev server's reload on save (`flow run`) and is not used for it.

1. `flow.json` `"updater": { "packages": { "roots": [<root.pub>] } }`: `flow package` writes the roots and the shipped
   bundle's `build` into `flow-updater.json` (`Config::packages`, `Config::build`).
2. `flow update-manifest --package <file.fpkg>` checks the package (its signature, the app's id, the roots) and
   writes `latest.json`'s `"package"`: `version`, `build`, `url`, `sha256`, `size`, `minRuntime`
   (`PackageAsset`). `platforms` may be empty: a release can be a package alone.
3. `checkForPackage` offers it when its build is newer than the running one (the running package's, else
   `Config::build`) and `minRuntime` is at most this runtime (`Config::check_package`).
4. `downloadPackage` writes `<data dir>/<app id>/updates/next-<sha256>.fpkg.part` (resuming an existing partial with
   HTTP `Range`), checks size and SHA-256, verifies it with the roots as the launcher will (`UpdaterHost::verify_package`,
   the engine's `updates::verify_download`: signature, certificate, revocations, app id, build, runtime; nothing
   accepted), then renames it to `next.fpkg`. Transport and HTTP failures keep the part for the next call; a refused
   package (hash, size or verification failure) removes it.
5. The launchers (`flow-{macos,linux,windows,ios}-app`, Android's `AppActivity` through `Native.load`) call
   `flow_engine::updates::launch` / `package_to_run`. A `trying.fpkg` left by the last launch crashed: it is
   deleted. A `next.fpkg` that verifies, is the app's and newer than the shipped build is renamed to
   `trying.fpkg` and runs on trial ([`Bundle::trial`]); else `current.fpkg` runs if it still verifies and is
   newer than the shipped build (a newer app removes it); else the shipped bundle. Every failure there is logged and
   runs the shipped bundle.
6. The engine reports the trial: a fatal error (`AppError::is_fatal`) deletes `trying.fpkg` (the next launch goes
   back); `TRIAL_PERIOD` (10 s) after the first frame, or the engine stopping before (the user quit), it is healthy:
   its build is accepted in the trust store (`updates/trust`) and it becomes `current.fpkg`. A process crash tells
   nothing, so the file stays and the next launch goes back.
7. `restartToPackage` restarts as `Application.restart()` on the desktop; iOS and Android reject with
   `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` and the package runs at the next cold start.

A package runs as the installed app: the shipped app's id (a package of another id is refused), URL schemes,
trusted paths and update configuration (`Bundle::updater_config`: `@intacht/flow/updater` reads the shipped
`flow-updater.json`, never the package's), and its own declared capabilities granted at most what the shipped app
declares (`Policy::granted`). Its assets are its own (extracted to `updates/packages/<id>/<sha256>/assets`; the other
packages' are removed at launch). `runningPackage()` is `Bundle::package`. `shellInfo()` is the installed app
(its shell): the shipped `flow-updater.json`'s `version` and `build` (what `flow package` also wrote as the iOS
`CFBundleShortVersionString` / `CFBundleVersion`), the runtime's crate version, and `UpdaterHost::runs_packages`.

## Decisions

- **The source comes from the package, not the caller.** Otherwise app code, or a plugin, could point the update at
  anything.
- **Channels are names, not URLs.** An app with a beta (or any opt-in) release needs its code to pick a second
  manifest at run time, which the user chooses in its settings. `"channels"` keeps the choice of *where* in the
  package: the code passes a name, `Config::channel` looks it up, and every channel needs HTTPS and `publicKey` as
  `url` does. Only the source changes, so the id, the signature and the newer-version check hold on every channel,
  and leaving one never downgrades. `checkForPackage` reads only the default source.
- **A plugin cannot replace its host.** `Installation::current` needs the executable beside an `app.json` of the id and
  a `flow-updater.json` with the same bytes the module read. A plugin has other assets, and if it had the same bytes it
  would only update from the host's own source.
- **Signing.** `SHA-256` in the manifest does not help if the host is compromised, since the manifest comes from the
  same place. A custom host therefore needs `publicKey`; GitHub may have one. The signature has its own context, so a
  signature over a manifest is not valid as anything else signed by a `flow keygen` key, or the other way around.
- **`releases/latest/download/`, not the GitHub API.** No 60 requests per hour limit, and it skips drafts and
  prereleases. The archives' relative URLs resolve next to it.
- **Swapping.** Linux and macOS rename the whole directory or `.app`, which keeps a user's own name for it. Windows
  cannot rename a directory holding the running executable, but can rename the executable: `swap_entries` swaps entry
  by entry, undoes on failure, and the next check removes what was still in use.
- **Restarting** is `Application.restart()`'s path, the one way a FLOW app starts again: the app quits as the user's
  quit does (storage written, windows closed), and the new version starts only after this process has exited, so the
  two never run side by side. Everything that can refuse the new app (its id, its executable, its signature) is
  checked before the swap; after it the app is the new one, whether or not it starts.
- **Installing on quit** stages now and swaps at exit, rather than doing the whole install at exit: everything that can
  refuse the update (the archive, the id, the executable, `codesign`) refuses while the app can still say so, and
  quitting only renames, so it adds no visible delay. The swap runs in the runner after its run loop returns, not in a
  quit listener, which gets 200 ms while the main thread waits. It runs in the process still holding the old
  executable, as `installAndRestart`'s swap does: on Windows the entries in use are renamed aside and removed by the
  next run. A swap that fails at exit (the app moved meanwhile) leaves the app as it was, is logged, and does not keep
  the app from exiting; nothing is recorded for the next start, whose check offers the update again. Only a quit
  installs: a crash or a kill leaves the stage beside the app (`.flow-updater-staged-<pid>-<name>`), which
  `remove_leftovers` removes at the app's next check. A process stages one update per app, so calling `installOnQuit`
  again replaces it, and `installAndRestart` drops it before installing. A view embedded in another app never quits
  as an app, but has no installation either, so it cannot stage one.
- **macOS** checks the new app with `codesign --verify --deep --strict` and starts it with `open -n`. Whether Gatekeeper
  accepts it is the developer's signing and notarization.
- **No Cargo feature.** `zip`, `tar`, `semver` and `flow-updater` add about 125 KB to a 51 MB Linux runner (`nm -S`), and
  `sha2`, `ed25519-dalek` and `flate2` are linked already. `flow-updater` is not a dependency in WebAssembly, where
  `checkForUpdate` resolves `null`.
- **Rust apps** (`flow.json` `"root"`) have no JS modules: they use `flow-updater` directly and bring their own HTTP.
  After verifying the archive, they call `Installation::install`, then `flow_kernel::element::desktop::restart()` as
  `installAndRestart` does, or `Installation::stage` and, when their app quits, `Staged::finish`.
- **Concurrent calls** are refused while a check, download or install is in progress. Downloads stream into a `.part`
  file keyed to the asset's manifest SHA-256 (`download-<sha256>.part`, `next-<sha256>.fpkg.part`), guarded by a
  `<part>.lock` file lock across processes, and rename it into place only after verification, so an interrupted or
  failing retry cannot truncate a previously verified archive or package. `UpdaterHost::get(url, from, sink)` sends
  `Accept-Encoding: identity` (so byte offsets match the raw asset on every platform HTTP stack) and
  `Range: bytes=<offset>-` when resuming, following redirects hop-by-hop in `UpdaterOverNetwork` so `Range` survives
  cross-origin asset redirects (such as GitHub Releases) and never downgrades from HTTPS to plain HTTP. If the server
  ignores `Range` (`200 OK`), returns `416` or a mismatched `Content-Range`, or the assembled file fails its hash after
  resuming, the updater discards the partial and falls back once to a fresh full download; stale `.part` files for
  earlier hashes are removed when a newer asset starts.
- **Packages run on trial, by file name.** Renaming `next.fpkg` to `trying.fpkg` marks the trial in one step, and
  a download during a trial writes `next.fpkg` without touching the package that runs. Accepting only once healthy
  keeps the rollback floor (`TrustStore::accept_receipt`) at a build that ran.
- **A package is never wider than the app.** Its capabilities are granted at most the shipped app's, its id must be the
  shipped app's, and the update source and roots come from the shipped app, so a package cannot redirect later
  updates.
- **Public records** (`Config`, `Manifest`, `Asset`, `Available`, `Packages`, `PackageAsset`, `AvailablePackage`) are non-exhaustive and implement `Default`, so later
  fields do not require applications to change exhaustive struct literals.

## Unified delivery

Seven targets share one `useUpdater()` object from `@intacht/flow/updater`. Hold the object the
hook returns. Its getters (`status`, `tier`, `progress`, `verification`, `trial`) read the latest
values, and its methods change them.

| Target | Tier | What updates |
| --- | --- | --- |
| iOS | `tier1_ota`, or `store_redirect` | JS and assets in a signed `.fpkg`. A native ABI change sets `status` to `store_required` and `tier` to `store_redirect`. |
| Android | `tier1_ota`, or `play_inapp` | The same package rule. A native ABI change sets `tier` to `play_inapp`. |
| macOS | `tier2_native` | A zstd binary delta, then an atomic swap that keeps `*.prev`. |
| Linux | `tier2_native` | The same swap for an AppImage or the packaged binary. A `.deb` install updates with apt. |
| Windows | `tier2_native` | The same zstd delta and `*.prev` swap. |
| Web | `web` | A generated `sw.js` when `installer.web.pwa` or `updater.web.serviceWorkerAtomicSwap` is set. |
| Terminal | `tier2_native` | The same binary delta, with the previous binary kept until the new one is healthy. |

`checkForUpdates()` records `available` and the tier, or `store_required` after an ABI mismatch.
`downloadAndApply(files?)` applies that update. Tier 1 (`storePolicyStrictJsAssetsOnly`) rejects a
payload whose path is `.so`, `.dylib`, `.dll`, `.exe`, or `.dex` (including `libapp.so.1`) or whose
bytes start with ELF, Mach-O, PE, or DEX magic. `applyOnQuit()` waits for the app to quit.
`openStoreUpdate()` returns the store URL, or the tier token when no URL was configured.
`rollbackNow()` restores `*.prev` and clears `trial`.

The web worker precaches the shell, checks SHA-384 (`sha384-` in `sw.js`), calls `skipWaiting` and
`clients.claim` to swap caches, and after `updater.web.bootGuardSeconds` (default 5) rolls back to
the previous cache generation unless the page posts `flow-booted`.

`flow package --format dmg` stages the `.app`, an `/Applications` symlink, the background from
`installer.desktop.macos.dmg`, and a Finder script, then runs `hdiutil` on macOS. `--format deb`
writes an `ar` archive (`debian-binary`, `control.tar.gz` with `DEBIAN/control`, `data.tar.gz`
with `/usr/bin/<cli>`, the desktop entry, and a hicolor icon) plus an apt `Packages` file when
`installer.desktop.ubuntu.aptRepo.enabled` is set.

`integrateDesktop()` on Linux writes `XDG_DATA_HOME/applications/<id>.desktop`, the hicolor icon,
`~/.local/bin/<cli>`, and an optional `systemd --user` unit. `uninstallDesktop` removes them.
Calling it again rewrites the same files.

## Limits

- iOS and Android only check and report a link (`--link`): stores do not allow replacing the binary, and installing an
  APK needs a permission an SDK must not declare for its hosts. OTA packages of the app's code update there.
- No in-process reload into a downloaded package: it runs from the next start (`restartToPackage` on the desktop).
- Downgrades are refused by the version check; a signed manifest of an older version is therefore harmless.
- `flow#914`: desktop TLS uses the webpki roots, so a custom host on a certificate chain they lack fails to connect.
