/**
 * The one stack of modal layers (`Modal`): the credential prompt and its withdrawn
 * notice, the confirmation, and the settings, clone and name dialogs. It is the single
 * source of truth for which layer is on top:
 *
 * - The top layer is the open layer of the highest rank (prompt > confirmation >
 *   dialog); among layers of one rank, the one opened last.
 * - Everything else in the page is inert while any layer is open: every child of
 *   `document.body` that is not the top layer (the app root with its terminal, menus and
 *   panes, and every lower layer). An element marked `data-mg-above-layers` (the progress
 *   display, whose Cancel must stay reachable) is left alone.
 * - Keys are handled at document level while a layer is open, before anything else
 *   sees them, so Escape and the Tab trap work even when focus has fallen to the page.
 *   A key aimed at anything outside the top layer is swallowed.
 * - When a layer closes, focus goes back to what had it when the layer opened (if that
 *   is still in the page and not inert); a layer that comes back on top with focus
 *   outside it takes it again. A layer may forbid returning focus into a text field
 *   (the credential prompt, closed without the person's answer).
 *
 * Each layer is armed `ARMING_MS` after it comes on top: its danger action or Send does
 * nothing before then, so a key or click meant for something else never acts on it.
 */

export type Rank = "dialog" | "confirm" | "prompt";

const RANK: Record<Rank, number> = { dialog: 1, confirm: 2, prompt: 3 };

/** How long a layer that has come on top ignores its danger action or Send. */
export const ARMING_MS = 400;

export type LayerHooks = {
  /** The element that holds the layer (its scrim); a direct child of `document.body`. */
  element: () => HTMLElement | null;
  /** Where focus starts, and goes back to when the layer is on top again. */
  initialFocus: () => HTMLElement | null;
  /** Escape while on top. */
  onEscape?: () => void;
  /** Every key while on top, before Escape and Tab; returns true when it took the key. */
  onKey?: (e: KeyboardEvent) => boolean;
  /** Where focus returns when the layer closes; default: what had it when it opened. */
  returnFocus?: () => HTMLElement | null;
  /** Whether focus may return into a text field when it closes; default true. */
  mayReturnToEditable?: () => boolean;
};

type Layer = { id: number; rank: number; before: HTMLElement | null; hooks: LayerHooks; topSince: number | null };

let stack: Layer[] = [];
let nextId = 1;
let topId: number | null = null;
const listeners = new Set<() => void>();
/** Elements this module made inert; only these are ever made live again. */
const marked = new Set<Element>();
let observer: MutationObserver | null = null;
let watching = false;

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

function topLayerRecord(): Layer | null {
  return stack.find((l) => l.id === topId) ?? null;
}

function publish() {
  const top = computeTop();
  const changed = (top?.id ?? null) !== topId;
  topId = top?.id ?? null;
  if (changed && top) top.topSince = Date.now();
  applyInert();
  watch(stack.length > 0);
  if (changed) for (const l of [...listeners]) l();
}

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

function focusInside(layer: Layer, allowEditable: boolean) {
  const root = layer.hooks.element();
  if (root && document.activeElement && root.contains(document.activeElement) && document.activeElement !== root) return;
  const first = layer.hooks.initialFocus();
  if (reachable(first) && (allowEditable || !editable(first))) first.focus();
}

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

export function subscribeLayers(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}
