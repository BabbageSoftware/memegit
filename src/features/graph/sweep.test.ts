/**
 * Tests of a sweep's pointer handling (`sweep.ts`): when it starts, how each end is told, the
 * click after it, the listeners removed, and `edgeStep`'s scroll speeds.
 */
import { fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi, type Mock } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { edgeStep, watchSweep, type SweepHandlers } from "./sweep";

let capture: HTMLDivElement;
let on: { start: Mock<SweepHandlers["start"]>; move: Mock<SweepHandlers["move"]>; end: Mock<SweepHandlers["end"]> };
/** Listeners on the window now, added since the test began. */
let live: Set<string>;
const key = (type: string, fn: unknown, options: unknown) => {
  const capturing = typeof options === "boolean" ? options : ((options as { capture?: boolean } | undefined)?.capture ?? false);
  return `${type}:${capturing}:${ids.get(fn) ?? ids.set(fn, ids.size).get(fn)}`;
};
let ids: Map<unknown, number>;

beforeEach(() => {
  capture = document.createElement("div");
  document.body.append(capture);
  capture.setPointerCapture = vi.fn();
  capture.releasePointerCapture = vi.fn();
  capture.hasPointerCapture = vi.fn(() => true);
  on = { start: vi.fn<SweepHandlers["start"]>(), move: vi.fn<SweepHandlers["move"]>(), end: vi.fn<SweepHandlers["end"]>() };
  live = new Set();
  ids = new Map();
  const add = window.addEventListener.bind(window);
  const remove = window.removeEventListener.bind(window);
  vi.spyOn(window, "addEventListener").mockImplementation((type: string, fn: EventListenerOrEventListenerObject | null, options?: boolean | AddEventListenerOptions) => {
    live.add(key(type, fn, options));
    add(type, fn!, options);
  });
  vi.spyOn(window, "removeEventListener").mockImplementation((type: string, fn: EventListenerOrEventListenerObject | null, options?: boolean | EventListenerOptions) => {
    live.delete(key(type, fn, options));
    remove(type, fn!, options);
  });
});
afterEach(() => {
  // Ends any wait for a click left by a test.
  fireEvent.pointerDown(window);
  capture.remove();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/** A primary press at (100, 100) on the capture element, then its mousedown; true when that mousedown's default was cancelled. */
function press(): boolean {
  const e = new PointerEvent("pointerdown", { button: 0, clientX: 100, clientY: 100, pointerId: 1, bubbles: true });
  capture.dispatchEvent(e);
  watchSweep(e, capture, on);
  return !fireEvent.mouseDown(capture, { button: 0, clientX: 100, clientY: 100 });
}
const move = (x: number, y: number, buttons = 1) => fireEvent.pointerMove(window, { clientX: x, clientY: y, pointerId: 1, buttons });
const up = (x: number, y: number) => fireEvent.pointerUp(window, { clientX: x, clientY: y, pointerId: 1 });
/** A click on the capture element; true when it reached the element. */
function click(): boolean {
  let reached = false;
  const seen = () => (reached = true);
  capture.addEventListener("click", seen);
  fireEvent.click(capture);
  capture.removeEventListener("click", seen);
  return reached;
}

test("a press moved 3 px starts nothing and its click goes through", () => {
  press();
  move(103, 100);
  up(103, 100);
  expect(on.start).not.toHaveBeenCalled();
  expect(on.move).not.toHaveBeenCalled();
  expect(on.end).not.toHaveBeenCalled();
  expect(click()).toBe(true);
});

test("moved 4 px calls start once, then move with each point", () => {
  press();
  move(100, 104);
  expect(on.start).toHaveBeenCalledTimes(1);
  expect(on.move.mock.calls).toEqual([[100, 104]]);
  move(100, 140);
  move(90, 300);
  expect(on.start).toHaveBeenCalledTimes(1);
  expect(on.move.mock.calls).toEqual([
    [100, 104],
    [100, 140],
    [90, 300],
  ]);
  expect(capture.setPointerCapture).toHaveBeenCalledWith(1);
  up(90, 300);
});

test('the release ends it with "up" and the click after it is swallowed, the next one is not', () => {
  press();
  move(100, 120);
  up(100, 120);
  expect(on.end.mock.calls).toEqual([["up"]]);
  expect(capture.releasePointerCapture).toHaveBeenCalledWith(1);
  expect(click()).toBe(false);
  expect(click()).toBe(true);
});

describe('Escape, a blurred window and a cancelled pointer end it with "cancel"', () => {
  test("Escape, once started; the click after the button's release is swallowed", () => {
    press();
    // Not started: Escape is not the sweep's.
    expect(fireEvent.keyDown(window, { key: "Escape" })).toBe(true);
    move(100, 120);
    expect(fireEvent.keyDown(window, { key: "Escape" })).toBe(false);
    expect(on.end.mock.calls).toEqual([["cancel"]]);
    move(100, 200);
    expect(on.move).toHaveBeenCalledTimes(1);
    up(100, 200);
    expect(on.end).toHaveBeenCalledTimes(1);
    expect(click()).toBe(false);
    expect(click()).toBe(true);
  });

  test("the window losing focus", () => {
    press();
    move(100, 120);
    fireEvent.blur(window);
    expect(on.end.mock.calls).toEqual([["cancel"]]);
  });

  test("pointercancel, and a move with no button down (its release was lost)", () => {
    press();
    move(100, 120);
    fireEvent.pointerCancel(window, { pointerId: 1 });
    expect(on.end.mock.calls).toEqual([["cancel"]]);
    on.end.mockClear();
    press();
    move(100, 120);
    move(100, 130, 0);
    expect(on.end.mock.calls).toEqual([["cancel"]]);
    expect(on.move).toHaveBeenCalledTimes(2);
  });

  test("another pointer's events change nothing", () => {
    press();
    move(100, 120);
    fireEvent.pointerUp(window, { clientX: 0, clientY: 0, pointerId: 2 });
    fireEvent.pointerCancel(window, { pointerId: 2 });
    expect(on.end).not.toHaveBeenCalled();
    up(100, 120);
    expect(on.end.mock.calls).toEqual([["up"]]);
  });
});

test("after any end the window has no listener of the sweep", () => {
  const ends: (() => void)[] = [
    () => up(103, 100),
    () => {
      move(100, 120);
      up(100, 120);
    },
    () => {
      move(100, 120);
      fireEvent.keyDown(window, { key: "Escape" });
      up(100, 120);
    },
    () => {
      move(100, 120);
      fireEvent.blur(window);
    },
    () => {
      move(100, 120);
      fireEvent.pointerCancel(window, { pointerId: 1 });
    },
    () => {
      move(100, 120);
      move(100, 130, 0);
    },
  ];
  for (const [i, end] of ends.entries()) {
    press();
    expect(live.size, `end ${i}, while pressed`).toBeGreaterThan(0);
    end();
    // A click waited for after the end is the drag module's, and goes with the next press.
    fireEvent.pointerDown(window);
    expect([...live], `end ${i}`).toEqual([]);
  }
});

test("a new press ends one whose release never came", () => {
  press();
  move(100, 120);
  press();
  expect(on.end.mock.calls).toEqual([["cancel"]]);
  up(100, 100);
  fireEvent.pointerDown(window);
  expect([...live]).toEqual([]);
});

test("the press's mousedown default is cancelled once", () => {
  expect(press()).toBe(true);
  expect(fireEvent.mouseDown(capture, { button: 0 })).toBe(true);
  up(100, 100);
});

describe("edgeStep", () => {
  // A box from 100 to 700.
  test("nothing farther than 24 px inside an edge", () => {
    expect(edgeStep(400, 100, 700)).toBe(0);
    expect(edgeStep(125, 100, 700)).toBe(0);
    expect(edgeStep(675, 100, 700)).toBe(0);
  });

  test("6 px a frame within 24 px of the edge, up to 24 px a frame 48 px past it", () => {
    expect(edgeStep(124, 100, 700)).toBe(-6);
    expect(edgeStep(100, 100, 700)).toBe(-6);
    expect(edgeStep(676, 100, 700)).toBe(6);
    expect(edgeStep(700, 100, 700)).toBe(6);
    expect(edgeStep(724, 100, 700)).toBe(15);
    expect(edgeStep(748, 100, 700)).toBe(24);
    expect(edgeStep(2000, 100, 700)).toBe(24);
    expect(edgeStep(52, 100, 700)).toBe(-24);
  });
});
