/**
 * Pins how dividers are drawn: no class string in a source file under `src` pairs the
 * colour meant for the outlines of controls and floating surfaces with a one-sided edge,
 * so a divider between regions or rows takes the line colour.
 */
import { expect, test } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";

const SRC = resolve(__dirname, "..");

/** Every source file under `src` that is not a test. */
function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

/** A one-sided border: a divider between regions or rows, not the outline of a control. */
const ONE_SIDE = /^border-[trblxy](-\d+)?$/;

test("a divider between regions or rows uses the line colour; only outlines of controls and floating surfaces use border", () => {
  const found: string[] = [];
  for (const file of sources(SRC)) {
    const text = readFileSync(file, "utf8");
    for (const m of text.matchAll(/"[^"\n]*"|`[^`]*`|'[^'\n]*'/g)) {
      const classes = m[0].slice(1, -1).split(/\s+/);
      if (classes.includes("border-border") && classes.some((c) => ONE_SIDE.test(c))) {
        const line = text.slice(0, m.index).split("\n").length;
        found.push(`${relative(SRC, file)}:${line}`);
      }
    }
  }
  expect(found).toEqual([]);
});
