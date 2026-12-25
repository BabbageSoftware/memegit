/**
 * Pins theme.css's colours and sizes, among them: the contrast each colour reaches on the
 * colours it sits on, in both themes (4.5:1 for text, 3:1 for the outlines of inputs,
 * panes and controls); the root's 16 px and the type scale's 13 px for the UI; and the
 * selection as a neutral tint.
 */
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

test("both themes define the raised and line colours", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    expect(t["--mg-raised"], `${name} raised`).toBeDefined();
    expect(t["--mg-line"], `${name} line`).toBeDefined();
  }
});

test("outlines of controls reach 3:1 against the raised colour in both themes", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    expect(contrast(t["--mg-border"], t["--mg-raised"]), `${name} on raised`).toBeGreaterThanOrEqual(3);
  }
});

test("text, secondary text and the accent read at 4.5:1 or more on the background, the surface and the raised colour", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    for (const fg of ["--mg-fg", "--mg-fg-muted", "--mg-accent"]) {
      for (const bg of ["--mg-bg", "--mg-surface", "--mg-raised"]) {
        expect(contrast(t[fg], t[bg]), `${name} ${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  }
});

test("text on the filled buttons (the background colour on the accent and on lane 6) reads at 4.5:1 or more", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    expect(contrast(t["--mg-bg"], t["--mg-accent"]), `${name} on accent`).toBeGreaterThanOrEqual(4.5);
    expect(contrast(t["--mg-bg"], t["--mg-lane-6"]), `${name} on lane 6`).toBeGreaterThanOrEqual(4.5);
  }
});

test("the background is the cool slate of each theme", () => {
  expect(theme("dark")["--mg-bg"]).toBe("#1b1e25");
  expect(theme("light")["--mg-bg"]).toBe("#f7f8fa");
});

test("the root keeps the browser's 16 px, so Tailwind's rem sizes keep their pixels", () => {
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const m of rules.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = m[1].split(",").map((s) => s.trim());
    if (selectors.some((s) => s === "html" || s === ":root")) {
      expect(m[2], `${m[1].trim()} sets a font size`).not.toMatch(/font-size/);
    }
  }
});

test("the UI's 13 px comes from the type scale: text-sm is 13 px on a 20 px line", () => {
  expect(css).toMatch(/--text-sm:\s*0\.8125rem\s*;/);
  expect(css).toMatch(/--text-sm--line-height:\s*calc\(1\.25 \/ 0\.8125\)\s*;/);
  expect(css).toMatch(/body\s*\{[^}]*font-size:\s*0\.8125rem\s*;/);
});

/** The `--mg-selection` of a theme: an 8-digit colour with its alpha. */
function selection(name: "light" | "dark"): { rgb: [number, number, number]; alpha: number } {
  const block = css.match(new RegExp(`:root\\[data-theme="${name}"\\]\\s*\\{([^}]*)\\}`))![1];
  const hex = block.match(/--mg-selection:\s*#([0-9a-f]{8})\s*;/i)![1];
  const byte = (i: number) => parseInt(hex.slice(i, i + 2), 16);
  return { rgb: [byte(0), byte(2), byte(4)], alpha: byte(6) / 255 };
}

/** The selection painted over the background, as a selected row shows it. */
function selectedRow(name: "light" | "dark"): string {
  const { rgb, alpha } = selection(name);
  const under = theme(name)["--mg-bg"];
  return (
    "#" +
    rgb
      .map((c, i) => {
        const b = parseInt(under.slice(1 + i * 2, 3 + i * 2), 16);
        return Math.round(c * alpha + b * (1 - alpha))
          .toString(16)
          .padStart(2, "0");
      })
      .join("")
  );
}

test("the kind letters (ok, danger and warn: lanes 6, 5 and 2) read at 4.5:1 or more on the surface and the raised colour", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    for (const [kind, lane] of [["ok", 6], ["danger", 5], ["warn", 2]] as const) {
      for (const bg of ["--mg-surface", "--mg-raised"]) {
        expect(contrast(t[`--mg-lane-${lane}`], t[bg]), `${name} ${kind} on ${bg}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  }
});

test("text, secondary text and the accent read at 4.5:1 or more on a selected row (the selection over the background)", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    const row = selectedRow(name);
    for (const fg of ["--mg-fg", "--mg-fg-muted", "--mg-accent"]) {
      expect(contrast(t[fg], row), `${name} ${fg} on a selected row ${row}`).toBeGreaterThanOrEqual(4.5);
    }
  }
});

test("the selection is the text colour at low opacity, a neutral tint", () => {
  for (const name of ["light", "dark"] as const) {
    const t = theme(name);
    const { rgb, alpha } = selection(name);
    expect("#" + rgb.map((c) => c.toString(16).padStart(2, "0")).join(""), name).toBe(t["--mg-fg"]);
    expect(alpha, name).toBeLessThan(0.15);
  }
});
