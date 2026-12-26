/**
 * Pins the mouse pointer's shapes: no source or stylesheet under `src` sets one but the
 * arrow (or `inherit`), the text entry rule in theme.css's base layer and the dividers'
 * drag shapes; and that base layer gives the arrow to the root and the text shape to text
 * entry only.
 * Comments here spell no utility class name: Tailwind reads this file too.
 */
import { expect, test } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";

const SRC = resolve(__dirname, "..");

/** Every source and stylesheet under `src` that is not a test. */
function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.(tsx?|css)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

/** The cursors that show a divider can be dragged to resize a panel or a column. */
const RESIZE = new Set(["col-resize", "row-resize", "ew-resize", "ns-resize"]);

/** Whether a cursor value found in a file is allowed there; `inBase`: inside theme.css's `@layer base`. */
function allowed(file: string, value: string, inBase: boolean): boolean {
  if (value === "default" || value === "inherit" || RESIZE.has(value)) return true;
  // The text cursor is set by the base rule set only.
  if (value === "text") return inBase;
  // xterm's theme key `cursor` is the colour of the terminal's caret, not a CSS cursor.
  if (value === "cssVar") return file === "features/terminal/XtermHost.tsx";
  return false;
}

test("the app sets no cursor but the arrow, the base rule set's text cursor and the dividers' resize cursors", () => {
  const found: string[] = [];
  for (const path of sources(SRC)) {
    const file = relative(SRC, path).split(sep).join("/");
    const text = readFileSync(path, "utf8");
    const at = (index: number) => `${file}:${text.slice(0, index).split("\n").length}`;
    // Where theme.css's base layer is: the only place the text cursor may be set.
    const base = file === "styles/theme.css" ? baseLayerRange(text) : null;
    const inBase = (index: number) => base !== null && index >= base[0] && index < base[1];
    // A declaration (the property and a colon, in a stylesheet or as an object key) and a
    // utility class (the property's name, a dash and a value). Comments here spell no
    // utility class: Tailwind reads this file too and would emit a rule for one.
    for (const m of text.matchAll(/\bcursor\s*:\s*["']?([\w-]+)/g)) if (!allowed(file, m[1], inBase(m.index))) found.push(`${at(m.index)} cursor: ${m[1]}`);
    for (const m of text.matchAll(/(?<![\w-])cursor-([\w[\]()-]+)/g)) if (!allowed(file, m[1], false)) found.push(`${at(m.index)} cursor-${m[1]}`);
    // A cursor set from script: an assignment to `style.cursor`, or `setProperty` naming it.
    for (const m of text.matchAll(/\.style\.cursor\s*=(?!=)|setProperty\(\s*["']cursor["']/g)) found.push(`${at(m.index)} ${m[0]}`);
  }
  expect(found).toEqual([]);
});

/** Where the stylesheet's `@layer base { … }` starts and ends, braces balanced; null without one. */
function baseLayerRange(css: string): [number, number] | null {
  const start = css.indexOf("@layer base {");
  if (start < 0) return null;
  let depth = 0;
  for (let i = css.indexOf("{", start); i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) return [start, i + 1];
  }
  throw new Error("unbalanced @layer base");
}

/** The rules inside the stylesheet's `@layer base { … }`. */
function baseLayer(css: string): string {
  const range = baseLayerRange(css);
  expect(range, "theme.css has an @layer base block").not.toBeNull();
  return css.slice(range![0], range![1]);
}

/** Each rule of a block as its selector and its declarations. */
const rules = (block: string) =>
  [...block.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ selector: m[1].trim(), body: m[2] }));

test("the base rule set gives the root the arrow and the text cursor only to text entry", () => {
  const base = rules(baseLayer(readFileSync(resolve(__dirname, "theme.css"), "utf8")));
  expect(base.some((r) => r.selector === ":root" && /cursor:\s*default\s*;/.test(r.body))).toBe(true);
  const textRules = base.filter((r) => /cursor:\s*text\s*;/.test(r.body));
  expect(textRules).toHaveLength(1);
  for (const name of ["input", "textarea", "[contenteditable"]) expect(textRules[0].selector).toContain(name);
  // A button and a non-editable part of an editable region keep the arrow, after the text rule.
  const arrow = base.findIndex((r) => r.selector !== ":root" && /cursor:\s*default\s*;/.test(r.body));
  expect(arrow).toBeGreaterThan(base.indexOf(textRules[0]));
  const selectors = base[arrow].selector.split(",").map((s) => s.trim());
  for (const name of ["button", "button *", '[contenteditable="false"]', '[contenteditable="false"] *']) expect(selectors).toContain(name);
});
