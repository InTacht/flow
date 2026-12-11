# flow.xqua.dev

The static homepage of the flow framework. It lives in this repository, next
to the framework source, the docs content and the theme source.

## Shape

- `public/index.html`, `public/404.html`, `public/site.css`: the site source.
  No framework, no client bundle, one inline script block.
- `theme.css`: the framework theme, generated from `packages/ui/theme.json`
  and committed. `build.sh` copies it into `dist/`,
  and the page links it before `site.css`, so the brand accent comes from the
  framework theme. The site layer sets dark surfaces around it. The page is
  always dark while `--primary` follows the OS scheme, so `site.css` keeps the
  theme's hue and chroma and floors the lightness (`--acc`); browsers without
  relative color syntax get a fixed blue fallback.
- `dist/`: build output, served by Cloudflare Workers static assets.
- `wrangler.jsonc`: Worker `flow-web`, assets from `./dist`, 404 page.

## Build

```sh
./build.sh              # stage dist/
./build.sh --dry-run    # print the plan only
```

The theme is `website/theme.css`; regenerate it from `packages/ui/theme.json`
when the source changes.

The build also copies `scripts/install/install.sh` and `install.ps1` into
`dist/` so they are served at `flow.xqua.dev/install.sh` and
`flow.xqua.dev/install.ps1` (matching the files published with GitHub releases).

## Commands

```sh
npm install        # wrangler only
npm run dev        # build, then preview http://127.0.0.1:8792
npm run check      # build, then wrangler deploy --dry-run
npm run deploy     # build, then deploy Worker flow-web
```

The app has no workspace dependencies and no framework. npm exists only to
run wrangler. Fonts are Geist and Geist Mono from Google Fonts; there are no
other external requests.

## Content rules

Copy comes from the flow tree only. No measured performance claims appear on
the page: the platform count, the install commands and the absence of a
Node.js toolchain are the headline facts. Docs, gallery, playground and the
element reference are honest "soon" labels until those pages exist.
