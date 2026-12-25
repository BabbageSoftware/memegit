/**
 * The one store of notifications: what is added, the same failure again, the limit,
 * unread and read, a dismissed card against a removed notification, and an action
 * withdrawn or forgotten with its repository.
 */
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  addNotification,
  clearAll,
  dismissCard,
  forgetRepo,
  hasAction,
  markAllRead,
  MAX_NOTIFICATIONS,
  notifications,
  removeNotification,
  setRepoNames,
  takeAction,
  withdrawAction,
} from "./store";
import type { NoticeAction } from "./store";

beforeEach(() => {
  clearAll();
  setRepoNames(new Map());
  vi.useFakeTimers();
  vi.setSystemTime(1_000);
});
afterEach(() => vi.useRealTimers());

const error = (message: string, over: Partial<Parameters<typeof addNotification>[0]> = {}) =>
  addNotification({ kind: "error", message, detail: null, ...over });

test("a notification is kept with its kind, words, time, log entry and repository; newest first", () => {
  setRepoNames(new Map([[3, "app"]]));
  const offer: NoticeAction = { label: "Force push…", repoId: 3, run: () => {} };
  error("push refused", { detail: "! [rejected]", logEntry: 12, action: offer });
  vi.setSystemTime(2_000);
  addNotification({ kind: "info", message: "Undone: Stage a", detail: null });
  const [info, failure] = notifications();
  expect(info).toMatchObject({ kind: "info", message: "Undone: Stage a", at: 2_000, count: 1, unread: true, card: true, leaves: true, repoId: null, repoName: null });
  expect(failure).toMatchObject({
    kind: "error",
    message: "push refused",
    detail: "! [rejected]",
    logEntry: 12,
    action: offer,
    repoId: 3,
    repoName: "app",
    at: 1_000,
    count: 1,
    unread: true,
    card: true,
    leaves: false,
  });
  // Information may be told not to leave by itself (the startup notices).
  addNotification({ kind: "info", message: "shell", detail: "why", leaves: false });
  expect(notifications()[0].leaves).toBe(false);
});

test("the same failure while unread is counted, moves to the top and raises its card again", () => {
  const first = error("disk full", { detail: "ENOSPC" });
  error("other");
  dismissCard(first);
  vi.setSystemTime(5_000);
  const offer: NoticeAction = { label: "Retry", repoId: null, run: () => {} };
  const again = error("disk full", { detail: "ENOSPC", logEntry: 7, action: offer });
  expect(again).toBe(first);
  expect(notifications().map((n) => n.message)).toEqual(["disk full", "other"]);
  expect(notifications()[0]).toMatchObject({ count: 2, card: true, at: 5_000, logEntry: 7, action: offer });
  // Another detail is another failure.
  error("disk full", { detail: "EIO" });
  expect(notifications()).toHaveLength(3);
  // Once read, the same failure is a new notification.
  markAllRead();
  error("other");
  expect(notifications().map((n) => [n.message, n.count])).toEqual([
    ["other", 1],
    ["disk full", 1],
    ["disk full", 2],
    ["other", 1],
  ]);
  // Information follows the same rule, and is never merged with an error.
  addNotification({ kind: "info", message: "other", detail: null });
  expect(notifications()).toHaveLength(5);
});

test("only the newest 50 are kept", () => {
  expect(MAX_NOTIFICATIONS).toBe(50);
  for (let i = 1; i <= 53; i++) error(`failure ${i}`);
  expect(notifications()).toHaveLength(50);
  expect(notifications()[0].message).toBe("failure 53");
  expect(notifications()[49].message).toBe("failure 4");
});

test("over 50, the oldest read one goes first, then unread information; an unread error only when all are unread errors", () => {
  // A read one goes before an unread error, however old.
  error("read long ago");
  markAllRead();
  const kept = error("unread, card showing");
  for (let i = 1; i <= 49; i++) error(`newer ${i}`);
  expect(notifications()).toHaveLength(50);
  expect(notifications().some((n) => n.message === "read long ago")).toBe(false);
  expect(notifications().some((n) => n.id === kept)).toBe(true);

  // Unread information goes before an unread error.
  clearAll();
  const error1 = error("the oldest, an unread error");
  for (let i = 1; i <= 55; i++) addNotification({ kind: "info", message: `Undone: ${i}`, detail: null });
  expect(notifications()).toHaveLength(50);
  expect(notifications()[49].id).toBe(error1);
  expect(notifications()[48].message).toBe("Undone: 7");
});

test("with 50 unread errors, new information is kept and the oldest error goes (B123)", () => {
  for (let i = 1; i <= 50; i++) error(`failure ${i}`);
  const info = addNotification({ kind: "info", message: "Undone: Stage a.txt", detail: null });
  expect(notifications()).toHaveLength(50);
  expect(notifications()[0].id).toBe(info);
  expect(notifications()[0].card).toBe(true);
  expect(notifications().some((n) => n.message === "failure 1")).toBe(false);
});

test("everything is unread until the inbox marks it read", () => {
  error("a");
  addNotification({ kind: "info", message: "b", detail: null });
  expect(notifications().every((n) => n.unread)).toBe(true);
  markAllRead();
  expect(notifications().some((n) => n.unread)).toBe(false);
});

test("dismissing a card keeps the notification; removing it deletes it", () => {
  const a = error("a");
  const b = error("b");
  dismissCard(a);
  expect(notifications().map((n) => [n.message, n.card])).toEqual([
    ["b", true],
    ["a", false],
  ]);
  removeNotification(b);
  expect(notifications().map((n) => n.message)).toEqual(["a"]);
  clearAll();
  expect(notifications()).toEqual([]);
});

test("an action withdrawn, taken, or whose repository is forgotten loses its button everywhere", () => {
  const offer: NoticeAction = { label: "Force push…", repoId: 3, run: () => {} };
  const other: NoticeAction = { label: "Force push…", repoId: 4, run: () => {} };
  const a = error("a", { action: offer });
  error("b", { action: other });
  expect(hasAction(offer)).toBe(true);
  withdrawAction(offer);
  expect(hasAction(offer)).toBe(false);
  // The notification stays, with its card: only the offer went.
  expect(notifications().find((n) => n.id === a)).toMatchObject({ action: null, card: true });

  forgetRepo(4);
  expect(hasAction(other)).toBe(false);
  expect(notifications()).toHaveLength(2);

  // Taking an action (its run's `dismiss`) drops the button and the card, and keeps the entry.
  const retry: NoticeAction = { label: "Retry", repoId: null, run: () => {} };
  const c = error("c", { action: retry });
  takeAction(c);
  expect(notifications().find((n) => n.id === c)).toMatchObject({ action: null, card: false });
  expect(hasAction(retry)).toBe(false);
});

test("information about a repository's view shows its card only while that tab is active (B191)", async () => {
  const { setActiveRepo } = await import("./store");
  const { notifyInfo } = await import("../oplog/Notice");
  setRepoNames(new Map([[1, "alpha"], [2, "beta"]]));
  setActiveRepo(1);
  notifyInfo("Showing all commits to show this one.", null, 1);
  expect(notifications()[0]).toMatchObject({ repoId: 1, repoName: "alpha", card: true });
  // Another tab now: the card goes, the notification stays in the inbox under alpha.
  setActiveRepo(2);
  expect(notifications()[0]).toMatchObject({ repoId: 1, card: false, unread: true });
  // Said by a tab that is not shown (a hidden graph): no card, named in the inbox.
  notifyInfo("That commit is older than the newest 1,000 commits loaded.", null, 1);
  expect(notifications()[0]).toMatchObject({ repoId: 1, card: false });
  // Back on alpha: a card that went does not come back by itself.
  setActiveRepo(1);
  expect(notifications().every((n) => !n.card)).toBe(true);
  // Information with no repository is shown whatever tab is active.
  notifyInfo("Undone: Stage a");
  setActiveRepo(2);
  expect(notifications()[0]).toMatchObject({ repoId: null, card: true });
  setActiveRepo(null);
});
