/**
 * Dragging a branch, a tag or a commit onto the working row, with pointer events and
 * pointer capture (not HTML drag and drop, so the window's own file drop stays as it is).
 *
 * A press is watched from its `pointerdown` (the primary button, no modifier key). Its
 * `mousedown`'s default is cancelled, so WebKit starts no text selection, whose scrolling
 * would move a scrollable box under a drag held outside it; the graph gives its scroller
 * the focus itself, as that default no longer does. The press becomes a drag at 4 px of
 * movement: then the pointer is captured by the element the press watcher names (the
 * graph's scroller, the branch list's own element: something that outlives the drag), text
 * selection is off on the body, and the chip appears. Nothing listens for pointer movement
 * before a press nor after it ends.
 *
 * "Over the working row" is the pointer's position inside the row's rectangle, tested on
 * each move (a captured pointer sends the row no enter or leave events). Over it, the ghost
 * of the pair's first action that is not disabled shows; leaving it clears the ghost.
 * Dropped there, the workspace is handed what was dragged and opens the drop menu, which
 * keeps the ghost; a drop never runs anything. Ended anywhere else, by `pointercancel`,
 * Escape, the window losing focus or a move with no button down (its release was lost),
 * the drag does nothing and the ghost is cleared.
 *
 * The click a browser may send after a drag (to the capture target, to the element under
 * the pointer, or none at all) is stopped wherever it lands. The stopping starts when the
 * button is released: a drag ended by Escape or by the window losing focus, with the
 * button still down, waits for that pointer's release (the next press ends the wait, so
 * it never waits for ever). It ends with that click, the next press of a button or key, or
 * after 300 ms, whichever comes first, so it never eats a click the person meant.
 *
 * What is dragged is held by name and commit id, never by row or line, so the graph or
 * the list changing under a drag changes nothing. The drag's state changes only when it
 * starts, enters or leaves the row, and ends; the chip is moved by writing its style.
 */
import { useCallback, useEffect, useRef, useSyncExternalStore, type RefObject } from "react";
import type { RepoId } from "../../ipc/bindings";
import { pairEntries } from "../actions/pairActions";
import { busyTitle } from "../actions/types";
import { showGhost } from "../ghost/ghostStore";
import { oneLine } from "../oplog/text";
import { headName, short, type CommitTarget, type Workbench } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";

export type DragSource = { kind: "Ref"; target: RefTarget } | { kind: "Commit"; commit: CommitTarget };

/** X for a source: the reference's short name, or the commit id's first 7 characters. */
export function dragName(source: DragSource): string {
  if (source.kind === "Commit") return short(source.commit.oid);
  return source.target.kind === "Stash" ? `stash ${source.target.index}` : source.target.name;
}

/** Movement, in px, after which a press is a drag. */
const THRESHOLD = 4;
/** How long the click after a drag is waited for. */
const SWALLOW_MS = 300;

/** A repository's working row as a drop target: the workspace that shows it registers it. */
export type DropTarget = {
  /** For the pair's actions and the current branch's name. */
  bench: Workbench;
  row: () => HTMLElement | null;
  /** Something was dropped on the row at a point in the window, and the pair has actions. */
  drop: (source: DragSource, x: number, y: number) => void;
};

const targets = new Map<RepoId, DropTarget>();

/** Makes `target` the drop target of `repoId`; returns the function that removes it. */
export function setDropTarget(repoId: RepoId, target: DropTarget): () => void {
  targets.set(repoId, target);
  return () => {
    if (targets.get(repoId) === target) targets.delete(repoId);
  };
}

/** Registers the working row `row` of `repoId` while mounted; `drop` is read when called. */
export function useDropTarget(
  repoId: RepoId,
  bench: Workbench,
  row: RefObject<HTMLElement | null>,
  drop: (source: DragSource, x: number, y: number) => void,
): void {
  const onDrop = useRef(drop);
  onDrop.current = drop;
  useEffect(
    () => setDropTarget(repoId, { bench, row: () => row.current, drop: (source, x, y) => onDrop.current(source, x, y) }),
    [repoId, bench, row],
  );
}

/** A drag as the working row and the chip draw it. */
export type Drag = {
  repoId: RepoId;
  source: DragSource;
  /** X, on one line. */
  name: string;
  /** B, on one line. */
  branch: string;
  /** The pair has actions: the row reacts to the drag. */
  offered: boolean;
  /** The pointer is on the working row. */
  over: boolean;
};

let drag: Drag | null = null;
const listeners = new Set<() => void>();

function setDrag(next: Drag | null) {
  drag = next;
  for (const l of [...listeners]) l();
}

/** The drag now, in any repository; null when there is none. */
export function currentDrag(): Drag | null {
  return drag;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The drag in `repoId`, rendering when it starts, enters or leaves the row, and ends. */
export function useDrag(repoId: RepoId): Drag | null {
  const get = useCallback(() => (drag?.repoId === repoId ? drag : null), [repoId]);
  return useSyncExternalStore(subscribe, get);
}

/** The chip, while it is in the document; it is moved by its style. */
let chip: HTMLElement | null = null;
let pointer = { x: 0, y: 0 };

function placeChip() {
  if (chip) chip.style.transform = `translate(${pointer.x + 12}px, ${pointer.y + 12}px)`;
}

/** The chip's element (a ref callback): placed at the pointer at once and on each move. */
export function setChip(el: HTMLElement | null): void {
  chip = el;
  placeChip();
}

/** The press being watched; one at a time. */
type Press = {
  repoId: RepoId;
  pointerId: number;
  x: number;
  y: number;
  capture: Element;
  source: DragSource;
  /** Set once it is a drag: the body's text selection before it. */
  started: { userSelect: string; webkitUserSelect: string } | null;
  stop: () => void;
};

let press: Press | null = null;

/**
 * Watches a press that may become a drag of what `source` names (asked once, after the
 * button and keys are checked; null: nothing here is dragged). `capture` takes the pointer
 * once it is a drag. True when the press is watched: its `mousedown`'s default is then
 * cancelled, focus included.
 */
export function watchPress(repoId: RepoId, e: PointerEvent, capture: Element, source: () => DragSource | null): boolean {
  if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return false;
  const what = source();
  if (what === null) return false;
  // A press whose pointer-up never came ends here; this press's own click is not stopped.
  end("cancel");
  unswallow?.();
  unwait?.();
  const p: Press = { repoId, pointerId: e.pointerId, x: e.clientX, y: e.clientY, capture, source: what, started: null, stop: () => {} };
  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== p.pointerId) return;
    // No button down: its pointer-up was lost (released outside the window, say).
    if (ev.buttons === 0) end("cancel");
    else moved(p, ev);
  };
  const up = (ev: PointerEvent) => {
    if (ev.pointerId === p.pointerId) end("up", ev.clientX, ev.clientY);
  };
  const cancel = (ev: PointerEvent) => {
    if (ev.pointerId === p.pointerId) end("cancel");
  };
  const key = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape" || p.started === null) return;
    ev.preventDefault();
    ev.stopPropagation();
    end("held");
  };
  const blur = () => end("held");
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
  p.stop = () => {
    window.removeEventListener("mousedown", mouse, true);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
    window.removeEventListener("blur", blur);
  };
  press = p;
  return true;
}

function moved(p: Press, e: PointerEvent) {
  pointer = { x: e.clientX, y: e.clientY };
  if (p.started === null) {
    if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < THRESHOLD) return;
    start(p);
  }
  placeChip();
  const d = drag;
  if (d === null || !d.offered) return;
  const over = onRow(p.repoId, e.clientX, e.clientY);
  if (over === d.over) return;
  setDrag({ ...d, over });
  showGhost(p.repoId, over ? (firstEnabled(p) ?? null) : null);
}

function start(p: Press) {
  try {
    p.capture.setPointerCapture(p.pointerId);
  } catch {
    // The pointer is gone already; its up or cancel ends the drag.
  }
  const body = document.body.style;
  p.started = { userSelect: body.userSelect, webkitUserSelect: body.getPropertyValue("-webkit-user-select") };
  body.userSelect = "none";
  body.setProperty("-webkit-user-select", "none");
  const target = targets.get(p.repoId);
  const offered = target !== undefined && pairEntries(target.bench, p.source, busyTitle(p.repoId)).length > 0;
  setDrag({
    repoId: p.repoId,
    source: p.source,
    name: oneLine(dragName(p.source)),
    branch: oneLine(headName(target?.bench.refs()?.head)),
    offered,
    over: false,
  });
}

/** The ghost of the pair's first action that is not disabled, as things are now. */
function firstEnabled(p: Press) {
  const target = targets.get(p.repoId);
  if (!target) return null;
  return pairEntries(target.bench, p.source, busyTitle(p.repoId)).find((a) => !a.disabled)?.ghost;
}

function onRow(repoId: RepoId, x: number, y: number): boolean {
  const box = targets.get(repoId)?.row()?.getBoundingClientRect();
  return box !== undefined && x >= box.left && x < box.right && y >= box.top && y < box.bottom;
}

/**
 * Ends the press being watched: by its pointer-up at (x, y), by `pointercancel` (or a new
 * press), or with the button still down (Escape, the window losing focus).
 */
function end(how: "up" | "cancel" | "held", x = 0, y = 0) {
  const p = press;
  if (p === null) return;
  press = null;
  p.stop();
  if (p.started === null) return;
  try {
    if (p.capture.hasPointerCapture(p.pointerId)) p.capture.releasePointerCapture(p.pointerId);
  } catch {
    // Released already.
  }
  const body = document.body.style;
  body.userSelect = p.started.userSelect;
  body.setProperty("-webkit-user-select", p.started.webkitUserSelect);
  const d = drag;
  setDrag(null);
  if (how === "held") swallowAfterRelease(p.pointerId);
  else swallowNextClick();
  const target = targets.get(p.repoId);
  // A drop on the row: the drop menu takes the ghost over (its first item has the focus).
  if (how === "up" && d !== null && d.offered && target && onRow(p.repoId, x, y)) target.drop(p.source, x, y);
  else showGhost(p.repoId, null);
}

let unswallow: (() => void) | null = null;
let unwait: (() => void) | null = null;

/** Starts stopping the next click once `pointerId` is released; the next press ends the wait. */
function swallowAfterRelease(pointerId: number) {
  unwait?.();
  const released = (e: PointerEvent) => {
    if (e.pointerId !== pointerId) return;
    off();
    swallowNextClick();
  };
  const off = () => {
    window.removeEventListener("pointerup", released, true);
    window.removeEventListener("pointercancel", released, true);
    window.removeEventListener("pointerdown", off, true);
    if (unwait === off) unwait = null;
  };
  window.addEventListener("pointerup", released, true);
  window.addEventListener("pointercancel", released, true);
  window.addEventListener("pointerdown", off, true);
  unwait = off;
}

/** Stops the next click, until a press of a button or key, or 300 ms. */
function swallowNextClick() {
  unswallow?.();
  const click = (e: MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
    off();
  };
  const off = () => {
    window.removeEventListener("click", click, true);
    window.removeEventListener("pointerdown", off, true);
    window.removeEventListener("keydown", off, true);
    clearTimeout(timer);
    if (unswallow === off) unswallow = null;
  };
  window.addEventListener("click", click, true);
  window.addEventListener("pointerdown", off, true);
  window.addEventListener("keydown", off, true);
  const timer = setTimeout(off, SWALLOW_MS);
  unswallow = off;
}
