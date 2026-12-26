/**
 * Tests of the context menu: a menu with every item disabled, labels on one line, and the
 * scrolls that close it and the one that does not.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import { Menu, type MenuItem } from "./Menu";

afterEach(cleanup);

/** A button that had the focus, and the menu, open until it closes. */
function Opened({ items }: { items: MenuItem[] }) {
  const [open, setOpen] = useState(true);
  return open ? <Menu label="Actions" x={0} y={0} items={items} onClose={() => setOpen(false)} /> : null;
}

const disabled: MenuItem[] = [
  { label: "Merge", onSelect: () => {}, disabled: true, title: "Wait for it" },
  { label: "Rebase", onSelect: () => {}, disabled: true, title: "Wait for it" },
];

for (const key of ["Escape", "Tab"]) {
  test(`a menu whose items are all disabled takes the focus itself, and ${key} closes it and returns the focus`, () => {
    render(<button type="button">Before</button>);
    const before = screen.getByRole("button", { name: "Before" });
    before.focus();
    render(<Opened items={disabled} />);
    const menu = screen.getByRole("menu", { name: "Actions" });
    expect(document.activeElement).toBe(menu);
    fireEvent.keyDown(document.activeElement!, { key });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(before);
  });
}

test("an item's label is shown on one line: a direction override becomes its code point", () => {
  render(<Opened items={[{ label: "Pull feat\u202Eevil", onSelect: () => {} }]} />);
  const item = screen.getByRole("menuitem");
  expect(item.textContent).toBe("Pull feat[U+202E]evil");
});

test("scrolling or turning the wheel outside the menu closes it; inside, it stays (B117)", async () => {
  const items: MenuItem[] = [{ label: "Merge", onSelect: () => {} }];
  const { unmount } = render(
    <>
      <div data-testid="list" />
      <Opened items={items} />
    </>,
  );
  const menu = screen.getByRole("menu", { name: "Actions" });
  await act(async () => new Promise<void>((r) => requestAnimationFrame(() => r())));
  fireEvent.scroll(menu);
  fireEvent.wheel(menu);
  expect(screen.getByRole("menu")).toBeTruthy();
  fireEvent.scroll(screen.getByTestId("list"));
  expect(screen.queryByRole("menu")).toBeNull();
  unmount();
  render(<Opened items={items} />);
  fireEvent.wheel(document.body);
  expect(screen.queryByRole("menu")).toBeNull();
});

test("the scroll its opener made just before (a row scrolled into view) does not close the menu; a later scroll does (B117)", async () => {
  render(
    <>
      <div data-testid="graph" />
      <Opened items={[{ label: "Merge", onSelect: () => {} }]} />
    </>,
  );
  const graph = screen.getByTestId("graph");
  // The opener set the scroll position; its event arrives after the menu is mounted.
  fireEvent.scroll(graph);
  expect(screen.getByRole("menu")).toBeTruthy();
  await act(async () => new Promise<void>((r) => requestAnimationFrame(() => r())));
  fireEvent.scroll(graph);
  expect(screen.queryByRole("menu")).toBeNull();
});

test("a menu opened at the window's bottom edge is moved up above the status bar, where the running indicator stays", () => {
  const rect = HTMLElement.prototype.getBoundingClientRect;
  HTMLElement.prototype.getBoundingClientRect = function () {
    return this.getAttribute("role") === "menu" ? ({ width: 200, height: 100 } as DOMRect) : rect.call(this);
  };
  try {
    render(<Menu label="Actions" x={10} y={window.innerHeight} items={disabled} onClose={() => {}} />);
    const menu = screen.getByRole("menu", { name: "Actions" });
    // Its bottom edge ends 4 px above the status bar's 24 px.
    expect(parseFloat(menu.style.top) + 100).toBe(window.innerHeight - 24 - 4);
  } finally {
    HTMLElement.prototype.getBoundingClientRect = rect;
  }
});

test("a menu taller than the window scrolls inside a box that ends above the status bar", () => {
  const rect = HTMLElement.prototype.getBoundingClientRect;
  // The browser caps the box at its maximum height; the stand-in does as it would.
  const capped = window.innerHeight - 24 - 8;
  HTMLElement.prototype.getBoundingClientRect = function () {
    return this.getAttribute("role") === "menu" ? ({ width: 200, height: capped } as DOMRect) : rect.call(this);
  };
  try {
    render(<Menu label="Actions" x={10} y={window.innerHeight - 50} items={disabled} onClose={() => {}} />);
    const menu = screen.getByRole("menu", { name: "Actions" });
    expect(menu.style.maxHeight.replace(/\s/g, "")).toMatch(/^calc\((100vh-32px|-32px\+100vh)\)$/);
    expect(menu.className).toMatch(/\boverflow-y-auto\b/);
    // 4 px from the top, its bottom 4 px above the status bar.
    expect(parseFloat(menu.style.top)).toBe(4);
    expect(parseFloat(menu.style.top) + capped).toBe(window.innerHeight - 24 - 4);
  } finally {
    HTMLElement.prototype.getBoundingClientRect = rect;
  }
});
