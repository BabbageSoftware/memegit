/**
 * The one stack of modal layers (`Modal`): the credential prompt and its withdrawn
 * notice (rank prompt), the confirmation (rank confirm), and the dialogs (rank dialog: among
 * them settings, clone, the branch name dialog, the remote, worktree, rebase, pull request
 * and git flow dialogs, and the palette). It is the single source of truth for which layer
 * is on top:
 *
 * - The top layer is the open layer of the highest rank (prompt > confirmation >
 *   dialog); among layers of one rank, the one opened last.
 * - Everything else in the page is inert while any layer is open: every child of
 *   `document.body` that is not the top layer (the app root with its terminal, menus,
 *   panes and status bar, and every lower layer). An element marked `data-mg-above-layers`
 *   (the status bar's running indicator, whose Cancel must stay reachable, and the
 *   notification cards) is left alone, and so is a child another module made inert. Every
 *   layer keeps its box clear of the status bar (`CLEAR_OF_STATUS_BAR` in `bars.ts`), so a
 *   press meant for it never lands on the indicator.
 * - Keys are handled on the document in the capture phase while a layer is open, before
 *   any listener on an element sees them (a capture listener on the window, such as the
 *   drag's or the hover card's, sees them first, and so does one on the document added
 *   before it, such as the open inbox's), so Escape and the Tab trap work even when
 *   focus has fallen to the page. A key aimed at anything outside the top layer is
 *   swallowed. Escape calls the top layer's `onEscape`, if it has one: a layer without one
 *   ignores it. Tab and Shift+Tab move round the layer's own stops. A key during an input
 *   method's composition is left to the input method.
 * - A press outside the dialog box, on the scrim, closes nothing (`Modal` keeps focus where
 *   it was).
 * - When a layer closes with focus inside it or nowhere (on the page, gone, or inert),
 *   focus goes back to what had it when the layer opened (if that is still in the page and
 *   not inert); failing that, the layer now on top, if any, takes it at its `initialFocus`.
 *   Focus already on something live outside the layer (a notification card, say) stays.
 *   A layer may forbid returning focus into a text field (the credential prompt, closed
 *   without the person's answer).
 *
 * Each layer is armed `ARMING_MS` after it comes on top (`armed`). The layers that check it
 * (the confirmation's danger action, the credential prompt's Send, the pull request merge)
 * do nothing before then, so a key or click meant for something else never acts on them.
 */

/** A layer's rank: a prompt is above a confirmation, which is above a dialog. */
export type Rank = "dialog" | "confirm" | "prompt";

/** Each rank's height; a higher number is on top. */
const RANK: Record<Rank, number> = { dialog: 1, confirm: 2, prompt: 3 };

/** How long a layer that has come on top stays unarmed (`armed` false), for the layers that check it. */
export const ARMING_MS = 400;

/** What a layer gives the stack: its element and its focus and key handling. */
export type LayerHooks = {
  /** The element that holds the layer (its scrim); a direct child of `document.body`. */
  element: () => HTMLElement | null;
  /**
   * Where focus starts, and where it goes when the layer is on top again and the closed layer's
   * focus could not go back.
   */
  initialFocus: () => HTMLElement | null;
  /** Escape while on top. */
  onEscape?: () => void;
  /**
   * Every key aimed at the layer or the page while on top, before Escape and Tab; returns true
   * when it took the key.
   */
  onKey?: (e: KeyboardEvent) => boolean;
  /** Where focus returns when the layer closes; default: what had it when it opened. */
  returnFocus?: () => HTMLElement | null;
  /** Whether focus may return into a text field when it closes; default true. */
  mayReturnToEditable?: () => boolean;
};

/**
 * An open layer: its rank, the element focused before it opened, its hooks, and when it last
 * came on top (null until it first does; a layer pushed below keeps that time, so `armed`
 * also checks that it is on top).
 */
type Layer = { id: number; rank: number; before: HTMLElement | null; hooks: LayerHooks; topSince: number | null };

/** The open layers, in the order they opened. */
let stack: Layer[] = [];
/** The id the next layer gets. */
let nextId = 1;
/** The layer on top as last published; null when none is open. */
let topId: number | null = null;
/** Who follows the top layer (`subscribeLayers`): told when it changes. */
const listeners = new Set<() => void>();
/** Elements this module made inert; only these are ever made live again. */
const marked = new Set<Element>();
/** Re-applies inertness when `document.body` gains or loses a child while a layer is open. */
let observer: MutationObserver | null = null;
/** The document's key listener and the observer are in place. */
let watching = false;

/** The open layer of the highest rank; within a rank, the one opened last. */
function computeTop(): Layer | null {
  let top: Layer | null = null;
  for (const l of stack) if (!top || l.rank >= top.rank) top = l;
  return top;
}

/** Whether `el` takes typed text. */
export function editable(el: Element): boolean {
  if (el instanceof HTMLInputElement) return !["button", "checkbox", "radio", "submit", "reset", "image", "file", "color", "range"].includes(el.type);
  return el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || (el instanceof HTMLElement && el.isContentEditable);
}

/** Whether focus may go to `el`: still in the page and not under an inert element. */
export function reachable(el: HTMLElement | null): el is HTMLElement {
  return el !== null && el.isConnected && el.closest("[inert]") === null;
}

/**
 * Makes every child of `document.body` inert except the top layer's element, those marked above
 * layers and those another module made inert; makes live again what it made inert before and
 * no longer should be.
 */
function applyInert() {
  const top = stack.length > 0 ? topLayerRecord() : null;
  const topEl = top?.hooks.element() ?? null;
  const want = new Set<Element>();
  if (top && typeof document !== "undefined") {
    for (const child of [...document.body.children]) {
      if (child === topEl || child.hasAttribute("data-mg-above-layers")) continue;
      if (child.hasAttribute("inert") && !marked.has(child)) continue;
      want.add(child);
    }
  }
  for (const el of [...marked]) {
    if (!want.has(el)) {
      el.removeAttribute("inert");
      marked.delete(el);
    }
  }
  for (const el of want) {
    if (!marked.has(el)) {
      el.setAttribute("inert", "");
      marked.add(el);
    }
  }
}

/** The record of the layer on top as published. */
function topLayerRecord(): Layer | null {
  return stack.find((l) => l.id === topId) ?? null;
}

/**
 * Works out the top layer after the stack changed: stamps when a new one came on top, applies
 * inertness, and tells the followers when the top changed.
 */
function publish() {
  const top = computeTop();
  const changed = (top?.id ?? null) !== topId;
  topId = top?.id ?? null;
  if (changed && top) top.topSince = Date.now();
  applyInert();
  watch(stack.length > 0);
  if (changed) for (const l of [...listeners]) l();
}

/**
 * Adds (or removes) the document's capture key listener and the body observer, while any layer is
 * open.
 */
function watch(on: boolean) {
  if (typeof document === "undefined") return;
  if (on === watching) return;
  watching = on;
  if (on) {
    document.addEventListener("keydown", onKeyDown, true);
    if (typeof MutationObserver !== "undefined") {
      observer = new MutationObserver(() => applyInert());
      observer.observe(document.body, { childList: true });
    }
  } else {
    document.removeEventListener("keydown", onKeyDown, true);
    observer?.disconnect();
    observer = null;
  }
}

/** The places Tab stops at in `root`, in order: one per radio group (its checked radio). */
function tabStops(root: HTMLElement): HTMLElement[] {
  const all = [
    ...root.querySelectorAll<HTMLElement>(
      "button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])",
    ),
  ].filter((el) => el.closest("[hidden]") === null);
  const groups = new Map<string, HTMLInputElement[]>();
  for (const el of all) {
    if (el instanceof HTMLInputElement && el.type === "radio" && el.name) groups.set(el.name, [...(groups.get(el.name) ?? []), el]);
  }
  return all.filter((el) => {
    if (!(el instanceof HTMLInputElement) || el.type !== "radio" || !el.name) return true;
    const group = groups.get(el.name)!;
    return (group.find((r) => r.checked) ?? group[0]) === el;
  });
}

/** The keys while a layer is open: see the file's comment. */
function onKeyDown(e: KeyboardEvent) {
  const top = topLayerRecord();
  const root = top?.hooks.element();
  if (!top || !root) return;
  const target = e.target instanceof Node ? e.target : null;
  const inside = target !== null && root.contains(target);
  const onPage = target === document.body || target === document.documentElement || target === document;
  if (!inside && !onPage) {
    // Aimed at something under the top layer: it goes nowhere.
    e.preventDefault();
    e.stopPropagation();
    return;
  }
  if (top.hooks.onKey?.(e)) return;
  // A key of an input method's composition is the input method's: Escape cancels the
  // composition, not the dialog, and Tab stays where it is.
  if (e.isComposing || e.keyCode === 229) return;
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    top.hooks.onEscape?.();
  } else if (e.key === "Tab") {
    e.preventDefault();
    e.stopPropagation();
    const stops = tabStops(root);
    if (stops.length === 0) return;
    const at = stops.indexOf(document.activeElement as HTMLElement);
    const next = at < 0 ? (e.shiftKey ? stops.length - 1 : 0) : (at + (e.shiftKey ? -1 : 1) + stops.length) % stops.length;
    stops[next].focus();
  } else if (!inside) {
    e.preventDefault();
    e.stopPropagation();
  }
}

/** Opens a layer; returns a function that closes it. */
export function openLayer(rank: Rank, hooks: LayerHooks): { id: number; close: () => void } {
  const active = typeof document !== "undefined" ? document.activeElement : null;
  const layer: Layer = {
    id: nextId++,
    rank: RANK[rank],
    before: active instanceof HTMLElement && active !== document.body ? active : null,
    hooks,
    topSince: null,
  };
  stack = [...stack, layer];
  publish();
  if (topId === layer.id) focusInside(layer, true);
  return { id: layer.id, close: () => closeLayer(layer) };
}

/**
 * Focuses `layer`'s `initialFocus`, unless focus is inside it already, or the target is
 * unreachable or (not allowed) a text field.
 */
function focusInside(layer: Layer, allowEditable: boolean) {
  const root = layer.hooks.element();
  if (root && document.activeElement && root.contains(document.activeElement) && document.activeElement !== root) return;
  const first = layer.hooks.initialFocus();
  if (reachable(first) && (allowEditable || !editable(first))) first.focus();
}

/**
 * Takes `layer` off the stack and places the focus as the file's comment says; nothing if it is
 * closed already.
 */
function closeLayer(layer: Layer) {
  if (!stack.includes(layer)) return;
  const root = layer.hooks.element();
  const active = document.activeElement;
  const stranded =
    !active || active === document.body || !active.isConnected || (root?.contains(active) ?? false) || active.closest("[inert]") !== null;
  const allowEditable = layer.hooks.mayReturnToEditable?.() ?? true;
  const back = layer.hooks.returnFocus ? layer.hooks.returnFocus() : layer.before;
  stack = stack.filter((l) => l !== layer);
  publish();
  if (!stranded) return;
  if (reachable(back) && (allowEditable || !editable(back))) {
    back.focus();
    return;
  }
  if (active instanceof HTMLElement && active !== document.body) active.blur();
  const top = topLayerRecord();
  if (top) focusInside(top, allowEditable);
}

/** The id of the layer on top; null when none is open. */
export function topLayer(): number | null {
  return topId;
}

/** Whether layer `id` came on top at least `ARMING_MS` ago. */
export function armed(id: number): boolean {
  const layer = stack.find((l) => l.id === id);
  return layer !== undefined && layer.id === topId && layer.topSince !== null && Date.now() - layer.topSince >= ARMING_MS;
}

/** Follows the top layer; returns the function that stops. */
export function subscribeLayers(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}
