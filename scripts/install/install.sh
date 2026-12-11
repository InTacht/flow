#!/bin/sh
# Install the flow CLI and its platform runtime. Run once per machine:
#   curl -fsSL https://flow.xqua.dev/install.sh | sh
# Later upgrades are `flow upgrade`, not this script.
#
# Source of truth. The release workflow publishes this file with the archives;
# edit here, never in a published copy.
set -eu

# Where the releases live. The override exists for tests against a local
# fixture; the published releases are the default.
RELEASES="${FLOW_RELEASES_URL:-https://github.com/InTacht/flow/releases}"

os=$(uname -s)
arch=$(uname -m)
case "$os:$arch" in
  Darwin:arm64) host=macos-arm64 ;;
  Darwin:x86_64) host=macos-x86_64 ;;
  Linux:x86_64) host=linux-x86_64 ;;
  Linux:aarch64 | Linux:arm64) host=linux-arm64 ;;
  *)
    echo "no flow build for $os $arch" >&2
    exit 1
    ;;
esac
archive="flow-$host.tar.gz"

# SHA-256 of a file, with whichever tool the machine has.
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$1" | awk '{ print $NF }'
  else
    echo "no SHA-256 tool found (sha256sum, shasum or openssl)" >&2
    return 1
  fi
}

# A pinned version names the release directory; otherwise the latest release
# serves the archive.
if [ -n "${FLOW_VERSION:-}" ]; then
  base="$RELEASES/download/v${FLOW_VERSION#v}"
else
  base="$RELEASES/latest/download"
fi

tmpdir=$(mktemp -d)
trap 'rm -rf "$tmpdir"' EXIT

if ! curl -fsSL -o "$tmpdir/SHA256SUMS" "$base/SHA256SUMS"; then
  curl -fsSL -o "$tmpdir/SHA256SUMS" "$base/$archive.sha256"
fi
curl -fsSL -o "$tmpdir/$archive" "$base/$archive"

expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1 }' "$tmpdir/SHA256SUMS" | head -n 1)
if [ -z "$expected" ] && [ "$(wc -l < "$tmpdir/SHA256SUMS")" -eq 1 ]; then
  expected=$(awk 'NF == 1 { print $1 }' "$tmpdir/SHA256SUMS")
fi
if [ -z "$expected" ]; then
  echo "SHA256SUMS has no checksum for $archive" >&2
  exit 1
fi
actual=$(sha256_of "$tmpdir/$archive")
if [ "$(printf '%s' "$actual" | tr '[:upper:]' '[:lower:]')" != "$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')" ]; then
  echo "checksum mismatch for $archive" >&2
  echo "  expected $expected" >&2
  echo "  got      $actual" >&2
  exit 1
fi

unpack="$tmpdir/unpack"
mkdir -p "$unpack"
tar -xzf "$tmpdir/$archive" -C "$unpack"
if [ ! -d "$unpack/flow/bin" ] || [ ! -d "$unpack/flow/runtime" ]; then
  echo "archive $archive does not contain expected flow/bin and flow/runtime directories" >&2
  exit 1
fi

flow_home="${FLOW_HOME:-$HOME/.flow}"
mkdir -p "$flow_home"
rm -rf "$flow_home/bin" "$flow_home/runtime"
cp -R "$unpack/flow/bin" "$flow_home/bin"
cp -R "$unpack/flow/runtime" "$flow_home/runtime"
chmod +x "$flow_home/bin/flow"
if [ -f "$flow_home/bin/agent" ]; then
  chmod +x "$flow_home/bin/agent"
fi
find "$flow_home/runtime" -maxdepth 3 -type f -exec chmod +x {} \;

dest="${FLOW_INSTALL_DIR:-$HOME/.local/bin}"
mkdir -p "$dest"
ln -sf "$flow_home/bin/flow" "$dest/flow"
if [ -f "$flow_home/bin/agent" ]; then
  ln -sf "$flow_home/bin/agent" "$dest/agent"
fi

echo "installed flow $host to $flow_home (linked at $dest/flow)"
case ":$PATH:" in
  *":$dest:"*) ;;
  *) echo "Add $dest to PATH, then run: flow --help" ;;
esac
