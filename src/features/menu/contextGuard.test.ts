/**
 * Tests of the window's right-button guard (`contextGuard.ts`): where the system's menu is
 * kept, what is cancelled, Control-click series, and that `TEXT_ENTRY` matches the text
 * cursor rule in `styles/theme.css`.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, beforeEach, expect, test } from "vitest";
import { installContextGuard, isTextEntry, TEXT_ENTRY } from "./contextGuard";
import { setOsForTests } from "../../platform";

let stop: () => void = () => {};
beforeEach(() => {
  stop = installContextGuard();
});
afterEach(() => {
  stop();
  document.body.replaceChildren();
});

/** Puts `html` in the page and returns its first element. */
function place(html: string): HTMLElement {
  const box = document.createElement("div");
  box.innerHTML = html;
  document.body.append(box);
  return box.firstElementChild as HTMLElement;
}

/** Fires a cancelable event of `type` at `el`; true when its default was cancelled. */
function prevented(el: Element, type: string, init: MouseEventInit = {}): boolean {
  const e = new MouseEvent(type, { bubbles: true, cancelable: true, ...init });
  el.dispatchEvent(e);
  return e.defaultPrevented;
}

test("the browser's menu is cancelled on a plain element, a button, the graph's scroller and the diff", () => {
  for (const html of [
    "<div>plain</div>",
    "<button>Stage</button>",
    '<div role="application" tabindex="0" aria-label="Commit graph"></div>',
    // The diff: a read-only CodeMirror view, contenteditable only so its text can be selected.
    '<div class="cm-editor"><div class="cm-content" contenteditable="true" aria-readonly="true"><div class="cm-line"><span>text</span></div></div></div>',
    '<span contenteditable="false">widget</span>',
  ]) {
    const el = place(html);
    const deepest = el.querySelector("span") ?? el;
    expect(prevented(deepest, "contextmenu"), html).toBe(true);
  }
});

test("text entry keeps the system's edit menu: text inputs, a textarea, an editable contenteditable and what is inside it", () => {
  for (const html of [
    "<input>",
    '<input type="text">',
    '<input type="search">',
    '<input type="password">',
    "<textarea></textarea>",
    '<div contenteditable="true"><div class="cm-line"><span>text</span></div></div>',
    '<div contenteditable=""></div>',
  ]) {
    const el = place(html);
    const deepest = el.querySelector("span") ?? el;
    expect(prevented(deepest, "contextmenu"), html).toBe(false);
  }
});

test("a checkbox, a button inside text entry and a non-editable widget in an editor are not text entry", () => {
  expect(prevented(place('<input type="checkbox">'), "contextmenu")).toBe(true);
  const editor = place('<div contenteditable="true"><button>Accept</button><span contenteditable="false"><b>w</b></span></div>');
  expect(prevented(editor.querySelector("button")!, "contextmenu")).toBe(true);
  expect(prevented(editor.querySelector("b")!, "contextmenu")).toBe(true);
});

test("the terminal handles the right button itself: its screen and its textarea keep the system's menu", () => {
  const term = place('<div class="xterm"><div class="xterm-screen"><canvas></canvas></div><textarea class="xterm-helper-textarea"></textarea></div>');
  expect(prevented(term.querySelector("canvas")!, "contextmenu")).toBe(false);
  expect(prevented(term.querySelector("textarea")!, "contextmenu")).toBe(false);
  expect(prevented(term.querySelector("canvas")!, "mousedown", { button: 2 })).toBe(false);
});

test("a secondary press, or a Control-press, outside text entry moves no focus; a primary press is left alone", () => {
  const el = place('<div tabindex="0">row</div>');
  expect(prevented(el, "mousedown", { button: 2 })).toBe(true);
  expect(prevented(el, "mousedown", { button: 0, ctrlKey: true })).toBe(true);
  expect(prevented(el, "mousedown", { button: 0 })).toBe(false);
  expect(prevented(place("<input>"), "mousedown", { button: 2 })).toBe(false);
});

test("a Control-click's click and double-click reach no handler outside text entry; a plain click does", () => {
  const el = place("<button>Tab</button>");
  let clicks = 0;
  el.addEventListener("click", () => clicks++);
  el.addEventListener("dblclick", () => clicks++);
  expect(prevented(el, "click", { ctrlKey: true })).toBe(true);
  expect(prevented(el, "dblclick", { ctrlKey: true })).toBe(true);
  expect(clicks).toBe(0);
  prevented(el, "click");
  expect(clicks).toBe(1);
  const field = place("<input>");
  let fieldClicks = 0;
  field.addEventListener("click", () => fieldClicks++);
  prevented(field, "click", { ctrlKey: true });
  expect(fieldClicks).toBe(1);
});

test("a plain click right after a Control-click is the series' second: it reaches its handler, the double-click that follows does not", () => {
  const el = place("<button>feat/x</button>");
  const seen: string[] = [];
  el.addEventListener("click", (e) => seen.push(`click ${e.detail}`));
  el.addEventListener("dblclick", () => seen.push("dblclick"));
  prevented(el, "mousedown", { button: 0, ctrlKey: true, detail: 1 });
  prevented(el, "click", { ctrlKey: true, detail: 1 });
  prevented(el, "mousedown", { button: 0, detail: 2 });
  expect(prevented(el, "click", { detail: 2 })).toBe(false);
  expect(prevented(el, "dblclick", { detail: 2 })).toBe(true);
  expect(seen).toEqual(["click 2"]);
});

test("a quick click after a right press reaches a menu's entry and an ordinary button; only the series' double-click is stopped", () => {
  const menu = place('<div role="menu"><button role="menuitem">Rename main…</button></div>');
  const entry = menu.querySelector("button")!;
  const button = place("<button>Stage</button>");
  const seen: string[] = [];
  entry.addEventListener("click", (e) => seen.push(`entry ${e.detail}`));
  button.addEventListener("click", (e) => seen.push(`button ${e.detail}`));
  button.addEventListener("dblclick", () => seen.push("dblclick"));
  for (const target of [entry, button]) {
    prevented(place("<div>row</div>"), "mousedown", { button: 2, detail: 1 });
    prevented(target, "mousedown", { button: 0, detail: 2 });
    expect(prevented(target, "click", { detail: 2 })).toBe(false);
  }
  expect(prevented(button, "dblclick", { detail: 2 })).toBe(true);
  expect(seen).toEqual(["entry 2", "button 2"]);
});

test("after a right press, a fresh double-click (its first press counted 1) goes through", () => {
  const el = place("<button>feat/x</button>");
  const seen: string[] = [];
  el.addEventListener("click", (e) => seen.push(`click ${e.detail}`));
  el.addEventListener("dblclick", () => seen.push("dblclick"));
  prevented(place("<div>row</div>"), "mousedown", { button: 2, detail: 1 });
  for (const detail of [1, 2]) {
    prevented(el, "mousedown", { button: 0, detail });
    prevented(el, "click", { detail });
  }
  expect(prevented(el, "dblclick", { detail: 2 })).toBe(false);
  expect(seen).toEqual(["click 1", "click 2", "dblclick"]);
});

test("in text entry a Control-press marks no series: the click and double-click after it go through", () => {
  const field = place("<input>");
  const seen: string[] = [];
  field.addEventListener("click", (e) => seen.push(`click ${e.detail}`));
  field.addEventListener("dblclick", () => seen.push("dblclick"));
  prevented(field, "mousedown", { button: 0, ctrlKey: true, detail: 1 });
  prevented(field, "mousedown", { button: 0, detail: 2 });
  prevented(field, "click", { detail: 2 });
  expect(prevented(field, "dblclick", { detail: 2 })).toBe(false);
  expect(seen).toEqual(["click 2", "dblclick"]);
});

test("stopped, it cancels nothing", () => {
  stop();
  stop = () => {};
  expect(prevented(place("<div>plain</div>"), "contextmenu")).toBe(false);
});

test("isTextEntry takes a text node by its element", () => {
  const p = place("<textarea>abc</textarea>");
  expect(isTextEntry(p.firstChild)).toBe(true);
  expect(isTextEntry(null)).toBe(false);
});

/** The selector of theme.css's one `cursor: text` rule in `@layer base`. */
function cursorTextSelector(): string {
  const css = readFileSync(resolve(__dirname, "../../styles/theme.css"), "utf8");
  const start = css.indexOf("@layer base {");
  const base = css.slice(start).replace(/\/\*[\s\S]*?\*\//g, "");
  const rule = [...base.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find((m) => /cursor:\s*text\s*;/.test(m[2]));
  expect(rule, "theme.css has a cursor: text rule").toBeDefined();
  return rule![1];
}

const normal = (s: string) => s.replace(/\s+/g, " ").trim();

test("text entry is the cursor rule set's text entry, selector for selector", () => {
  expect(normal(TEXT_ENTRY)).toBe(normal(cursorTextSelector()));
});

test("off macOS a Control-click is a plain click with Control: its press, click and double click go on; the right button is still cancelled", () => {
  for (const which of ["windows", "linux"] as const) {
    setOsForTests(which);
    try {
      const el = place("<div>plain</div>");
      const heard: string[] = [];
      for (const type of ["click", "dblclick"]) el.addEventListener(type, () => heard.push(type));
      expect(prevented(el, "mousedown", { button: 0, ctrlKey: true, detail: 1 })).toBe(false);
      expect(prevented(el, "click", { button: 0, ctrlKey: true, detail: 1 })).toBe(false);
      expect(prevented(el, "mousedown", { button: 0, ctrlKey: true, detail: 2 })).toBe(false);
      expect(prevented(el, "click", { button: 0, ctrlKey: true, detail: 2 })).toBe(false);
      expect(prevented(el, "dblclick", { button: 0, ctrlKey: true, detail: 2 })).toBe(false);
      expect(heard).toEqual(["click", "click", "dblclick"]);
      // The right button: no focus move, no browser menu.
      expect(prevented(el, "mousedown", { button: 2 })).toBe(true);
      expect(prevented(el, "contextmenu", { button: 2 })).toBe(true);
    } finally {
      setOsForTests("macos");
    }
  }
});

test("on macOS a Control-click is still a right click: its press and click are cancelled", () => {
  const el = place("<div>plain</div>");
  const heard: string[] = [];
  el.addEventListener("click", () => heard.push("click"));
  expect(prevented(el, "mousedown", { button: 0, ctrlKey: true, detail: 1 })).toBe(true);
  expect(prevented(el, "click", { button: 0, ctrlKey: true, detail: 1 })).toBe(true);
  expect(heard).toEqual([]);
});
