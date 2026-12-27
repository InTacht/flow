#!/bin/sh
# Build the flow.xqua.dev static site from the page in public/ and the flow theme.
#
#   ./build.sh                       # write dist/
#   ./build.sh --dry-run             # print the plan only
#
# The brand accent comes from the theme this repo keeps next to the page:
# theme.css, generated from packages/ui/theme.json. The page
# itself is static HTML, CSS and one script block.
set -eu

ROOT=$(cd "$(dirname "$0")" && pwd)
PUBLIC=$ROOT/public
OUT=$ROOT/dist
THEME=$ROOT/theme.css
DRY_RUN=0

case "${1:-}" in
  "") ;;
  --dry-run) DRY_RUN=1 ;;
  *) echo "usage: $0 [--dry-run]" >&2; exit 2 ;;
esac

echo "plan: flow.xqua.dev"
echo "  page in:    $PUBLIC/index.html, $PUBLIC/404.html, $PUBLIC/site.css, $PUBLIC/llms.txt"
echo "  theme in:   $THEME"
echo "  out:        $OUT"
echo "  deploy:     npx wrangler deploy"

if [ "$DRY_RUN" = 1 ]; then
  echo "dry run: nothing written, nothing deployed"
  exit 0
fi

for f in index.html 404.html site.css llms.txt; do
  if [ ! -f "$PUBLIC/$f" ]; then
    echo "error: missing $PUBLIC/$f" >&2
    exit 1
  fi
done

if [ ! -f "$THEME" ]; then
  echo "error: missing theme at $THEME" >&2
  echo "generate theme.css from packages/ui/theme.json" >&2
  exit 1
fi

rm -rf "$OUT"
mkdir -p "$OUT"
cp -R "$PUBLIC"/. "$OUT"/
cp "$THEME" "$OUT/theme.css"
# The page names the engine's version as @FLOW_VERSION@: the workspace's own.
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/../Cargo.toml" | head -n 1)
if [ -z "$VERSION" ]; then
  echo "error: no version in Cargo.toml" >&2
  exit 1
fi
sed "s/@FLOW_VERSION@/$VERSION/g" "$PUBLIC/index.html" > "$OUT/index.html"
# The install scripts the page points at. They live in scripts/install; the
# page links the copies the release publishes, this one is the same file.
cp "$ROOT/../scripts/install/install.sh" "$OUT/install.sh"
cp "$ROOT/../scripts/install/install.ps1" "$OUT/install.ps1"

echo "built flow.xqua.dev in $OUT"
