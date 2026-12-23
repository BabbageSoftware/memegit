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
  expect(message.style.left).toBe("calc(var(--mg-refs-col) + var(--mg-graph-col, 0px))");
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
  fireEvent.pointerDown(separator(), { clientX: 100, pointerId: 1 });
  fireEvent.pointerMove(separator(), { clientX: 130, pointerId: 1 });
  expect(onRefsWidth).toHaveBeenLastCalledWith(190);
  fireEvent.pointerUp(separator(), { clientX: 130, pointerId: 1 });
  onRefsWidth.mockClear();
  fireEvent.pointerMove(separator(), { clientX: 200, pointerId: 1 });
  expect(onRefsWidth).not.toHaveBeenCalled();
});
