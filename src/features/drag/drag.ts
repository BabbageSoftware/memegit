/**
 * Dragging a branch, a tag, a commit or a run of commits onto the working row or a local branch's name
 * (a local branch also onto a remote branch's, to push it there),
 * with pointer events and pointer capture (not HTML drag and drop, so the window's own
 * file drop stays as it is).
 *
 * A press is watched from its `pointerdown` (the primary button, no modifier key, the
 * references read at least once, so the current branch's name is known). Its
 * `mousedown`'s default is cancelled, so WebKit starts no text selection, whose scrolling
 * would move a scrollable box under a drag held outside it; the graph gives its scroller
 * the focus itself, as that default no longer does. The press becomes a drag at 4 px of
 * movement: then the pointer is captured by the element the press watcher names (the
 * graph's scroller, the branch list's own element: something that outlives the drag), text
 * selection is off on the body, and the chip appears. Nothing listens for pointer movement
 * before a press nor after it ends.
 *
 * Where a drop lands is known by identity (`DropAt`): the working row, or a local branch
 * by name. On each move during a drag (a captured pointer sends no enter or leave events)
 * the repository's surfaces are asked what is at the point: the working row's rectangle
 * first, then the surfaces that show names (the graph, the branch list), in the order
 * they registered; the first answer wins. The dragged branch is not its own target, and a
 * target whose pair has no actions is not one either. Over the working row or the
 * current branch's name, the ghost of the pair's first action that is not disabled
 * shows; over anything else it is cleared. Dropped on a target, the workspace is handed
 * what was dragged and where (only when the target at the release point is the one marked),
 * and opens the drop menu, which keeps the ghost; a drop
 * never runs anything. Ended anywhere else, by `pointercancel`, Escape, the window losing
 * focus, a right-click (its own menu opens; the drag's never does) or a move with no button
 * down (its release was lost), the drag does nothing and the ghost is cleared.
 *
 * When the names move under a still pointer (a wheel scroll, a fold opened from the keyboard),
 * the surfaces are asked again at the pointer's last position (`redoDropTarget`), so the mark
 * is never stale; nothing of this runs per pointer move.
 *
 * A references read during a drag (`dragRefsRead`, which the workspace calls) decides again
 * whether the working row and the target under the pointer take the drop; a dragged
 * reference that read no longer lists ends the drag, as Escape does, so it opens no menu.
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
 * starts, when the target under it changes (its kind and name), and when it ends; the
 * chip is moved by writing its style, after the surfaces have been asked.
 */
import { useCallback, useEffect, useRef, useSyncExternalStore, type RefObject } from "react";
import type { Refs_Serialize, RepoId } from "../../ipc/bindings";
import { dropEntries, pairEntries } from "../actions/pairActions";
import { busyTitle } from "../actions/busyTitle";
import { showGhost } from "../ghost/ghostStore";
import { oneLine } from "../oplog/text";
import { headName, short, type CommitTarget, type Workbench } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";
import type { Run } from "../graph/run";

/** What is dragged, as captured at the press: a reference, a commit or a run, by name and commit ids. */
export type DragSource = { kind: "Ref"; target: RefTarget } | { kind: "Commit"; commit: CommitTarget } | { kind: "Run"; run: Run };

/** X for a source: the reference's short name, the commit id's first 7 characters, or `N commits` for a run. */
export function dragName(source: DragSource): string {
  if (source.kind === "Commit") return short(source.commit.oid);
  if (source.kind === "Run") return `${source.run.commits.length} commits`;
  return source.target.kind === "Stash" ? `stash ${source.target.index}` : source.target.name;
}

/** Movement, in px, after which a press is a drag (or a sweep of the graph's rows). */
export const THRESHOLD = 4;
/** How long the click after a drag is waited for. */
const SWALLOW_MS = 300;

/**
 * Where a drop lands: the working row, a local branch by name (`current`: HEAD is on it), or
 * a remote branch by its short name (`origin/main`).
 */
export type DropAt = { kind: "Working" } | { kind: "Branch"; name: string; current: boolean } | { kind: "RemoteBranch"; name: string };

/** A repository's drop handling, with its working row: the workspace that shows it registers it. */
export type DropTarget = {
  /** For the pair's actions and the current branch's name. */
  bench: Workbench;
  /** The working row's element; null while it is not in the document. */
  row: () => HTMLElement | null;
  /** Something was dropped on `at` at a point in the window, and the pair has actions. */
  drop: (source: DragSource, at: DropAt, x: number, y: number) => void;
};

/**
 * Part of the window that shows names: what takes a drop at a point in the window, or null.
 * The contract every surface keeps (the working row's rectangle too): a surface answers null
 * for a point outside its visible box or while inert. It is asked for every point in the
 * window, not only for points over it.
 */
export type DropSurface = { hit: (x: number, y: number) => DropAt | null };

/**
 * During a drag, whether each element asked of is inside an inert part of the window, as
 * first asked: so a move costs no `closest("[inert]")`. Forgotten when anything in the
 * window turns inert or live again (watched only while a drag is under way), and before the
 * drop's own last ask. Null when no drag is under way: asked afresh each time.
 */
let inertSeen: Map<Element, boolean> | null = null;
/** During a drag, what forgets `inertSeen` when anything turns inert or live; null otherwise. */
let inertWatch: MutationObserver | null = null;

/** Whether `el` is inside an inert part of the window (under an open diff or a dialog): what every surface checks. */
export function inertNow(el: Element): boolean {
  if (inertSeen === null) return el.closest("[inert]") !== null;
  let inert = inertSeen.get(el);
  if (inert === undefined) {
    inert = el.closest("[inert]") !== null;
    inertSeen.set(el, inert);
  }
  return inert;
}

/** Each repository's drop target (its working row and drop handling), as its workspace registered it. */
const targets = new Map<RepoId, DropTarget>();
/** Each repository's surfaces that show names, in the order they registered (the order they are asked in). */
const surfaces = new Map<RepoId, DropSurface[]>();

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
  drop: (source: DragSource, at: DropAt, x: number, y: number) => void,
): void {
  const onDrop = useRef(drop);
  onDrop.current = drop;
  useEffect(
    () => setDropTarget(repoId, { bench, row: () => row.current, drop: (source, at, x, y) => onDrop.current(source, at, x, y) }),
    [repoId, bench, row],
  );
}

/** Adds `surface` to those of `repoId`, asked after those before it; returns the function that removes it. */
export function addDropSurface(repoId: RepoId, surface: DropSurface): () => void {
  surfaces.set(repoId, [...(surfaces.get(repoId) ?? []), surface]);
  return () => {
    const left = (surfaces.get(repoId) ?? []).filter((s) => s !== surface);
    if (left.length > 0) surfaces.set(repoId, left);
    else surfaces.delete(repoId);
  };
}

/**
 * What is at a point in the window, as the surfaces of `repoId` answer: the working row
 * first (inside its rectangle, and not inert under an open diff), then each surface in order.
 */
export function dropAt(repoId: RepoId, x: number, y: number): DropAt | null {
  const row = targets.get(repoId)?.row();
  const box = row?.getBoundingClientRect();
  if (box !== undefined && x >= box.left && x < box.right && y >= box.top && y < box.bottom && !inertNow(row!)) return WORKING;
  for (const surface of surfaces.get(repoId) ?? []) {
    const at = surface.hit(x, y);
    if (at !== null) return at;
  }
  return null;
}

/** The working row as a drop target: one object, compared by kind. */
const WORKING: DropAt = { kind: "Working" };

/** Whether two answers name the same target: kind and name. */
function same(a: DropAt | null, b: DropAt | null): boolean {
  if (a === null || b === null) return a === b;
  if (a.kind !== b.kind) return false;
  return a.kind === "Working" || a.name === (b as { name: string }).name;
}

/** Whether `at` takes a drop of `source`: not the dragged branch itself, and the pair has actions. */
function offers(repoId: RepoId, source: DragSource, at: DropAt): boolean {
  const target = targets.get(repoId);
  if (target === undefined) return false;
  if (at.kind === "Branch" && source.kind === "Ref" && source.target.kind === "Local" && source.target.name === at.name) return false;
  return dropEntries(target.bench, source, busyTitle(repoId), at).length > 0;
}

/** Whether the reference `source` drags is still in `refs` (commits and runs always are; null refs: not known, so yes). */
function listed(source: DragSource, refs: Refs_Serialize | null): boolean {
  if (source.kind !== "Ref" || refs === null) return true;
  const t = source.target;
  if (t.kind === "Local") return refs.locals.some((b) => b.name === t.name);
  if (t.kind === "Remote") return refs.remotes.some((b) => b.name === t.name);
  if (t.kind === "Tag") return refs.tags.some((b) => b.name === t.name);
  return true;
}

/** The working row and the current branch's name show the ghost of the pair's first action. */
const ghostly = (at: DropAt | null) => at !== null && (at.kind === "Working" || (at.kind === "Branch" && at.current));

/** A drag as the working row, the names and the chip draw it. */
export type Drag = {
  /** The repository the drag is in. */
  repoId: RepoId;
  /** What is dragged. */
  source: DragSource;
  /** X, on one line. */
  name: string;
  /** B, the current branch, on one line. */
  branch: string;
  /** The pair with the current branch has actions: the working row reacts to the drag. */
  offered: boolean;
  /** The target under the pointer that takes the drop; null when there is none. */
  over: DropAt | null;
};

/** The drag under way, in any repository; null when there is none. Replaced, never changed in place. */
let drag: Drag | null = null;
/** What follows the drag (`subscribeDrag`). */
const listeners = new Set<() => void>();

/** Sets the drag and tells every follower: only when it starts, changes target or offer, or ends. */
function setDrag(next: Drag | null) {
  drag = next;
  for (const l of [...listeners]) l();
}

/** The drag now, in any repository; null when there is none. */
export function currentDrag(): Drag | null {
  return drag;
}

/** Calls `listener` whenever the drag changes (starts, changes target, ends), in any repository. */
export function subscribeDrag(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The drag in `repoId`, rendering when it starts, changes target, and ends. */
export function useDrag(repoId: RepoId): Drag | null {
  const get = useCallback(() => (drag?.repoId === repoId ? drag : null), [repoId]);
  return useSyncExternalStore(subscribeDrag, get);
}

/** Whether a drag in `repoId` offers the working row; renders only when that answer changes, not on a target change. */
export function useDragOffers(repoId: RepoId): boolean {
  const get = useCallback(() => drag?.repoId === repoId && drag.offered, [repoId]);
  return useSyncExternalStore(subscribeDrag, get);
}

/** The chip, while it is in the document; it is moved by its style. */
let chip: HTMLElement | null = null;
/** The pointer's last position in the window during a press: where the chip is and where the surfaces are asked again. */
let pointer = { x: 0, y: 0 };

/** Moves the chip to 12 px right of and below the pointer, by its style: no render. */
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
  /** What the surfaces last answered, whether or not it takes the drop. */
  at: DropAt | null;
  /** Set once it is a drag: the body's text selection before it. */
  started: { userSelect: string; webkitUserSelect: string } | null;
  stop: () => void;
};

/** The press being watched; null when none. */
let press: Press | null = null;

/**
 * Watches a press that may become a drag of what `source` names (asked once, after the
 * button and keys are checked; null: nothing here is dragged). `capture` takes the pointer
 * once it is a drag. True when the press is watched: its `mousedown`'s default is then
 * cancelled, focus included.
 */
export function watchPress(repoId: RepoId, e: PointerEvent, capture: Element, source: () => DragSource | null): boolean {
  if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return false;
  // Before the first references read (a tab just shown) the pair's names are not known: nothing is dragged.
  if (targets.get(repoId)?.bench.refs() === null) return false;
  const what = source();
  if (what === null) return false;
  // A press whose pointer-up never came ends here; this press's own click is not stopped.
  end("cancel");
  unswallow?.();
  unwait?.();
  const p: Press = { repoId, pointerId: e.pointerId, x: e.clientX, y: e.clientY, capture, source: what, at: null, started: null, stop: () => {} };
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
  // A right-click during a drag: its own menu opens, and the drag ends, so two menus never follow each other.
  const context = () => {
    if (p.started !== null) end("held");
  };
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
  window.addEventListener("contextmenu", context, true);
  // A wheel scroll during a drag (a scroll event does not bubble: caught on its way down)
  // moves the names under a still pointer: the target is asked again.
  const scrolled = () => {
    if (p.started !== null) redoDropTarget(p.repoId);
  };
  window.addEventListener("scroll", scrolled, true);
  p.stop = () => {
    window.removeEventListener("scroll", scrolled, true);
    window.removeEventListener("mousedown", mouse, true);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
    window.removeEventListener("blur", blur);
    window.removeEventListener("contextmenu", context, true);
  };
  press = p;
  return true;
}

/** A move of press `p`'s pointer: past `THRESHOLD` it becomes a drag; during a drag the surfaces are asked, then the chip is placed. */
function moved(p: Press, e: PointerEvent) {
  pointer = { x: e.clientX, y: e.clientY };
  if (p.started === null) {
    if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < THRESHOLD) return;
    start(p);
  }
  const d = drag;
  // The surfaces read their boxes before the chip's style is written, so no move forces a
  // style recalculation between a write and the reads.
  const at = d === null ? null : dropAt(p.repoId, e.clientX, e.clientY);
  placeChip();
  if (d === null) return;
  retarget(p, d, at);
}

/** The surfaces answered `at` for the drag `d` of press `p`: its target follows when that changed. */
function retarget(p: Press, d: Drag, at: DropAt | null) {
  if (same(at, p.at)) return;
  p.at = at;
  const over = at !== null && offers(p.repoId, p.source, at) ? at : null;
  if (same(over, d.over)) return;
  setDrag({ ...d, over });
  if (ghostly(over) !== ghostly(d.over)) showGhost(p.repoId, ghostly(over) ? (firstEnabled(p) ?? null) : null);
}

/**
 * Asks the surfaces of `repoId` again what is at the pointer's last position, during a drag
 * there: the names under a still pointer moved (a fold opened from the keyboard, a wheel
 * scroll), so the mark follows at once, not at the next move. Nothing when no drag is under
 * way there; never called per pointer move.
 */
export function redoDropTarget(repoId: RepoId): void {
  const p = press;
  const d = drag;
  if (p === null || p.repoId !== repoId || p.started === null || d === null) return;
  retarget(p, d, dropAt(repoId, pointer.x, pointer.y));
}

/**
 * Press `p` becomes a drag: the pointer captured, the body's text selection off, inert parts
 * remembered and watched, and the drag set, with the names it shows put through `oneLine`.
 */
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
  inertSeen = new Map();
  if (typeof MutationObserver !== "undefined") {
    // Something turned inert or live (a dialog opened, a diff closed): asked again, and the
    // target under the still pointer with it.
    inertWatch = new MutationObserver(() => {
      inertSeen?.clear();
      redoDropTarget(p.repoId);
    });
    inertWatch.observe(document.body, { attributes: true, attributeFilter: ["inert"], subtree: true });
  }
  const target = targets.get(p.repoId);
  setDrag({
    repoId: p.repoId,
    source: p.source,
    name: oneLine(dragName(p.source)),
    branch: oneLine(headName(target?.bench.refs()?.head)),
    offered: offers(p.repoId, p.source, WORKING),
    over: null,
  });
}

/** The ghost of the pair's first action that is not disabled, as things are now. */
function firstEnabled(p: Press) {
  const target = targets.get(p.repoId);
  if (!target) return null;
  return pairEntries(target.bench, p.source, busyTitle(p.repoId)).find((a) => !a.disabled)?.ghost;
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
  inertWatch?.disconnect();
  inertWatch = null;
  // The drop's own ask sees the window as it is now.
  inertSeen = null;
  const body = document.body.style;
  body.userSelect = p.started.userSelect;
  body.setProperty("-webkit-user-select", p.started.webkitUserSelect);
  const d = drag;
  setDrag(null);
  if (how === "held") swallowAfterRelease(p.pointerId);
  else swallowNextClick();
  const target = targets.get(p.repoId);
  // Asked again where it was released, and taken only when it is the target marked: a drop
  // acts on what the person sees marked, never on a name that moved under the pointer unmarked.
  const asked = how === "up" && d !== null && target ? dropAt(p.repoId, x, y) : null;
  const at = asked !== null && d !== null && same(asked, d.over) ? asked : null;
  if (at !== null && offers(p.repoId, p.source, at)) {
    // The drop menu takes the ghost over (its first item has the focus); another branch has none.
    if (!ghostly(at)) showGhost(p.repoId, null);
    target!.drop(p.source, at, x, y);
  } else showGhost(p.repoId, null);
}

/**
 * The references of `repoId` were read (`refs`): a drag there whose reference is gone ends, as
 * Escape ends it; otherwise whether the working row and the target under the pointer take the
 * drop is decided again.
 */
export function dragRefsRead(repoId: RepoId, refs: Refs_Serialize): void {
  const p = press;
  const d = drag;
  if (p === null || p.repoId !== repoId || p.started === null || d === null) return;
  if (!listed(p.source, refs)) return end("held");
  const offered = offers(repoId, p.source, WORKING);
  const over = p.at !== null && offers(repoId, p.source, p.at) ? p.at : null;
  if (offered === d.offered && same(over, d.over)) return;
  setDrag({ ...d, offered, over });
  if (ghostly(over) !== ghostly(d.over)) showGhost(repoId, ghostly(over) ? (firstEnabled(p) ?? null) : null);
}

/** Stops the click-stopping under way (`swallowNextClick`); null when none. */
let unswallow: (() => void) | null = null;
/** Stops the wait for a release (`swallowAfterRelease`); null when none. */
let unwait: (() => void) | null = null;

/** Starts stopping the next click once `pointerId` is released; the next press ends the wait. */
export function swallowAfterRelease(pointerId: number) {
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
export function swallowNextClick() {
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
