# Native hosts (iOS and Android)

A FLOW app can ship as an Xcode project and a Gradle project of its own.
Use them when the app needs what only a native project gives: an SDK from
CocoaPods, Swift Package Manager or Maven (payments, analytics, push
providers), native code of your own, or full control of the Info.plist and
the Android manifest.

Apps that need none of that can keep using `flow package --target ios|android`
and `flow run --target ios|android`, which build the app without Xcode
projects or Gradle.

## Create

```sh
flow init my-app --native          # a new app with ios/ and android/
flow native add                    # add them to the app in this directory
flow native add --platform android # only one
```

`flow.json` needs an `id` both platforms take (`com.example.app`: two or more
dot-separated parts, each a letter then letters, digits or `_`). The name, id,
version, build and `schemes` go into the projects. After that the projects
are the app's own: edit them freely. `flow native add` never writes over
them unless you pass `--force`.

TSX apps only. An app with Rust crates of its own (`"rust"`, `"root"`) needs
hosts built with those crates, which `flow package` makes.

## Build and run

```sh
flow native build android --run    # debug APK on the device or emulator adb sees
flow native build ios --run        # debug app on the booted simulator
flow native build android --release
flow native build ios --release    # device build, signed with FLOW_IOS_TEAM
```

Each build:

1. copies the engine in: `FlowEngine.xcframework` to `ios/Frameworks/`
   (`FlowEngineDev` for Debug), `flow.aar` and `flow-dev.aar` to
   `android/app/libs/`. They come from `FLOW_EMBED_DIR`, else from the engine's
   embed build in this checkout (`dist/flow/embed`, built with
   `cargo xtask ios-embed` / `android-embed` the first time), else from
   `dist/engine` (`make artifacts`). `--rebuild-engine` builds them again;
2. bundles the app (`flow build`) into `ios/flow/` or
   `android/app/src/main/assets/flow/`;
3. writes `flow-roots.txt` beside it: the root keys signed updates must chain
   to (`flow.json` `updater.packages.roots`);
4. runs `xcodebuild` or `gradlew` with the version and build of `flow.json`.

The engine libraries, the bundle and `flow-roots.txt` are generated; the
projects' `.gitignore` keeps them out of git.

Android: Android 8.0 (API 26) and later, target API 35. Release signing reads
`flow.storeFile`, `flow.storePassword`, `flow.keyAlias` and `flow.keyPassword`
from `~/.gradle/gradle.properties` (never from the repo). iOS: iOS 15 and later.
Device builds sign automatically with the team in `FLOW_IOS_TEAM`.

### Hot reload

```sh
flow dev my-app --server-only      # in one terminal
flow native build android --dev --run
flow native build ios --dev --run
```

A `--dev` debug build loads from `ws://127.0.0.1:8790/ws` (on Android over
`adb reverse`, which `--run` sets up) and reloads on every change. Without
`--dev` a debug build runs the bundled app.

## What the hosts run

`MainActivity` (Android) and `FlowViewController` (iOS) show the app full
screen with the engine's embedding API (`FlowView`, `FlowAppView`), and pick
what runs in this order:

1. a `--dev` debug build: the dev server;
2. a signed package the app downloaded (below), when it verifies;
3. the bundle the app ships with.

They hand links (`schemes`, Universal Links, App Links) and notification taps
to the app, and forward the back button and the status bar. Register native
components and host handlers in `onCreate` / `viewDidLoad`, before the app
loads.

## Over-the-air updates

The hosts run newer signed packages of the app's code (`flow publish`,
`.fpkg`) without a store release. A package must chain to a root in
`flow-roots.txt`, be for the app's own id, not be revoked, and not be older than
a build accepted before. No roots: updates are off and the app runs only what
it ships with.

The app drives them from TSX with `host.call`:

```ts
import { host } from "@intacht/flow";

await host.call("flow.updates.download", { url: "https://cdn.example.com/app-42.fpkg" });
// => { version, build }; it runs from the next launch
const status = await host.call("flow.updates.status");
// => { enabled, running: "bundle" | "package", version, build, pending }
await host.call("flow.updates.revocations", { json }); // a list from `flow revoke`
```

A download is verified before it is kept. At the next launch it runs on trial
(`trying.fpkg`). After 10 seconds without a fatal error it is accepted:
from then on older builds are refused, and it becomes `current.fpkg`. A
fatal error during the trial goes back to the shipped bundle at once, and a
crash during the trial goes back at the next launch. Every package is
verified again at every launch.

Errors the calls reject with start with a code: `ERR_FLOW_UPDATES_OFF`,
`ERR_FLOW_UPDATE_URL`, `ERR_FLOW_PACKAGE_REFUSED`,
`ERR_FLOW_REVOCATIONS_REFUSED`.

State lives in the app's own storage: `files/flow-host/` on Android,
`Application Support/flow-host/` on iOS (`updates/` and `trust/`).

## Not here yet

- Cohort rollout and update channels. The app decides which URL to download.
- An app icon and launch screen from `flow.json`: set them in the projects.
- Universal Links and App Links: add the associated domains entitlement and
  the Android intent filter with `autoVerify` in the projects.
- The engine's embed libraries are not published as release assets yet, so
  builds need this checkout or `FLOW_EMBED_DIR`.
