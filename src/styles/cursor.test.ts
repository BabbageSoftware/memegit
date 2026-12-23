import { expect, test } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";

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

/** Whether a cursor value found in a file is allowed there. */
function allowed(file: string, value: string): boolean {
  if (value === "default" || value === "inherit" || RESIZE.has(value)) return true;
  // The text cursor is set by the base rule set only.
  if (value === "text") return file === "styles/theme.css";
  // xterm's theme key `cursor` is the colour of the terminal's caret, not a CSS cursor.
  if (value === "cssVar") return file === "features/terminal/XtermHost.tsx";
  return false;
}

test("the app sets no cursor but the arrow, the base rule set's text cursor and the dividers' resize cursors", () => {
  const found: string[] = [];
  for (const path of sources(SRC)) {
    const file = relative(SRC, path);
    const text = readFileSync(path, "utf8");
    const at = (index: number) => `${file}:${text.slice(0, index).split("\n").length}`;
    // A declaration (`cursor: pointer`, `cursor: "pointer"`) and a utility class (`cursor-pointer`).
    for (const m of text.matchAll(/\bcursor\s*:\s*["']?([\w-]+)/g)) if (!allowed(file, m[1])) found.push(`${at(m.index)} cursor: ${m[1]}`);
    for (const m of text.matchAll(/(?<![\w-])cursor-([\w[\]()-]+)/g)) if (!allowed(file, m[1])) found.push(`${at(m.index)} cursor-${m[1]}`);
    // A cursor set from script.
    for (const m of text.matchAll(/\.cursor\s*=|setProperty\(\s*["']cursor["']/g)) found.push(`${at(m.index)} ${m[0]}`);
  }
  expect(found).toEqual([]);
});

/** The rules inside the stylesheet's `@layer base { … }`, braces balanced. */
function baseLayer(css: string): string {
  const start = css.indexOf("@layer base {");
  expect(start, "theme.css has an @layer base block").toBeGreaterThanOrEqual(0);
  let depth = 0;
  for (let i = css.indexOf("{", start); i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) return css.slice(start, i + 1);
  }
  throw new Error("unbalanced @layer base");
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
});
