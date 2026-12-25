/**
 * Tests of the window's guard on text selection (`guard.ts`): where a selection may start, and
 * the listener that cancels the others.
 */
import { afterEach, beforeEach, expect, it } from "vitest";
import { installSelectionGuard, selectable } from "./guard";

let stop: () => void = () => {};
beforeEach(() => {
  stop = installSelectionGuard();
});
afterEach(() => {
  stop();
  document.body.replaceChildren();
});

/** Fires a cancelable `selectstart` at `target`; true when it was not cancelled. */
function fire(target: EventTarget): boolean {
  const e = new Event("selectstart", { bubbles: true, cancelable: true });
  target.dispatchEvent(e);
  return !e.defaultPrevented;
}

/** Puts `html` in the page and fires `selectstart` at its `#t`; or fires it at `target` itself. */
function startsAt(target: string | EventTarget): boolean {
  if (typeof target !== "string") return fire(target);
  const box = document.createElement("div");
  box.innerHTML = target;
  document.body.append(box);
  return fire(box.querySelector("#t")!);
}

it("a selection may start in a field, an editor, the terminal and copyable text", () => {
  for (const html of [
    '<input id="t">',
    '<textarea id="t"></textarea>',
    '<div class="cm-editor"><div id="t"></div></div>',
    '<div class="xterm"><div id="t"></div></div>',
    '<p class="select-text"><b id="t">x</b></p>',
    '<p role="alert" class="select-text" id="t">x</p>',
  ])
    expect(startsAt(html), html).toBe(true);
});

it("a selection may not start anywhere else, or on the page itself", () => {
  expect(startsAt('<p id="t">label</p>')).toBe(false);
  // What Select All with no field focused sends.
  expect(startsAt(document.body)).toBe(false);
  expect(startsAt(document)).toBe(false);
});

it("a selection may not start on a live error notice's title or buttons; it may on its message", () => {
  // The shape of a live error card (`notify/Card.tsx`): the root is the alert, only its message and Git's output are marked.
  const card = (t: string) =>
    `<div role="alert"><span ${t === "mark" ? 'id="t"' : ""}>x</span><div><p ${t === "title" ? 'id="t"' : ""}>12:00 repo</p>` +
    `<p class="select-text" ${t === "message" ? 'id="t"' : ""}>refused</p><pre class="select-text" ${t === "detail" ? 'id="t"' : ""}>git said</pre>` +
    `<button ${t === "button" ? 'id="t"' : ""}>Show more</button></div></div>`;
  for (const t of ["mark", "title", "button"]) expect(startsAt(card(t)), t).toBe(false);
  for (const t of ["message", "detail"]) expect(startsAt(card(t)), t).toBe(true);
  // An alert's text that is not marked is not selectable either.
  expect(startsAt('<p role="alert" id="t">x</p>')).toBe(false);
});

it("a text node counts as its parent", () => {
  const p = document.createElement("p");
  p.className = "select-text";
  p.textContent = "abc1234";
  document.body.append(p);
  expect(selectable(p.firstChild)).toBe(true);
  expect(fire(p.firstChild!)).toBe(true);
  const plain = document.createElement("p");
  plain.textContent = "label";
  document.body.append(plain);
  expect(fire(plain.firstChild!)).toBe(false);
});

it("removing the guard removes the listener", () => {
  stop();
  stop = () => {};
  expect(startsAt('<p id="t">label</p>')).toBe(true);
  expect(startsAt(document.body)).toBe(true);
});
