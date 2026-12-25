/**
 * Tests of the graph's heading line (`GraphHeader.tsx`): captions hidden from assistive
 * technology and placed on their columns, and the branch column's divider by key and by drag.
 */
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { GraphHeader } from "./GraphHeader";

beforeEach(() => {
  vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const separator = () => screen.getByRole("separator", { name: "Resize branch column" });

test("its captions are decoration, hidden from assistive technology; its divider is not", () => {
  const { container } = render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} />);
  const hidden = container.querySelector('[aria-hidden="true"]')!;
  expect([...hidden.children].map((c) => c.textContent)).toEqual(["BRANCH / TAG", "GRAPH", "COMMIT MESSAGE", "AUTHOR", "DATE"]);
  // Found by role with hidden elements excluded, so outside the hidden wrapper.
  expect(hidden.contains(separator())).toBe(false);
});

test("the captions start where their columns start", () => {
  const { container } = render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} />);
  const [, graph, message] = [...container.querySelector('[aria-hidden="true"]')!.children] as HTMLElement[];
  expect(graph.style.left).toBe("var(--mg-refs-col)");
  // Before the graph's first report the graph column is taken at its least, 56 px.
  expect(graph.style.width).toBe("var(--mg-graph-col, 56px)");
  expect(message.style.left).toBe("calc(var(--mg-refs-col) + var(--mg-graph-col, 56px))");
});

test("the divider says the branch column's width and its bounds", () => {
  render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} />);
  expect(separator().getAttribute("aria-valuenow")).toBe("160");
  expect(separator().getAttribute("aria-valuemin")).toBe("80");
  expect(separator().getAttribute("aria-valuemax")).toBe("360");
  expect(separator().getAttribute("aria-orientation")).toBe("vertical");
  expect(separator().tabIndex).toBe(0);
});

test("Left and Right move the divider 16 px, within the bounds", () => {
  const onRefsWidth = vi.fn();
  const { rerender } = render(<GraphHeader refsWidth={160} onRefsWidth={onRefsWidth} />);
  fireEvent.keyDown(separator(), { key: "ArrowRight" });
  expect(onRefsWidth).toHaveBeenLastCalledWith(176);
  rerender(<GraphHeader refsWidth={80} onRefsWidth={onRefsWidth} />);
  fireEvent.keyDown(separator(), { key: "ArrowLeft" });
  expect(onRefsWidth).toHaveBeenLastCalledWith(80);
  rerender(<GraphHeader refsWidth={360} onRefsWidth={onRefsWidth} />);
  fireEvent.keyDown(separator(), { key: "ArrowRight" });
  expect(onRefsWidth).toHaveBeenLastCalledWith(360);
});

test("dragging the divider changes the width by as much as the pointer moved", () => {
  const onRefsWidth = vi.fn();
  render(<GraphHeader refsWidth={160} onRefsWidth={onRefsWidth} />);
  // No button down: nothing.
  fireEvent.pointerMove(separator(), { clientX: 400, pointerId: 1 });
  expect(onRefsWidth).not.toHaveBeenCalled();
  fireEvent.pointerDown(separator(), { clientX: 100, pointerId: 1, buttons: 1 });
  fireEvent.pointerMove(separator(), { clientX: 130, pointerId: 1, buttons: 1 });
  expect(onRefsWidth).toHaveBeenLastCalledWith(190);
  fireEvent.pointerUp(separator(), { clientX: 130, pointerId: 1 });
  onRefsWidth.mockClear();
  fireEvent.pointerMove(separator(), { clientX: 200, pointerId: 1, buttons: 1 });
  expect(onRefsWidth).not.toHaveBeenCalled();
});

test("a drag ends when the divider loses the pointer, or on a move with no button down", () => {
  const onRefsWidth = vi.fn();
  render(<GraphHeader refsWidth={160} onRefsWidth={onRefsWidth} />);
  fireEvent.pointerDown(separator(), { clientX: 100, pointerId: 1, buttons: 1 });
  fireEvent(separator(), new Event("lostpointercapture", { bubbles: true }));
  fireEvent.pointerMove(separator(), { clientX: 130, pointerId: 1, buttons: 1 });
  expect(onRefsWidth).not.toHaveBeenCalled();
  fireEvent.pointerDown(separator(), { clientX: 100, pointerId: 1, buttons: 1 });
  fireEvent.pointerMove(separator(), { clientX: 130, pointerId: 1, buttons: 0 });
  fireEvent.pointerMove(separator(), { clientX: 140, pointerId: 1, buttons: 1 });
  expect(onRefsWidth).not.toHaveBeenCalled();
});

test("the author's and date's captions are hidden while the section says the graph draws neither", () => {
  const { container } = render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} />);
  const captions = [...container.querySelector('[aria-hidden="true"]')!.children] as HTMLElement[];
  // Hidden under an ancestor carrying data-meta="off" (Tailwind's `in-data-[meta=off]:` variant).
  const hiding = captions.filter((c) => c.classList.contains("in-data-[meta=off]:hidden")).map((c) => c.textContent);
  expect(hiding).toEqual(["AUTHOR", "DATE"]);
});

test("COMMIT MESSAGE keeps its room: up to the author's column, or to 8 px from the edge while author and date are hidden", () => {
  const { container } = render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} />);
  const [, , message] = [...container.querySelector('[aria-hidden="true"]')!.children] as HTMLElement[];
  // 8 + 140 + 8 + 84 + 8 from the right, past the scrollbar.
  expect(message.style.getPropertyValue("--mg-message-right")).toBe("calc(248px + var(--mg-scrollbar, 0px))");
  expect(message.classList.contains("right-(--mg-message-right)")).toBe(true);
  // Tailwind's `in-data-[meta=off]:` variant, under the section's data-meta="off".
  expect(message.classList.contains("in-data-[meta=off]:right-2")).toBe(true);
});

test("AUTHOR and DATE stand over their columns, which end where the scroller's scrollbar starts", () => {
  const { container } = render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} />);
  const [, , , author, date] = [...container.querySelector('[aria-hidden="true"]')!.children] as HTMLElement[];
  expect(author.style.left).toBe("calc(100% - 240px - var(--mg-scrollbar, 0px))");
  expect(author.style.right).toBe("calc(100px + var(--mg-scrollbar, 0px))");
  expect(date.style.left).toBe("calc(100% - 92px - var(--mg-scrollbar, 0px))");
  expect(date.style.right).toBe("var(--mg-scrollbar, 0px)");
});

test("a preview is drawn over the captions and under the divider; nothing moves for it", () => {
  const { container } = render(<GraphHeader refsWidth={160} onRefsWidth={() => {}} preview={<div data-testid="preview">Merge: …</div>} />);
  const root = container.firstElementChild!;
  const preview = screen.getByTestId("preview");
  expect([...root.children]).toEqual([root.querySelector('[aria-hidden="true"]'), preview, separator()]);
  expect(separator().style.left).toBe(`${160 - 2}px`);
});
