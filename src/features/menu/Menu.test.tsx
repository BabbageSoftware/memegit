import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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

test("scrolling or turning the wheel outside the menu closes it; inside, it stays (B117)", () => {
  const items: MenuItem[] = [{ label: "Merge", onSelect: () => {} }];
  const { unmount } = render(
    <>
      <div data-testid="list" />
      <Opened items={items} />
    </>,
  );
  const menu = screen.getByRole("menu", { name: "Actions" });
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
