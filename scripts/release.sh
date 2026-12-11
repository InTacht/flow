#!/usr/bin/env bash
# Maintainer release script. The Makefile is the interface.
#
#   ./scripts/release.sh version
#   ./scripts/release.sh bump          # BUMP=patch|minor|major|x.y.z
#   ./scripts/release.sh tag
#   ./scripts/release.sh artifacts     # engine embed binaries into dist/engine
#   ./scripts/release.sh cli           # build CLI binaries and checksums into dist/release
#   ./scripts/release.sh release       # bump, tag and build the CLI archives
#
# This repo builds and checksums into dist/ and stops. Publishing is the
# release workflow's job: it builds the same archives, writes SHA256SUMS and
# creates the GitHub Release. No hosting credentials are in this repo.
#
# DRY_RUN=1 release prints the plan and does not edit, commit, build, or tag.
# The published binary is `flow` from crates/flow-command.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

MODE=${1:-release}
BUMP=${BUMP:-patch}
DIST="$ROOT/dist/release"
CARGO_TOML="$ROOT/Cargo.toml"
ENGINE_OUT="$ROOT/dist/engine"

die() { echo "error: $*" >&2; exit 1; }

current_version() {
  python3 - "$CARGO_TOML" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
match = re.search(r'(?m)^version = "([^"]+)"', text)
if not match:
    raise SystemExit("no version in Cargo.toml")
print(match.group(1))
PY
}

compute_version() {
  python3 - "$1" "$2" <<'PY'
import os, re, sys
cur, kind = sys.argv[1], sys.argv[2]
def refuse_major(new_major, old_major):
    if new_major > old_major and os.environ.get("ALLOW_MAJOR") != "1":
        raise SystemExit("major stays 0. Use BUMP=patch or BUMP=minor. Set ALLOW_MAJOR=1 only when you mean to ship 1.0.0.")
if re.fullmatch(r"\d+\.\d+\.\d+", kind):
    refuse_major(int(kind.split(".")[0]), int(cur.split(".")[0]))
    print(kind)
    raise SystemExit
if kind not in ("patch", "minor", "major"):
    raise SystemExit(f"BUMP must be patch, minor, major, or x.y.z, not {kind}")
if kind == "major":
    refuse_major(int(cur.split(".")[0]) + 1, int(cur.split(".")[0]))
major, minor, patch = (int(part) for part in cur.split("."))
if kind == "patch":
    patch += 1
elif kind == "minor":
    minor += 1
    patch = 0
else:
    major += 1
    minor = 0
    patch = 0
print(f"{major}.{minor}.{patch}")
PY
}

write_version() {
  local ver=$1
  python3 - "$CARGO_TOML" "$ver" <<'PY'
import re, sys
cargo, ver = sys.argv[1:]
text = open(cargo, encoding="utf-8").read()
text, n = re.subn(r'(?m)^version = "[^"]+"', f'version = "{ver}"', text, count=1)
if n != 1:
    raise SystemExit("could not update Cargo.toml version")
open(cargo, "w", encoding="utf-8").write(text)
PY
}

require_macos() {
  [[ "$(uname -s)" == Darwin ]] || die "engine artifacts and CLI cross-builds run on macOS (Xcode + Android SDK)"
}

require_clean() {
  local dirty
  dirty=$(git status --porcelain)
  if [[ -n "$dirty" ]]; then
    die "working tree is not clean. Commit or stash before releasing:\n$dirty"
  fi
}

tag_taken() {
  git rev-parse -q --verify "refs/tags/v$1" >/dev/null
}

# Every release CLI, built on this Mac. Apple targets use the macOS SDK.
# Linux and Windows use zig as the linker (cargo-zigbuild). Windows here is
# the GNU target, so a local build needs no Visual Studio; the published
# Windows archive is the MSVC build from the release workflow.
CLI_TRIPLES=(
  aarch64-apple-darwin
  x86_64-apple-darwin
  x86_64-unknown-linux-gnu
  aarch64-unknown-linux-gnu
  x86_64-pc-windows-gnu
)

ensure_cross() {
  local triple
  for triple in "${CLI_TRIPLES[@]}"; do
    rustup target add "$triple"
  done
  # Official zig binary. Homebrew's zig formula pulls a multi-gigabyte LLVM.
  # 0.14 understands rustc's --fix-cortex-a53-843419. 0.13 does not.
  local zig_version=0.14.1
  local zig_arch
  case "$(uname -m)" in
    arm64) zig_arch=aarch64 ;;
    x86_64) zig_arch=x86_64 ;;
    *) die "no zig build for $(uname -m)" ;;
  esac
  local zig_name="zig-${zig_arch}-macos-${zig_version}"
  local zig_dir="$ROOT/.tools/$zig_name"
  if [[ ! -x "$zig_dir/zig" ]]; then
    mkdir -p "$ROOT/.tools"
    curl -fL --retry 3 -o "$ROOT/.tools/zig.tar.xz" \
      "https://ziglang.org/download/${zig_version}/${zig_name}.tar.xz"
    tar -xJf "$ROOT/.tools/zig.tar.xz" -C "$ROOT/.tools"
    rm -f "$ROOT/.tools/zig.tar.xz"
  fi
  export PATH="$zig_dir:$PATH"
  # 0.24 drops rustc's --fix-cortex-a53-843419, which Zig still rejects.
  if ! cargo zigbuild --version 2>/dev/null | grep -q 'cargo-zigbuild 0.24.0'; then
    cargo install cargo-zigbuild --version 0.24.0 --locked --force
  fi
}

# Build one CLI triple into $DIST. Default features stay on: the shipped
# `flow` is the engine command line itself.
build_cli() {
  local triple=$1
  rustup target add "$triple"
  if [[ "$triple" == *linux* || "$triple" == *windows* ]]; then
    env -u CARGO_TARGET_DIR cargo zigbuild --release -p flow-command --target "$triple"
  else
    env -u CARGO_TARGET_DIR cargo build --release -p flow-command --target "$triple"
  fi
  local built="$ROOT/target/$triple/release"
  local stage="$DIST/cli-root/$triple"
  rm -rf "$stage"
  mkdir -p "$stage"
  if [[ -f "$built/flow.exe" ]]; then
    cp "$built/flow.exe" "$stage/"
    [[ -f "$built/agent.exe" ]] && cp "$built/agent.exe" "$stage/"
  else
    cp "$built/flow" "$stage/flow"
    [[ -f "$built/agent" ]] && cp "$built/agent" "$stage/agent"
  fi
  local archive="$DIST/flow-$triple.tar.gz"
  local names=()
  local name
  for name in flow flow.exe agent agent.exe; do
    [[ -f "$stage/$name" ]] && names+=("$name")
  done
  tar -C "$stage" -czf "$archive" "${names[@]}"
  echo "built CLI $triple"
}

# Build every CLI triple into dist/release with sha256 checksums.
build_cli_release() {
  rm -rf "$DIST"
  mkdir -p "$DIST"
  ensure_cross
  local triple
  for triple in "${CLI_TRIPLES[@]}"; do
    build_cli "$triple"
  done
  write_sums
  stage_install
}

# The checksums of every archive in dist/release, in the format the release
# workflow writes: the SHA-256 of each file, then its bare name (no `./`).
# GNU coreutils on Linux, `shasum` on macOS.
sums_line() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1"
  else
    shasum -a 256 "$1"
  fi
}

write_sums() {
  (
    cd "$DIST" || exit 1
    for archive in *.tar.gz; do
      sums_line "$archive"
    done >SHA256SUMS
  )
  echo "wrote dist/release/SHA256SUMS"
}

# Install scripts are source-of-truth in scripts/install. The release
# workflow publishes them with the archives; they are never edited there.
stage_install() {
  local out="$DIST/install"
  mkdir -p "$out"
  cp "$ROOT/scripts/install/install.sh" "$ROOT/scripts/install/install.ps1" "$out/"
  echo "staged installers in dist/release/install"
}

# Engine embed artifacts for native hosts, built in this checkout:
# FlowEngine.xcframework (+ FlowEngineDev) for iOS and flow.aar (+ flow-dev.aar,
# cleartext allowed for the dev server) for Android, arm64-v8a only. Staged in
# dist/engine for local host work. No release uploads them yet; that waits for
# flow's own native host templates.
stage_engine() {
  require_macos
  echo "building the engine (this is the slow step)"
  (
    cd "$ROOT"
    env -u CARGO_TARGET_DIR cargo xtask android-embed --abi arm64-v8a
    env -u CARGO_TARGET_DIR cargo xtask ios-embed --x86-64-simulator
  )
  local ios="$ROOT/dist/flow/embed/ios"
  local android="$ROOT/dist/flow/embed/android"
  local out="$ENGINE_OUT"
  [[ -d "$ios/FlowEngine.xcframework" ]] || die "ios-embed did not produce FlowEngine.xcframework"
  [[ -f "$android/flow.aar" ]] || die "android-embed did not produce flow.aar"
  mkdir -p "$out/ios" "$out/android"
  rm -rf "$out/ios/FlowEngine.xcframework" "$out/ios/FlowEngineDev.xcframework"
  cp -R "$ios/FlowEngine.xcframework" "$out/ios/"
  if [[ -d "$ios/FlowEngineDev.xcframework" ]]; then
    cp -R "$ios/FlowEngineDev.xcframework" "$out/ios/"
  fi
  cp "$android/flow.aar" "$out/android/flow.aar"
  if [[ -f "$android/flow-dev.aar" ]]; then
    cp "$android/flow-dev.aar" "$out/android/flow-dev.aar"
  fi
  echo "staged engine artifacts in dist/engine"
}

case "$MODE" in
  version)
    current_version
    ;;
  bump)
    ver=$(compute_version "$(current_version)" "$BUMP")
    write_version "$ver"
    echo "version is now $ver (not committed)"
    ;;
  tag)
    ver=$(current_version)
    if tag_taken "$ver"; then
      die "tag v$ver already exists"
    fi
    others=$(git status --porcelain | grep -v -e ' Cargo.toml$' || true)
    if [[ -n "$others" ]]; then
      die "refusing to tag with unrelated changes:\n$others"
    fi
    git add "$CARGO_TOML"
    git commit -m "$(cat <<EOF
release: v$ver

EOF
)"
    git tag -a "v$ver" -m "v$ver"
    echo "tagged v$ver"
    ;;
  artifacts)
    stage_engine
    ;;
  cli)
    # Rebuild every CLI binary for the current version, with checksums.
    # Does not bump, tag, rebuild the engine, or upload.
    require_macos
    build_cli_release
    echo "staged CLI binaries (not uploaded). The release workflow publishes them."
    ;;
  release)
    cur=$(current_version)
    ver=$(compute_version "$cur" "$BUMP")
    if tag_taken "$ver"; then
      die "tag v$ver already exists"
    fi
    if [[ -n "${DRY_RUN:-}" ]]; then
      echo "dry run: would release v$ver (from $cur, bump $BUMP)"
      echo "dry run: commit the version bump and tag v$ver locally (no push)"
      echo "dry run: build ${#CLI_TRIPLES[@]} CLI triples with sha256 checksums into dist/release"
      echo "dry run: stage installers in dist/release/install"
      echo "dry run: stop. Nothing is uploaded from this repo."
      echo "dry run: push the tag; the release workflow publishes the archives"
      exit 0
    fi
    require_macos
    require_clean
    write_version "$ver"
    git add "$CARGO_TOML"
    git commit -m "$(cat <<EOF
release: v$ver

EOF
)"
    git tag -a "v$ver" -m "v$ver"

    build_cli_release

    echo "released v$ver locally: tag v$ver, artifacts in dist/release"
    echo "next: push the tag; the release workflow publishes the archives"
    ;;
  *)
    die "unknown mode $MODE (version, bump, tag, artifacts, cli, release)"
    ;;
esac
