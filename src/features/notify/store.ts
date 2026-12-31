/**
 * The one store of notifications, shown in three places: toast cards in the bottom-right
 * (`Toasts`), the status bar's newest result (`StatusBar`) and the inbox under the bell
 * (`Inbox`). `oplog/Notice.tsx` keeps the app's names for adding to it (`notifyError`,
 * `notifyInfo`, …) as thin calls into this module.
 *
 * A notification is kept for the session, newest first, at most {@link MAX_NOTIFICATIONS}.
 * When more arrive, read ones go first and an unread error last (`bounded`).
 * Dismissing its card (`dismissCard`) does not delete it: it stays in the inbox until the
 * inbox removes it or clears all. The same notification again while it is unread (the same
 * kind, message, detail and repository) is not a second one: it moves to the top, its count
 * goes up and its card is raised again (unless it is about a view not shown now).
 *
 * What a notification may carry: a message and a detail, both shown as text only (the card
 * passes them through `visibleText`, the status bar the message through `oneLine`); a link
 * to its operation log entry; at most two offers (`action` and `also`), each a button whose
 * label the caller writes; and its repository's name.
 *
 * Nothing here is saved: a restart starts empty.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";

/** How many notifications are kept; the oldest read ones go first (`bounded`). */
export const MAX_NOTIFICATIONS = 50;

/** Something the person can do about a notification: a button on it. */
export type NoticeAction = {
  /** The button's text, written by the caller and shown as given. */
  label: string;
  /** The repository it acts on (its button goes with its tab), or null for none. */
  repoId: RepoId | null;
  /** Runs when pressed; `dismiss` says the offer is done: its button and its card go. */
  run: (dismiss: () => void) => void;
};

/** `error`: a failure, drawn with a cross, its card staying by default; `info`: information, drawn with a dot, its card leaving by itself by default. */
export type NotificationKind = "error" | "info";

/** One notification as the store keeps it; replaced, never changed in place, when anything about it changes. */
export type Notification = {
  /** Unique in the session, counting up from 1. */
  id: number;
  /** Error or information. */
  kind: NotificationKind;
  /** Shown as text only, never as HTML. */
  message: string;
  /** Git's output, or the core's reason; shown as text only. */
  detail: string | null;
  /** The operation log entry of the failed command, when one ran. */
  logEntry: number | null;
  /** The button it offers, or null. */
  action: NoticeAction | null;
  /**
   * A second offer, shown after `action`: a clone that failed as `SignInFailed` offers
   * `Connect…` and still its "Edit and try again…", so the address is not typed again.
   */
  also: NoticeAction | null;
  /** The repository it is about, when known (its action's), and that tab's name then. */
  repoId: RepoId | null;
  /** That tab's name when it was added, or null; repository text, shown through `oneLine`. */
  repoName: string | null;
  /** When it was raised last (`Date.now()`). */
  at: number;
  /** How many times it was raised while unread. */
  count: number;
  /** Not yet seen: set when added, cleared while the inbox is open or when the status bar's popover dismisses it. */
  unread: boolean;
  /** Whether its toast card shows (false once dismissed or once it left by itself). */
  card: boolean;
  /** Whether its card leaves by itself (`NewNotification.leaves`; by default information does and an error does not). */
  leaves: boolean;
  /**
   * Whether it is about its repository's view (the graph's information): its card shows
   * only while that repository's tab is the active one.
   */
  whileShown: boolean;
  /**
   * Whether the status bar may show it in place of the last step's receipt; false where the
   * caller asks, among them an auto fetch failure, which the status bar says in words of its
   * own.
   */
  inStatusBar: boolean;
};

/** What a caller hands `addNotification`; the fields mean what `Notification`'s do. */
export type NewNotification = {
  /** Error or information. */
  kind: NotificationKind;
  /** The sentence shown; text only. */
  message: string;
  /** Git's output or the core's reason, or null; text only. */
  detail: string | null;
  /** The operation log entry of the failed command. Default: none. */
  logEntry?: number | null;
  /** The button it offers. Default: none. */
  action?: NoticeAction | null;
  /** A second button, after `action`. Default: none. */
  also?: NoticeAction | null;
  /** The repository it is about when no action names one (it is then named as its tab is). */
  repoId?: RepoId | null;
  /** Default: information leaves, an error stays. */
  leaves?: boolean;
  /** Default: true. */
  inStatusBar?: boolean;
  /** Default: false. With `repoId`: its card shows only while that tab is the active one. */
  whileShown?: boolean;
};

/** The notifications kept (at most `MAX_NOTIFICATIONS`, none the inbox removed), newest first. */
let list: Notification[] = [];
/** The id the next new notification gets. */
let nextId = 1;
/** The open tabs' names, as last handed in by `setRepoNames`. */
let names: ReadonlyMap<RepoId, string> = new Map();
/** The repository of the active tab, as last handed in by `setActiveRepo`. */
let activeRepo: RepoId | null = null;
/** The renders following the list. */
const listeners = new Set<() => void>();

/** Replaces the list and tells every listener. */
function set(next: Notification[]) {
  list = next;
  for (const l of [...listeners]) l();
}

/** Adds a listener for `useSyncExternalStore`; returns the function that removes it. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** The notifications kept this session (at most `MAX_NOTIFICATIONS`), newest first. */
export function notifications(): readonly Notification[] {
  return list;
}

/** The notifications kept this session, newest first, re-rendering when the list changes. */
export function useNotifications(): readonly Notification[] {
  return useSyncExternalStore(subscribe, notifications);
}

/** The open tabs' names, so a notification about a repository can name it. */
export function setRepoNames(next: ReadonlyMap<RepoId, string>): void {
  names = next;
}

/**
 * Repository `id`'s tab is the active one now: the cards about another repository's view
 * (`whileShown`) go; those notifications stay in the inbox.
 */
export function setActiveRepo(id: RepoId | null): void {
  activeRepo = id;
  update((n) => n.card && n.whileShown && n.repoId !== id, (n) => ({ ...n, card: false }));
}

/** The repository of the tab shown now, as last handed in by `setActiveRepo`; null with none. */
export function shownRepo(): RepoId | null {
  return activeRepo;
}

/** Adds `n`, or raises the same one again while it is unread; returns its id. */
export function addNotification(n: NewNotification): number {
  const logEntry = n.logEntry ?? null;
  const action = n.action ?? null;
  const also = n.also ?? null;
  const at = Date.now();
  const repoId = action?.repoId ?? also?.repoId ?? n.repoId ?? null;
  const whileShown = (n.whileShown ?? false) && repoId !== null;
  // About a view not shown now: kept for the inbox, no card.
  const card = !whileShown || repoId === activeRepo;
  // About another repository, it is another notification, even in the same words.
  const same = list.find((o) => o.unread && o.kind === n.kind && o.message === n.message && o.detail === n.detail && o.repoId === repoId);
  if (same) {
    const raised: Notification = {
      ...same,
      logEntry: logEntry ?? same.logEntry,
      action: action ?? same.action,
      also: action === null ? same.also : also,
      at,
      count: same.count + 1,
      card: card || same.card,
    };
    set([raised, ...list.filter((o) => o !== same)]);
    return same.id;
  }
  const added: Notification = {
    id: nextId++,
    kind: n.kind,
    message: n.message,
    detail: n.detail,
    logEntry,
    action,
    also,
    repoId,
    repoName: repoId === null ? null : (names.get(repoId) ?? null),
    at,
    count: 1,
    unread: true,
    card,
    leaves: n.leaves ?? n.kind === "info",
    whileShown,
    inStatusBar: n.inStatusBar ?? true,
  };
  set(bounded([added, ...list]));
  return added.id;
}

/**
 * `next` (newest first) cut to {@link MAX_NOTIFICATIONS}: the oldest read one goes first,
 * then the oldest unread information; an unread error, whose card may still be up, goes
 * only when every one left is an unread error (then the oldest). The newest, just added,
 * never goes: it has not been shown yet.
 */
function bounded(next: Notification[]): Notification[] {
  const out = [...next];
  while (out.length > MAX_NOTIFICATIONS) {
    const oldest = (pick: (n: Notification) => boolean) => {
      for (let i = out.length - 1; i >= 1; i--) if (pick(out[i])) return i;
      return -1;
    };
    let at = oldest((n) => !n.unread);
    if (at < 0) at = oldest((n) => n.kind === "info");
    if (at < 0) at = out.length - 1;
    out.splice(at, 1);
  }
  return out;
}

/** Replaces each notification `pick` picks by `change` of it; with none picked, the listeners are not told. */
function update(pick: (n: Notification) => boolean, change: (n: Notification) => Notification): void {
  if (!list.some(pick)) return;
  set(list.map((n) => (pick(n) ? change(n) : n)));
}

/**
 * Points notification `id` at log line `logEntry`, quietly (not raised again): the line it
 * pointed at was replaced, as a failure streak of auto fetch replaces its line.
 */
export function setLogEntry(id: number, logEntry: number): void {
  if (!list.some((o) => o.id === id && o.logEntry !== logEntry)) return;
  set(list.map((o) => (o.id === id ? { ...o, logEntry } : o)));
}

/** Its card goes; the notification stays in the inbox. */
export function dismissCard(id: number): void {
  update((n) => n.id === id && n.card, (n) => ({ ...n, card: false }));
}

/** Deletes notification `id` (the inbox's `Dismiss`). */
export function removeNotification(id: number): void {
  if (list.some((n) => n.id === id)) set(list.filter((n) => n.id !== id));
}

/** Deletes every notification. */
export function clearAll(): void {
  if (list.length > 0) set([]);
}

/** Marks every notification read (the inbox was opened). */
export function markAllRead(): void {
  update((n) => n.unread, (n) => ({ ...n, unread: false }));
}

/** Marks notification `id` read. */
export function markRead(id: number): void {
  update((n) => n.id === id && n.unread, (n) => ({ ...n, unread: false }));
}

/** Whether a notification still offers `action` (the same object). */
export function hasAction(action: NoticeAction): boolean {
  return list.some((n) => n.action === action || n.also === action);
}

/** `n` without the offers `gone` picks; its card goes too once it was pressed (`card`) and no offer is left. */
function without(n: Notification, gone: (a: NoticeAction) => boolean, card: boolean): Notification {
  const action = n.action !== null && gone(n.action) ? null : n.action;
  const also = n.also !== null && gone(n.also) ? null : n.also;
  return { ...n, action, also, card: card && action === null && also === null ? false : n.card };
}

/** Whether `n`'s button or its second offer is one `pick` picks. */
const offers = (n: Notification, pick: (a: NoticeAction) => boolean) => (n.action !== null && pick(n.action)) || (n.also !== null && pick(n.also));

/** `action`'s offer no longer holds: its button goes from every view. */
export function withdrawAction(action: NoticeAction): void {
  const pick = (a: NoticeAction) => a === action;
  update((n) => offers(n, pick), (n) => without(n, pick, false));
}

/**
 * Every offer `pick` picks is done, as if pressed: its button goes, and a card left with no
 * offer goes too (connected through one notice's `Connect…`, every `Connect…` ends).
 */
export function endActions(pick: (a: NoticeAction) => boolean): void {
  update((n) => offers(n, pick), (n) => without(n, pick, true));
}

/** Repository `repoId`'s tab has gone: the buttons acting on it go. */
export function forgetRepo(repoId: RepoId): void {
  const pick = (a: NoticeAction) => a.repoId === repoId;
  update((n) => offers(n, pick), (n) => without(n, pick, false));
}

/**
 * Notification `id`'s action is done (its `dismiss`): its button goes, and its card with it
 * unless another offer is still on it.
 */
export function takeAction(id: number, which: "action" | "also" = "action"): void {
  update(
    (n) => n.id === id,
    (n) => {
      const left = which === "action" ? n.also : n.action;
      return { ...n, [which]: null, card: left === null ? false : n.card };
    },
  );
}

/** Runs notification `id`'s action (or its second offer) once, with the `dismiss` that ends that offer. */
export function runAction(id: number, which: "action" | "also" = "action"): void {
  const action = list.find((n) => n.id === id)?.[which];
  if (!action) return;
  action.run(() => {
    // Only the offer that was pressed: a newer one raised on the same notification stays.
    if (list.some((n) => n.id === id && n[which] === action)) takeAction(id, which);
  });
}
