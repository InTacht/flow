// CSS variable export for web pages consuming the same tokens and surface finishes.
const prefix = "--flow-ui-";
const references = (value: string) => value.replace(/var\(\s*--([\w-]+)/g, `var(${prefix}$1`);
const kebab = (name: string) => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);

export interface CssThemeInput {
  cssVars: {
    theme?: Record<string, string>;
    light?: Record<string, string>;
    dark?: Record<string, string>;
  };
}

export type CssFinishesInput = {
  light: Record<string, Record<string, string | undefined>>;
  dark: Record<string, Record<string, string | undefined>>;
};

/** CSS variables for the canonical palette and surface finishes. */
export function flowUiCss(theme: CssThemeInput, finishes: CssFinishesInput): string {
  const surfaces = Object.keys(finishes.dark);
  const properties = Object.fromEntries(
    surfaces.map((surface) => [
      surface,
      [...new Set([...Object.keys(finishes.dark[surface]), ...Object.keys(finishes.light[surface])])],
    ]),
  );
  return ([
    [":root", "dark"],
    ["html.light", "light"],
  ] as const)
    .map(([selector, mode]) => {
      const vars = { ...theme.cssVars.theme, ...theme.cssVars[mode] };
      const declarations = Object.entries(vars).map(
        ([name, value]) => `${prefix}${name}: ${references(value)};`,
      );
      for (const surface of surfaces) {
        for (const property of properties[surface]) {
          const value = finishes[mode][surface][property];
          declarations.push(
            `${prefix}finish-${surface}-${kebab(property)}: ${value ? references(value) : "initial"};`,
          );
        }
      }
      return `${selector} {\n  ${declarations.join("\n  ")}\n}`;
    })
    .join("\n");
}
