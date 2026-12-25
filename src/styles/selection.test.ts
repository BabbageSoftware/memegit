/**
 * Pins where text can be selected, from theme.css's base layer and the sources under
 * `src`: the window selects none; text entry and editors do; and each alert but the notice
 * card carries its own mark that allows it.
 */
import { expect, it } from "vitest";
import { readdirSync, readFileSync } from "node:fs";
import { resolve, sep } from "node:path";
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

it("text entry and editors select text; a refusal by its own mark, not by being an alert", () => {
  const rule = ruleWith("user-select", "text");
  expect(sets(rule.body, "-webkit-user-select", "text")).toBe(true);
  expect(rule.body).not.toMatch(/cursor/);
  const sel = rule.selector;
  for (const part of [TEXT_ENTRY, ".cm-content"]) expect(normal(sel)).toContain(normal(part));
  // A live error notice is an alert: its title and buttons select nothing.
  expect(sel).not.toMatch(/alert/);
});

/**
 * Every opening tag in the interface's sources that can be an alert (`role="alert"`, or a
 * `role={…}` naming `"alert"`), with its file. Read from the sources, as rendering every
 * dialog in its failed state is not practical; a tag is read from its `<` to the `>` that
 * closes it outside braces and quotes.
 */
function alertTags(): { file: string; tag: string }[] {
  const root = resolve(__dirname, "..");
  const files = (readdirSync(root, { recursive: true }) as string[]).filter((f) => f.endsWith(".tsx") && !/\.test\.tsx$/.test(f));
  const found: { file: string; tag: string }[] = [];
  for (const file of files) {
    const src = readFileSync(resolve(root, file), "utf8");
    for (const m of src.matchAll(/role=(?:"alert"|\{[^}]*"alert")/g)) {
      const start = src.lastIndexOf("<", m.index);
      let depth = 0;
      let quote: string | null = null;
      let end = start + 1;
      for (; end < src.length; end++) {
        const c = src[end];
        if (quote) {
          if (c === quote) quote = null;
        } else if (c === '"' || c === "'" || c === "`") quote = c;
        else if (c === "{") depth++;
        else if (c === "}") depth--;
        else if (c === ">" && depth === 0) break;
      }
      found.push({ file: file.split(sep).join("/"), tag: src.slice(start, end + 1) });
    }
  }
  return found;
}

it("every alert but the notice card carries `select-text` itself", () => {
  const tags = alertTags();
  // The card's root is the alert; its message and Git's output carry their own mark (`notify/Card.tsx`).
  expect(tags.filter((t) => t.file === "features/notify/Card.tsx")).toHaveLength(1);
  const others = tags.filter((t) => t.file !== "features/notify/Card.tsx");
  expect(others.length).toBeGreaterThan(0);
  for (const t of others) expect(t.tag, t.file).toMatch(/className=[^>]*\bselect-text\b/);
});
