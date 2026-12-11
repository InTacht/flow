# @intacht/flow-ui

The repository's themed UI layer built over `@intacht/flow` and `@intacht/flow/base`.
It pairs Flow's canonical design tokens (`theme.json`) and surface finishes (`finishes.json`) with accessible, signal-driven controls, overlay looks, chart palettes, and layout primitives.

## Structure

- `theme.json` and `finishes.json`: light/dark color tokens and subtle layered surface finishes (`examples/play` showcase and `examples/starter` quickstart both reference `theme.json`).
- `src/index.ts`: exports the full kit (`src/kit.tsx`), quickstart layout helpers (`field.tsx`, `screen.tsx`, `stack.tsx`), and reusable control looks (`src/look/*`).
- `src/look/`: per-family visual presets (`button`, `choice`, `color`, `disclosure`, `field`, `listbox`, `menu`, `meter`, `nav`, `overlay`, `plot`, `press`, `surface`, `switch`, `tabs`, `tool`, `workspace`).
- `src/sound.ts`, `src/demo.ts`, `src/command.tsx`: subpath modules for sound cues, interactive gallery stages, and command palettes.
- `src/css.ts`: TypeScript CSS custom property serializer for web stylesheets.
