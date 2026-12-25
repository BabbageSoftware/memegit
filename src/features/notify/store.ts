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
 * kind, message and detail) is not a second one: it moves to the top, its count goes up
 * and its card is raised again.
 *
 * Nothing here is saved: a restart starts empty.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";

/** How many notifications are kept; the oldest go first. */
export const MAX_NOTIFICATIONS = 50;

/** Something the person can do about a notification: a button on it. */
export type NoticeAction = {
  label: string;
  /** The repository it acts on (its button goes with its tab), or null for none. */
  repoId: RepoId | null;
  /** Runs when pressed; `dismiss` says the offer is done: its button and its card go. */
  run: (dismiss: () => void) => void;
};

export type NotificationKind = "error" | "info";

export type Notification = {
  id: number;
  kind: NotificationKind;
  /** Shown as text only, never as HTML. */
  message: string;
  /** Git's output, or the core's reason; shown as text only. */
  detail: string | null;
  /** The operation log entry of the failed command, when one ran. */
  logEntry: number | null;
  action: NoticeAction | null;
  /** The repository it is about, when known (its action's), and that tab's name then. */
  repoId: RepoId | null;
  repoName: string | null;
  /** When it was raised last (`Date.now()`). */
  at: number;
  /** How many times it was raised while unread. */
  count: number;
  unread: boolean;
  /** Whether its toast card shows (false once dismissed or once it left by itself). */
  card: boolean;
  /** Whether its card leaves by itself (information, except the startup notices). */
  leaves: boolean;
  /**
   * Whether the status bar may show it in place of the last step's receipt; false for an
   * auto fetch failure, which the status bar says in words of its own.
   */
  inStatusBar: boolean;
};

export type NewNotification = {
  kind: NotificationKind;
  message: string;
  detail: string | null;
  logEntry?: number | null;
  action?: NoticeAction | null;
  /** The repository it is about when no action names one (it is then named as its tab is). */
  repoId?: RepoId | null;
  /** Default: information leaves, an error stays. */
  leaves?: boolean;
  /** Default: true. */
  inStatusBar?: boolean;
};

let list: Notification[] = [];
let nextId = 1;
let names: ReadonlyMap<RepoId, string> = new Map();
const listeners = new Set<() => void>();

function set(next: Notification[]) {
  list = next;
  for (const l of [...listeners]) l();
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Every notification of this session, newest first. */
export function notifications(): readonly Notification[] {
  return list;
}

export function useNotifications(): readonly Notification[] {
  return useSyncExternalStore(subscribe, notifications);
}

/** The open tabs' names, so a notification about a repository can name it. */
export function setRepoNames(next: ReadonlyMap<RepoId, string>): void {
  names = next;
}

/** Adds `n`, or raises the same one again while it is unread; returns its id. */
export function addNotification(n: NewNotification): number {
  const logEntry = n.logEntry ?? null;
  const action = n.action ?? null;
  const at = Date.now();
  const repoId = action?.repoId ?? n.repoId ?? null;
  // About another repository, it is another notification, even in the same words.
  const same = list.find((o) => o.unread && o.kind === n.kind && o.message === n.message && o.detail === n.detail && o.repoId === repoId);
  if (same) {
    const raised: Notification = {
      ...same,
      logEntry: logEntry ?? same.logEntry,
      action: action ?? same.action,
      at,
      count: same.count + 1,
      card: true,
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
    repoId,
    repoName: repoId === null ? null : (names.get(repoId) ?? null),
    at,
    count: 1,
    unread: true,
    card: true,
    leaves: n.leaves ?? n.kind === "info",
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

function update(pick: (n: Notification) => boolean, change: (n: Notification) => Notification): void {
  if (!list.some(pick)) return;
  set(list.map((n) => (pick(n) ? change(n) : n)));
}

/** Its card goes; the notification stays in the inbox. */
/**
 * Points notification `id` at log line `logEntry`, quietly (not raised again): the line it
 * pointed at was replaced, as a failure streak of auto fetch replaces its line.
 */
export function setLogEntry(id: number, logEntry: number): void {
  if (!list.some((o) => o.id === id && o.logEntry !== logEntry)) return;
  set(list.map((o) => (o.id === id ? { ...o, logEntry } : o)));
}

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
  return list.some((n) => n.action === action);
}

/** `action`'s offer no longer holds: its button goes from every view. */
export function withdrawAction(action: NoticeAction): void {
  update((n) => n.action === action, (n) => ({ ...n, action: null }));
}

/** Repository `repoId`'s tab has gone: the buttons acting on it go. */
export function forgetRepo(repoId: RepoId): void {
  update((n) => n.action?.repoId === repoId, (n) => ({ ...n, action: null }));
}

/** Notification `id`'s action is done (its `dismiss`): its button and its card go. */
export function takeAction(id: number): void {
  update((n) => n.id === id, (n) => ({ ...n, action: null, card: false }));
}

/** Runs notification `id`'s action once, with the `dismiss` that ends its offer. */
export function runAction(id: number): void {
  const action = list.find((n) => n.id === id)?.action;
  if (!action) return;
  action.run(() => {
    // Only the offer that was pressed: a newer one raised on the same notification stays.
    if (list.some((n) => n.id === id && n.action === action)) takeAction(id);
  });
}
