/**
 * A sweep: a press on the graph's rows that, once moved, selects the rows it passes over
 * (the graph asks which commits; this only follows the pointer).
 *
 * Watched from its `pointerdown` with window listeners that live for this press only. Its
 * `mousedown`'s default is cancelled once, so WebKit starts no text selection and moves no
 * focus (the caller gives its scroller the focus). It starts at 4 px of movement, as a drag
 * does (`THRESHOLD`): `start` once, then `move` with every point, the starting one
 * included; the element named takes the pointer from then on. It ends with the button's
 * release (`up`), or is cancelled by `pointercancel`, Escape, the window losing focus, a move
 * with no button down (its release was lost) or a new press (`cancel`); `end` is called
 * only for a started sweep. Every end removes every listener. The click a browser sends
 * after a started sweep is stopped (`swallowNextClick`; after Escape or a lost focus, once the
 * button is released), so it selects no single row.
 */
import { swallowAfterRelease, swallowNextClick, THRESHOLD } from "../drag/drag";

/** What the caller hears of a sweep. */
export type SweepHandlers = {
  /** The press moved `THRESHOLD` px: the sweep starts (once). */
  start(): void;
  /** The pointer is at (`x`, `y`) in the window: every point once started, the one that started it included. */
  move(x: number, y: number): void;
  /** A started sweep ended: released (`up`), or cancelled; every listener is gone by then. */
  end(reason: "up" | "cancel"): void;
};

/** Ends the sweep being watched, as cancelled; null when there is none. */
let ending: (() => void) | null = null;

/**
 * Watches press `e` as a possible sweep (see the file's header), with `capture` taking the
 * pointer once it starts. A sweep still watched (its release never came) is cancelled first:
 * one at a time.
 */
export function watchSweep(e: PointerEvent, capture: Element, on: SweepHandlers): void {
  // A sweep whose release never came ends here.
  ending?.();
  const id = e.pointerId;
  const x0 = e.clientX;
  const y0 = e.clientY;
  let started = false;
  const finish = (reason: "up" | "cancel", swallow: "click" | "release" | null) => {
    window.removeEventListener("mousedown", mouse, true);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
    window.removeEventListener("blur", blur);
    if (ending === stop) ending = null;
    if (!started) return;
    try {
      if (capture.hasPointerCapture(id)) capture.releasePointerCapture(id);
    } catch {
      // Released already.
    }
    if (swallow === "click") swallowNextClick();
    else if (swallow === "release") swallowAfterRelease(id);
    on.end(reason);
  };
  const stop = () => finish("cancel", null);
  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== id) return;
    if (ev.buttons === 0) return finish("cancel", null);
    if (!started) {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < THRESHOLD) return;
      started = true;
      try {
        capture.setPointerCapture(id);
      } catch {
        // The pointer is gone already; its up or cancel ends the sweep.
      }
      on.start();
    }
    on.move(ev.clientX, ev.clientY);
  };
  const up = (ev: PointerEvent) => {
    if (ev.pointerId === id) finish("up", "click");
  };
  const cancel = (ev: PointerEvent) => {
    if (ev.pointerId === id) finish("cancel", null);
  };
  const key = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape" || !started) return;
    ev.preventDefault();
    ev.stopPropagation();
    finish("cancel", "release");
  };
  const blur = () => finish("cancel", "release");
  // The press's own mousedown, which follows its pointerdown.
  const mouse = (ev: MouseEvent) => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    window.removeEventListener("mousedown", mouse, true);
  };
  window.addEventListener("mousedown", mouse, true);
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", key, true);
  window.addEventListener("blur", blur);
  ending = stop;
}

/** How near an edge, in px, the pointer scrolls the graph during a sweep. */
const EDGE = 24;
/** Px a frame within `EDGE` of the edge. */
const SLOW = 6;
/** Px a frame at `FAR` px past the edge, and beyond. */
const FAST = 24;
/** Px past the edge at which the scroll reaches `FAST`. */
const FAR = 48;

/**
 * How far a frame scrolls a box from `top` to `bottom` with the pointer at `y`: 0 farther
 * than 24 px inside both edges; within them 6 px (negative: up), growing past the edge to 24
 * px at 48 px past it.
 */
export function edgeStep(y: number, top: number, bottom: number): number {
  const speed = (past: number) => Math.min(FAST, SLOW + (Math.max(0, past) * (FAST - SLOW)) / FAR);
  if (y >= bottom - EDGE) return speed(y - bottom);
  if (y <= top + EDGE) return -speed(top - y);
  return 0;
}
