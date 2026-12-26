/**
 * The two font stacks of `theme.css`: one for all three systems, no platform code. Each
 * keeps today's macOS families first and in order, so on macOS the first family present
 * is the one it was (`-apple-system` and `ui-monospace` are always there), and adds the
 * Windows and Linux faces before the generic family.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";

const css = readFileSync(resolve(__dirname, "theme.css"), "utf8");

/** The value of custom property `name` in theme.css. */
function stack(name: string): string {
  const m = new RegExp(`${name}:\\s*([^;]+);`).exec(css);
  if (!m) throw new Error(`theme.css: no ${name}`);
  return m[1].trim();
}

/** The families of a stack, in order. */
const families = (value: string) => value.split(",").map((f) => f.trim());

/** The stacks before the port: macOS families, then the generic family. */
const MACOS_UI = ["-apple-system", "BlinkMacSystemFont", '"SF Pro Text"', '"Helvetica Neue"'];
const MACOS_MONO = ["ui-monospace", '"SF Mono"', "Menlo"];

test("the interface's stack: the macOS faces, then Segoe UI, system-ui, Ubuntu, Cantarell, Noto Sans", () => {
  expect(stack("--mg-font-ui")).toBe(
    '-apple-system, BlinkMacSystemFont, "SF Pro Text", "Helvetica Neue", "Segoe UI Variable Text", "Segoe UI", system-ui, Ubuntu, Cantarell, "Noto Sans", sans-serif',
  );
  expect(families(stack("--mg-font-ui")).slice(0, MACOS_UI.length)).toEqual(MACOS_UI);
});

test("the monospace stack: the macOS faces, then Cascadia Mono, Consolas, DejaVu, Liberation, Noto Sans Mono", () => {
  expect(stack("--mg-font-mono")).toBe(
    'ui-monospace, "SF Mono", Menlo, "Cascadia Mono", Consolas, "DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono", monospace',
  );
  expect(families(stack("--mg-font-mono")).slice(0, MACOS_MONO.length)).toEqual(MACOS_MONO);
});
