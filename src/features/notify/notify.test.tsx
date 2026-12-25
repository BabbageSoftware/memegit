/**
 * The toasts in the bottom-right and the inbox under the bell: what shows, what leaves by
 * itself and when, what a dismissal keeps, and how each is reached and closed.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  oplogList: vi.fn(() => Promise.resolve([])),
  clone: vi.fn(),
  opCancel: vi.fn(() => Promise.resolve(null)),
  shellEnvFallback: vi.fn(() => Promise.resolve(null as string | null)),
  promptHelperMissing: vi.fn(() => Promise.resolve(null as string | null)),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { opProgress: quiet, clonePasswordIgnored: quiet, repoGone: quiet, stepsChanged: quiet } };
});

import { Modal } from "../layout/Modal";
import { installContextGuard } from "../menu/contextGuard";
import { checkStartupNotices, clearNotices, notifyError, notifyInfo, withdrawNotice } from "../oplog/Notice";
import { ProgressToast } from "../remotes/ProgressToast";
import { cloneRepo, resetOpsForTests } from "../remotes/ops";
import { TabBar } from "../tabs/TabBar";
import { closeInbox, Inbox, inboxOpen, openInbox } from "./Inbox";
import { notifications, setRepoNames, type NoticeAction } from "./store";
import { setOverflowCheck } from "./measure";
import { INFO_LEAVES_MS, Toasts } from "./Toasts";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

beforeEach(() => {
  vi.clearAllMocks();
  clearNotices();
  setRepoNames(new Map());
  act(() => closeInbox());
});
afterEach(() => {
  cleanup();
  setOverflowCheck(null);
  resetOpsForTests();
  vi.useRealTimers();
});

const fail = (message: string, over: { detail?: string | null; log_entry?: number } = {}, action: NoticeAction | null = null) =>
  act(() => notifyError({ kind: "GitFailed", message, detail: over.detail ?? null, ...(over.log_entry ? { log_entry: over.log_entry } : {}) }, action));

const stack = () => screen.getByRole("list", { name: "Notifications" });
const cards = () => within(stack()).queryAllByRole("listitem");

// Toasts

test("at most three cards show, newest first, and a line under them opens the inbox for the rest", () => {
  render(<Toasts />);
  for (const n of [1, 2, 3, 4, 5]) fail(`failure ${n}`);
  expect(cards().map((c) => c.querySelector("p")!.textContent)).toEqual(["failure 5", "failure 4", "failure 3"]);
  const more = screen.getByRole("button", { name: "+2 more" });
  // Under the cards.
  expect(stack().compareDocumentPosition(more) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(more);
  expect(inboxOpen()).toBe(true);
  // Dismissing one shows the next.
  fireEvent.click(within(cards()[0]).getByRole("button", { name: "Dismiss" }));
  expect(cards().map((c) => c.querySelector("p")!.textContent)).toEqual(["failure 4", "failure 3", "failure 2"]);
  expect(screen.getByRole("button", { name: "+1 more" })).toBeTruthy();
});

test("the stack is a portal outside the app: mounting and showing cards moves nothing", () => {
  const { container } = render(<Toasts />);
  fail("disk full");
  act(() => notifyInfo("Undone: Stage a"));
  expect(container.childElementCount).toBe(0);
  const dock = stack().closest("[data-mg-corner]") as HTMLElement;
  expect(dock.parentElement).toBe(document.body);
  expect(dock.className).toMatch(/\bfixed\b/);
  expect(dock.className).toContain("bottom-9");
  expect(dock.hasAttribute("data-mg-above-layers")).toBe(true);
});

test("the column never runs past the window: it is bounded and its cards scroll inside it", () => {
  render(<Toasts />);
  fail("disk full");
  const dock = stack().closest("[data-mg-corner]") as HTMLElement;
  // The window's height minus the status bar's 36 px from the bottom and a 12 px margin at the top.
  expect(dock.className).toContain("max-h-[calc(100vh-3rem)]");
  expect(stack().className).toMatch(/\bmin-h-0\b/);
  expect(stack().className).toMatch(/\boverflow-y-auto\b/);
  // What is under the cards keeps its height.
  expect((dock.lastElementChild as HTMLElement).className).toMatch(/\bshrink-0\b/);
});

test("an error is announced once on its card; information politely", () => {
  render(<Toasts />);
  fail("disk full");
  act(() => notifyInfo("Undone: Stage a"));
  const [info, error] = cards();
  expect(within(error).getByRole("alert").textContent).toContain("disk full");
  expect(within(info).getByRole("status").textContent).toContain("Undone: Stage a");
  expect(info.querySelector("[role=alert]")).toBeNull();
  // The list itself is not a live region.
  expect(stack().getAttribute("aria-live")).toBeNull();
  expect(stack().getAttribute("role")).toBeNull();
});

test("a card shown again from under the others is not announced again; one raised again is", () => {
  render(<Toasts />);
  for (const n of [1, 2, 3, 4]) fail(`failure ${n}`);
  // failure 1 is under the three: announced once when it came, it is not live when it shows again.
  fireEvent.click(within(cards()[0]).getByRole("button", { name: "Dismiss" }));
  const revealed = cards()[2];
  expect(revealed.querySelector("p")!.textContent).toBe("failure 1");
  expect(revealed.querySelector("[role=alert]")).toBeNull();
  expect(within(cards()[0]).getByRole("alert")).toBeTruthy();
  // Raised again (the same failure while unread): announced again.
  fail("failure 1");
  expect(within(cards()[0]).getByRole("alert").textContent).toContain("×2");
});

/** The first button of the card whose message is `text`. */
const firstButtonOf = (text: string) => within(cards().find((c) => c.querySelector("p")!.textContent === text)!).getAllByRole("button")[0];
const messages = () => cards().map((c) => c.querySelector("p")!.textContent);

test("after a keyboard Dismiss focus goes to the card that takes its place, else back to where it came from, else the bell", () => {
  // Where focus was before the cards: outside React, so the test can take it away.
  const outside = document.body.appendChild(document.createElement("button"));
  outside.textContent = "Before";
  render(
    <>
      <TabBar tabs={[]} activeId={null} onActivate={() => {}} onClose={() => {}} onOpen={() => {}} onInit={() => {}} onClone={() => {}} />
      <Toasts />
    </>,
  );
  for (const n of [1, 2, 3, 4]) fail(`failure ${n}`);
  // The next card: the one now in its place.
  act(() => screen.getByRole("button", { name: "Before" }).focus());
  let dismiss = within(cards()[0]).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  fireEvent.click(dismiss);
  expect(messages()).toEqual(["failure 3", "failure 2", "failure 1"]);
  expect(document.activeElement).toBe(firstButtonOf("failure 3"));
  // The last card, with one under it: that one shows in its place and gets the focus.
  act(() => notifyError({ kind: "GitFailed", message: "failure 5", detail: null }));
  dismiss = within(cards()[2]).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  fireEvent.click(dismiss);
  expect(messages()).toEqual(["failure 5", "failure 3", "failure 1"]);
  expect(document.activeElement).toBe(firstButtonOf("failure 1"));
  // No card after it: back to where focus was before it entered the cards.
  for (let i = 0; i < 2; i++) fireEvent.click(within(cards()[0]).getByRole("button", { name: "Dismiss" }));
  act(() => screen.getByRole("button", { name: "Before" }).focus());
  dismiss = within(cards()[0]).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  fireEvent.click(dismiss);
  expect(cards()).toHaveLength(0);
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Before" }));
  // That element gone: the bell.
  fail("failure 6");
  act(() => screen.getByRole("button", { name: "Before" }).focus());
  dismiss = within(cards()[0]).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  outside.remove();
  fireEvent.click(dismiss);
  expect(document.activeElement).toBe(bell());
});

test("a card with focus in it keeps its place among the three until focus leaves", () => {
  render(
    <>
      <button>Elsewhere</button>
      <Toasts />
    </>,
  );
  for (const n of [1, 2, 3]) fail(`failure ${n}`);
  const dismiss = within(cards()[2]).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  fail("failure 4");
  expect(messages()).toEqual(["failure 4", "failure 3", "failure 1"]);
  expect(document.activeElement).toBe(dismiss);
  expect(screen.getByRole("button", { name: "+1 more" })).toBeTruthy();
  act(() => screen.getByRole("button", { name: "Elsewhere" }).focus());
  expect(messages()).toEqual(["failure 4", "failure 3", "failure 2"]);
});

test("information leaves after 6 seconds and stays in the inbox; an error stays", () => {
  vi.useFakeTimers();
  render(<Toasts />);
  expect(INFO_LEAVES_MS).toBe(6000);
  fail("disk full");
  act(() => notifyInfo("Undone: Stage a"));
  act(() => void vi.advanceTimersByTime(5999));
  expect(screen.getByRole("status")).toBeTruthy();
  act(() => void vi.advanceTimersByTime(1));
  expect(screen.queryByRole("status")).toBeNull();
  expect(notifications().find((n) => n.kind === "info")).toMatchObject({ card: false, message: "Undone: Stage a" });
  act(() => void vi.advanceTimersByTime(60_000));
  expect(screen.getByRole("alert").textContent).toContain("disk full");
});

test("the 6 seconds wait while the pointer is over the card or focus is inside it", () => {
  vi.useFakeTimers();
  render(<Toasts />);
  act(() => notifyInfo("Undone: Stage a"));
  const card = cards()[0];
  fireEvent.mouseEnter(card);
  act(() => void vi.advanceTimersByTime(20_000));
  expect(screen.getByRole("status")).toBeTruthy();
  fireEvent.mouseLeave(card);
  act(() => void vi.advanceTimersByTime(5_000));
  expect(screen.getByRole("status")).toBeTruthy();

  // Focus inside: it waits, and the focus is neither taken nor dropped.
  const dismiss = within(card).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  act(() => void vi.advanceTimersByTime(20_000));
  expect(screen.getByRole("status")).toBeTruthy();
  expect(document.activeElement).toBe(dismiss);
  act(() => dismiss.blur());
  act(() => void vi.advanceTimersByTime(5_999));
  expect(screen.getByRole("status")).toBeTruthy();
  act(() => void vi.advanceTimersByTime(1));
  expect(screen.queryByRole("status")).toBeNull();
});

test("the window losing focus keeps a card with focus in it: it does not leave, nor lose its place (B124)", () => {
  vi.useFakeTimers();
  render(<Toasts />);
  act(() => notifyInfo("Undone: Stage a"));
  const dismiss = within(cards()[0]).getByRole("button", { name: "Dismiss" });
  act(() => dismiss.focus());
  // Another app takes the focus: a blur with nowhere it went, and the document unfocused.
  const unfocused = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  fireEvent.blur(dismiss, { relatedTarget: null });
  fireEvent.focusOut(dismiss, { relatedTarget: null });
  act(() => void vi.advanceTimersByTime(20_000));
  expect(screen.getByRole("status")).toBeTruthy();
  unfocused.mockRestore();
  // Focus really leaving still starts the wait.
  act(() => dismiss.blur());
  act(() => void vi.advanceTimersByTime(INFO_LEAVES_MS));
  expect(screen.queryByRole("status")).toBeNull();
});

test("each card's Dismiss is described by its own message, so several are told apart (B209)", () => {
  render(<Toasts />);
  fail("The push was refused.");
  fail("The fetch failed.");
  const described = within(stack())
    .getAllByRole("button", { name: "Dismiss" })
    .map((b) => document.getElementById(b.getAttribute("aria-describedby")!)!.textContent);
  expect(described).toEqual(["The fetch failed.", "The push was refused."]);
});

test("the startup notices do not leave by themselves; dismissed, they wait in the inbox", async () => {
  commands.shellEnvFallback.mockResolvedValue("shell timed out");
  render(<Toasts />);
  await act(async () => checkStartupNotices());
  vi.useFakeTimers();
  act(() => void vi.advanceTimersByTime(60_000));
  const status = screen.getByRole("status");
  expect(status.textContent).toContain("could not read your login shell’s environment");
  expect(status.textContent).toContain("shell timed out");
  fireEvent.click(within(cards()[0]).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("status")).toBeNull();
  expect(notifications()).toHaveLength(1);
  expect(notifications()[0]).toMatchObject({ kind: "info", leaves: false, card: false, detail: "shell timed out" });
});

test("dismissing a card keeps the notification for the inbox", () => {
  render(<Toasts />);
  fail("disk full");
  fireEvent.click(within(cards()[0]).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(notifications()).toHaveLength(1);
  expect(notifications()[0].card).toBe(false);
});

test("a card shows the mark, Git's output cut to three lines, the log link and its action", async () => {
  render(<Toasts />);
  const run = vi.fn((dismiss: () => void) => dismiss());
  const long = ["one", "two", "three", "four", "five"].join("\n");
  fail("push refused", { detail: long, log_entry: 4 }, { label: "Force push…", repoId: null, run });
  const card = cards()[0];
  expect(card.querySelector("[data-mark=error]")).toBeTruthy();
  const pre = card.querySelector("pre")!;
  expect(pre.textContent).toBe(long);
  expect(pre.className).toContain("line-clamp-3");
  expect(within(card).getByRole("button", { name: "Show in operation log" })).toBeTruthy();
  fireEvent.click(within(card).getByRole("button", { name: "Force push…" }));
  expect(run).toHaveBeenCalledTimes(1);
  // Its dismiss: the card goes, the notification stays without the offer.
  expect(screen.queryByRole("alert")).toBeNull();
  expect(notifications()[0]).toMatchObject({ action: null, card: false });

  // Information has the dot.
  act(() => notifyInfo("Undone: Stage a"));
  expect(cards()[0].querySelector("[data-mark=info]")).toBeTruthy();
});

test("Show more is offered when the output is cut, as measured after layout, in the toast, the inbox and the status bar's card", () => {
  // jsdom lays nothing out: the measurement is replaced. Measured as cut:
  setOverflowCheck(() => true);
  render(
    <>
      <Toasts />
      <Inbox />
    </>,
  );
  // One line, about 104 characters: it wraps in a card and is cut; no count of lines or characters decides.
  const detail = "fatal: unable to access 'https://github.com/octocat/Hello-World.git/': Could not resolve host: github.com";
  fail("fetch failed", { detail });
  const card = cards()[0];
  const pre = card.querySelector("pre")!;
  // The message and the detail can be copied.
  expect(pre.classList).toContain("select-text");
  expect(within(card).getByText("fetch failed").classList).toContain("select-text");
  fireEvent.click(within(card).getByRole("button", { name: "Show more" }));
  expect(pre.className).not.toContain("line-clamp-3");
  fireEvent.click(within(card).getByRole("button", { name: "Show less" }));
  expect(pre.className).toContain("line-clamp-3");
  act(() => openInbox());
  expect(within(inbox()).getByRole("button", { name: "Show more" })).toBeTruthy();
  act(() => closeInbox());
  cleanup();

  // Measured as not cut: no toggle, even for five lines.
  setOverflowCheck(() => false);
  render(<Toasts />);
  fail("five lines", { detail: ["one", "two", "three", "four", "five"].join("\n") });
  expect(within(cards()[0]).queryByRole("button", { name: "Show more" })).toBeNull();
});

test("the cut is measured again when the card's width changes", () => {
  const resized: (() => void)[] = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(cb: () => void) {
        resized.push(cb);
      }
      observe() {}
      disconnect() {}
    },
  );
  setOverflowCheck(() => false);
  render(<Toasts />);
  fail("narrow", { detail: "fatal: something long enough to wrap once the card is narrower" });
  expect(within(cards()[0]).queryByRole("button", { name: "Show more" })).toBeNull();
  setOverflowCheck(() => true);
  act(() => resized.forEach((cb) => cb()));
  expect(within(cards()[0]).getByRole("button", { name: "Show more" })).toBeTruthy();
  vi.unstubAllGlobals();
});

test("Git's text is shown as text, with its invisible characters as code points", () => {
  render(<Toasts />);
  fail("<b>x</b>\u202Eevil", { detail: '<img src=x onerror="alert(1)">' });
  const card = cards()[0];
  expect(card.querySelector("b, img")).toBeNull();
  expect(card.querySelector("p")!.textContent).toBe("<b>x</b>[U+202E]evil");
});

test("the same failure again while unread shows ×2 on its card, raised again", () => {
  render(<Toasts />);
  fail("disk full");
  fireEvent.click(within(cards()[0]).getByRole("button", { name: "Dismiss" }));
  fail("disk full");
  expect(cards()).toHaveLength(1);
  expect(cards()[0].textContent).toContain("×2");
});

test("cards stack above the progress toast in one corner column", async () => {
  commands.clone.mockReturnValue(new Promise(() => {}));
  render(
    <>
      <Toasts />
      <ProgressToast />
    </>,
  );
  act(() => void cloneRepo("https://git.example.com/team/app.git", "/tmp/dest"));
  await settle();
  fail("disk full");
  const progress = screen.getByRole("list", { name: "Running operations" });
  const dock = stack().closest("[data-mg-corner]")!;
  expect(dock.contains(progress)).toBe(true);
  expect(stack().compareDocumentPosition(progress) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  // In the column it is not positioned on its own, so the two never overlap.
  expect(progress.className).not.toMatch(/\bfixed\b/);
  expect(progress.dataset.placement).toBe("corner");
});

test("with a dialog open the cards stay live, work by pointer, and leave focus in the dialog", async () => {
  render(
    <>
      <Toasts />
      <Modal rank="dialog" initialFocus={() => document.getElementById("field")}>
        {() => (
          <div role="dialog" aria-label="Rename">
            <input id="field" aria-label="Name" />
          </div>
        )}
      </Modal>
    </>,
  );
  await settle();
  fail("disk full");
  const field = screen.getByLabelText("Name");
  expect(document.activeElement).toBe(field);
  const dismiss = within(cards()[0]).getByRole("button", { name: "Dismiss" });
  expect(dismiss.closest("[inert]")).toBeNull();
  expect(fireEvent.mouseDown(dismiss)).toBe(false);
  fireEvent.click(dismiss);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(field);
});

test("a right-click on a card or in the inbox opens nothing", () => {
  const stop = installContextGuard();
  render(
    <>
      <Toasts />
      <Inbox />
    </>,
  );
  fail("disk full");
  expect(fireEvent.contextMenu(within(cards()[0]).getByRole("alert"))).toBe(false);
  act(() => openInbox());
  const inboxRow = within(screen.getByRole("dialog", { name: "Notifications" })).getAllByRole("listitem")[0];
  expect(fireEvent.contextMenu(inboxRow)).toBe(false);
  expect(screen.queryByRole("menu")).toBeNull();
  stop();
});

// The inbox

function bar() {
  return render(
    <>
      <TabBar tabs={[]} activeId={null} onActivate={() => {}} onClose={() => {}} onOpen={() => {}} onInit={() => {}} onClone={() => {}} />
      <Inbox />
    </>,
  );
}
const bell = () => screen.getByRole("button", { name: /^Notifications/ });
const inbox = () => screen.getByRole("dialog", { name: "Notifications" });

test("the bell says how many are unread; opening the inbox marks them read", () => {
  bar();
  expect(bell().getAttribute("aria-label")).toBe("Notifications");
  expect(bell().textContent).toBe("");
  fail("a");
  act(() => notifyInfo("b"));
  expect(bell().getAttribute("aria-label")).toBe("Notifications, 2 unread");
  expect(bell().textContent).toBe("2");
  expect(bell().getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(bell());
  expect(inbox()).toBeTruthy();
  expect(bell().getAttribute("aria-expanded")).toBe("true");
  expect(bell().getAttribute("aria-label")).toBe("Notifications");
  expect(notifications().every((n) => !n.unread)).toBe(true);
  // The bell closes it again.
  fireEvent.click(bell());
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("the inbox lists every notification newest first, with its time and repository, as cards that are not live", () => {
  setRepoNames(new Map([[3, "app"]]));
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 11, 23, 16, 26, 40));
  fail("push refused", {}, { label: "Force push…", repoId: 3, run: () => {} });
  vi.setSystemTime(new Date(2026, 11, 23, 9, 5));
  act(() => notifyInfo("Undone: Stage a"));
  bar();
  fireEvent.click(bell());
  const rows = within(inbox()).getAllByRole("listitem");
  expect(rows.map((r) => r.querySelector("p")!.textContent)).toEqual(["Undone: Stage a", "push refused"]);
  expect(within(rows[0]).getByText("09:05")).toBeTruthy();
  expect(within(rows[1]).getByText("16:26")).toBeTruthy();
  expect(rows[1].textContent).toContain("app");
  expect(within(rows[1]).getByRole("button", { name: "Force push…" })).toBeTruthy();
  expect(inbox().querySelector("[role=alert],[role=status],[aria-live]")).toBeNull();
});

test("Dismiss in the inbox removes; Clear all empties; empty says so", () => {
  bar();
  fail("a");
  fail("b");
  fireEvent.click(bell());
  const rows = () => within(inbox()).queryAllByRole("listitem");
  fireEvent.click(within(rows()[0]).getByRole("button", { name: "Dismiss" }));
  expect(rows().map((r) => r.querySelector("p")!.textContent)).toEqual(["a"]);
  expect(notifications()).toHaveLength(1);
  fireEvent.click(within(inbox()).getByRole("button", { name: "Clear all" }));
  expect(rows()).toHaveLength(0);
  expect(notifications()).toHaveLength(0);
  expect(within(inbox()).getByText("No notifications.")).toBeTruthy();
  expect(within(inbox()).queryByRole("button", { name: "Clear all" })).toBeNull();
});

test("after Dismiss in the inbox focus goes to the next row, else to Clear all, else to the panel", () => {
  bar();
  for (const m of ["a", "b", "c"]) fail(m);
  fireEvent.click(bell());
  const rows = () => within(inbox()).queryAllByRole("listitem");
  const press = (row: HTMLElement) => {
    const d = within(row).getByRole("button", { name: "Dismiss" });
    act(() => d.focus());
    fireEvent.click(d);
  };
  press(rows()[0]);
  expect(document.activeElement).toBe(within(rows()[0]).getAllByRole("button")[0]);
  expect(rows()[0].querySelector("p")!.textContent).toBe("b");
  press(rows()[1]);
  expect(document.activeElement).toBe(within(inbox()).getByRole("button", { name: "Clear all" }));
  press(rows()[0]);
  expect(within(inbox()).getByText("No notifications.")).toBeTruthy();
  expect(document.activeElement).toBe(inbox());
});

test("Escape closes the inbox and focus returns to the bell; a press outside closes it", () => {
  bar();
  fail("a");
  act(() => bell().focus());
  fireEvent.click(bell());
  expect(inbox().contains(document.activeElement)).toBe(true);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(bell());

  fireEvent.click(bell());
  expect(inbox()).toBeTruthy();
  // A press inside keeps it open; outside closes it.
  fireEvent.pointerDown(within(inbox()).getAllByRole("listitem")[0]);
  expect(inbox()).toBeTruthy();
  fireEvent.pointerDown(document.body);
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("an Escape meant for something else, with focus outside the inbox, goes there and leaves the inbox open", () => {
  const searched = vi.fn();
  render(
    <>
      <TabBar tabs={[]} activeId={null} onActivate={() => {}} onClose={() => {}} onOpen={() => {}} onInit={() => {}} onClone={() => {}} />
      <input aria-label="Search commits" onKeyDown={(e) => e.key === "Escape" && searched()} />
      <Inbox />
    </>,
  );
  fireEvent.click(bell());
  const search = screen.getByLabelText("Search commits");
  act(() => search.focus());
  fireEvent.keyDown(search, { key: "Escape" });
  expect(searched).toHaveBeenCalledTimes(1);
  expect(inbox()).toBeTruthy();
  // With focus on nothing (the page), Escape closes it.
  act(() => search.blur());
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("an action in the inbox runs once; withdrawn, its button goes from the card and the inbox at once", () => {
  const run = vi.fn();
  const offer: NoticeAction = { label: "Force push…", repoId: 3, run };
  render(
    <>
      <Toasts />
      <Inbox />
    </>,
  );
  fail("push refused", {}, offer);
  // Opened from elsewhere (the palette, +N more).
  act(() => openInbox());
  fireEvent.click(within(inbox()).getByRole("button", { name: "Force push…" }));
  expect(run).toHaveBeenCalledTimes(1);
  // Pressing it closes the inbox first, so a confirmation it opens gets the focus.
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(within(cards()[0]).getByRole("button", { name: "Force push…" })).toBeTruthy();
  act(() => withdrawNotice(offer));
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  act(() => openInbox());
  expect(within(inbox()).queryByRole("button", { name: "Force push…" })).toBeNull();
  // The notification itself stays.
  expect(within(inbox()).getAllByRole("listitem")).toHaveLength(1);
});
