import { expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { TEXT_ENTRY } from "../features/menu/contextGuard";

const css = readFileSync(resolve(__dirname, "theme.css"), "utf8");

/** The rules inside the stylesheet's `@layer base { … }`, as their selector and declarations. */
function baseRules(): { selector: string; body: string }[] {
  const start = css.indexOf("@layer base {");
  expect(start, "theme.css has an @layer base block").toBeGreaterThanOrEqual(0);
  let depth = 0;
  let end = -1;
  for (let i = css.indexOf("{", start); i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) {
      end = i + 1;
      break;
    }
  }
  const block = css.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, "");
  return [...block.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ selector: m[1].replace(/^@layer base\s*/, "").trim(), body: m[2] }));
}

const normal = (s: string) => s.replace(/\s+/g, " ").trim();

/** Whether a declaration body sets `property` to `value`. */
const sets = (body: string, property: string, value: string) =>
  new RegExp(`(^|[;\\s])${property.replace(/[-]/g, "\\-")}\\s*:\\s*${value}\\s*;`).test(body);

/** The value `selector`'s rule in the base layer gives `property`. */
function decl(selector: string, property: string): string | undefined {
  for (const r of baseRules().filter((r) => r.selector === selector)) {
    const m = r.body.match(new RegExp(`(?:^|[;\\s])${property.replace(/[-]/g, "\\-")}\\s*:\\s*([^;]+);`));
    if (m) return m[1].trim();
  }
  return undefined;
}

/** The one base rule that sets `property` to `value`. */
function ruleWith(property: string, value: string) {
  const found = baseRules().filter((r) => sets(r.body, property, value));
  expect(found).toHaveLength(1);
  return found[0];
}

it("the window selects no text", () => {
  expect(decl(":root", "user-select")).toBe("none");
  expect(decl(":root", "-webkit-user-select")).toBe("none");
});

it("text entry, editors and refusals select text", () => {
  const rule = ruleWith("user-select", "text");
  expect(sets(rule.body, "-webkit-user-select", "text")).toBe(true);
  expect(rule.body).not.toMatch(/cursor/);
  const sel = rule.selector;
  for (const part of [TEXT_ENTRY, ".cm-content", '[role="alert"]']) expect(normal(sel)).toContain(normal(part));
});
