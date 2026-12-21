import { expect, test } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const css = readFileSync(resolve(__dirname, "theme.css"), "utf8");

/** The variables a theme block sets. */
function theme(name: "light" | "dark"): Record<string, string> {
  const block = css.match(new RegExp(`:root\\[data-theme="${name}"\\]\\s*\\{([^}]*)\\}`))![1];
  return Object.fromEntries([...block.matchAll(/(--mg-[\w-]+):\s*(#[0-9a-f]{6})\s*;/gi)].map((m) => [m[1], m[2]]));
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

const contrast = (a: string, b: string) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

test("a local-branch label's text (the background colour on its lane's colour) reads at 4.5:1 or more on every lane", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    for (let lane = 0; lane < 8; lane++) {
      expect(contrast(t[`--mg-lane-${lane}`], t["--mg-bg"]), `${name} lane ${lane}`).toBeGreaterThanOrEqual(4.5);
    }
  }
});

test("borders of inputs and panes reach 3:1 against the background and the surface in both themes", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    expect(contrast(t["--mg-border"], t["--mg-bg"]), `${name} on bg`).toBeGreaterThanOrEqual(3);
    expect(contrast(t["--mg-border"], t["--mg-surface"]), `${name} on surface`).toBeGreaterThanOrEqual(3);
  }
});
