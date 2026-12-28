/**
 * The interactive rebase dialog: what it reads and shows, the keys, the disabled states,
 * what `Rebase` sends, and that it stays quick with 200 lines.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { RebaseList_Serialize as RebaseList } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const confirmMock = vi.hoisted(() => vi.fn(() => Promise.resolve(true)));
vi.mock("../confirm/confirm", async (original) => ({ ...(await original<typeof import("../confirm/confirm")>()), confirm: confirmMock }));

import { commands, resetBindings } from "../../test/bindings";
import { refreshStatus, subscribeStatus } from "../changes/statusStore";
import type { Workbench } from "../refs/actions";
import { RebaseDialog } from "./RebaseDialog";

const id = (c: string) => c.repeat(40);
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

const LIST: RebaseList = {
  branch: "feature/login",
  base: id("0"),
  tip: id("d"),
  published_on: null,
  commits: [
    { id: id("d"), short_id: "ddddddd", subject: "Fix the typo in the login error", message: "Fix the typo in the login error\n", utf8: true, remote: null },
    { id: id("c"), short_id: "ccccccc", subject: "wip", message: "wip\n", utf8: true, remote: null },
    { id: id("b"), short_id: "bbbbbbb", subject: "Add login form", message: "Add login form\n", utf8: true, remote: null },
    { id: id("a"), short_id: "aaaaaaa", subject: "debug printing", message: "debug printing\n", utf8: true, remote: null },
  ],
};

const bench: Workbench = {
  repoId: 1,
  refs: () => null,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

const onClose = vi.fn();

async function open(list: RebaseList = LIST, onto: string | null = null) {
  commands.rebaseList.mockResolvedValue(list);
  const from = onto ? { Onto: `refs/heads/${onto}` } : { Commit: list.commits[list.commits.length - 1].id };
  render(<RebaseDialog bench={bench} from={from} ontoName={onto} onClose={onClose} />);
  await settle();
}

const rows = () => [...document.querySelectorAll<HTMLElement>("[data-row]")];
const theList = () => screen.getByRole("list", { name: "Commits, newest first" });
const rebaseButton = () => screen.getByRole("button", { name: "Rebase" });
const key = (el: Element, k: string, extra: Partial<KeyboardEventInit> = {}) => fireEvent.keyDown(el, { key: k, ...extra });

beforeEach(() => {
  resetBindings();
  vi.clearAllMocks();
  refreshStatus(1);
});
afterEach(cleanup);

test("it reads the range on demand and draws it newest first, with the title the design gives", async () => {
  await open();
  expect(commands.rebaseList).toHaveBeenCalledWith(1, { Commit: id("a") });
  expect(screen.getByRole("heading").textContent).toBe("Rebase 4 commits of feature/login");
  expect(screen.getByText("onto 0000000")).toBeTruthy();
  expect(rows().map((r) => within(r).getByText(/^[a-d]{7}$/).textContent)).toEqual(["ddddddd", "ccccccc", "bbbbbbb", "aaaaaaa"]);
  expect(screen.getByText("Result: 4 commits.")).toBeTruthy();
  expect((rebaseButton() as HTMLButtonElement).disabled).toBe(true);
});

test("onto a reference, Rebase is enabled at once and the title names it", async () => {
  await open(LIST, "main");
  expect(commands.rebaseList).toHaveBeenCalledWith(1, { Onto: "refs/heads/main" });
  expect(screen.getByText("onto main")).toBeTruthy();
  expect((rebaseButton() as HTMLButtonElement).disabled).toBe(false);
});

test("keys: Up/Down move the focus, p r s f d set the action, Alt+Up/Down move the line, Enter does nothing", async () => {
  await open();
  expect(theList()).toBeTruthy();
  rows()[0].focus();
  const list = { get current() { return document.activeElement!; } };
  key(list.current, "ArrowDown");
  expect(document.activeElement).toBe(rows()[1]);
  key(list.current, "s");
  expect((within(rows()[1]).getByRole("combobox") as HTMLSelectElement).value).toBe("Squash");
  key(list.current, "d");
  expect(rows()[1].className).toContain("line-through");
  key(list.current, "p");
  key(list.current, "ArrowUp", { altKey: true });
  expect(within(rows()[0]).getByText("ccccccc")).toBeTruthy();
  expect(document.activeElement).toBe(rows()[0]);
  key(list.current, "Enter");
  expect(commands.rebaseInteractive).not.toHaveBeenCalled();
  expect((rebaseButton() as HTMLButtonElement).disabled).toBe(false);
});

test("the oldest line offers no Squash or Fixup", async () => {
  await open();
  const select = within(rows()[3]).getByRole("combobox") as HTMLSelectElement;
  const option = (v: string) => [...select.options].find((o) => o.value === v)!;
  expect(option("Squash").disabled).toBe(true);
  expect(option("Fixup").disabled).toBe(true);
  expect(option("Drop").disabled).toBe(false);
});

test("Reword opens the message under the line; Rebase sends the typed bytes and closes", async () => {
  commands.rebaseInteractive.mockResolvedValue("Done");
  await open();
  fireEvent.change(within(rows()[2]).getByRole("combobox"), { target: { value: "Reword" } });
  const field = screen.getByRole("textbox", { name: "New message for bbbbbbb" }) as HTMLTextAreaElement;
  expect(field.value).toBe("Add login form\n");
  fireEvent.change(field, { target: { value: "Add the login form  \n\n# kept\n" } });
  // A key typed in the field is text, not an action.
  key(field, "d");
  expect((within(rows()[2]).getByRole("combobox") as HTMLSelectElement).value).toBe("Reword");
  fireEvent.click(rebaseButton());
  await settle();
  expect(commands.rebaseInteractive).toHaveBeenCalledTimes(1);
  const [repo, plan] = commands.rebaseInteractive.mock.calls[0];
  expect(repo).toBe(1);
  expect(plan.lines[2]).toEqual({ id: id("b"), action: "Reword", message: "Add the login form  \n\n# kept\n" });
  expect(plan.from).toEqual({ Commit: id("a") });
  expect(plan.tip).toBe(id("d"));
  expect(onClose).toHaveBeenCalled();
});

test("a squash shows the joined message on the line below, prefilled as Git joins them", async () => {
  await open();
  fireEvent.change(within(rows()[1]).getByRole("combobox"), { target: { value: "Squash" } });
  const field = screen.getByRole("textbox", { name: "Joined message for bbbbbbb" }) as HTMLTextAreaElement;
  expect(field.value).toBe("Add login form\n\nwip\n");
  expect(screen.getByText("Result: 3 commits.")).toBeTruthy();
});

test("a dropped line is struck through and stays; every line dropped leaves nothing", async () => {
  await open();
  for (const r of rows()) fireEvent.change(within(r).getByRole("combobox"), { target: { value: "Drop" } });
  expect(rows()).toHaveLength(4);
  expect(rows().every((r) => r.className.includes("line-through"))).toBe(true);
  expect(screen.getByText("Nothing would be left.")).toBeTruthy();
  expect((rebaseButton() as HTMLButtonElement).disabled).toBe(true);
});

test("the warning line names the first remote branch", async () => {
  await open({ ...LIST, published_on: "origin/feature/login", commits: LIST.commits.map((c, i) => ({ ...c, remote: i >= 2 ? "origin/feature/login" : null })) });
  expect(screen.getByText("2 of these commits are already on origin/feature/login. Rewriting them means a force push.")).toBeTruthy();
});

test("a refusal of the read is shown and nothing can be rebased", async () => {
  commands.rebaseList.mockRejectedValue({ kind: "GitFailed", message: "These commits include a merge. GitPerseus does not rebase merges interactively." });
  render(<RebaseDialog bench={bench} from={{ Commit: id("a") }} ontoName={null} onClose={onClose} />);
  await settle();
  expect(screen.getByText("These commits include a merge. GitPerseus does not rebase merges interactively.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Rebase" })).toBeNull();
});

test("uncommitted changes are said at once and Rebase stays disabled", async () => {
  commands.status.mockResolvedValue({ staged: [], unstaged: [{ path: "a.txt", old_path: null, kind: "Modified" }], conflicted: [], in_progress: null });
  refreshStatus(1);
  await open(LIST, "main");
  expect(screen.getByText("Commit or stash your changes first.")).toBeTruthy();
  expect((rebaseButton() as HTMLButtonElement).disabled).toBe(true);
});

test("Escape cancels at once, and asks first when a message was edited", async () => {
  await open();
  key(document.activeElement ?? document.body, "Escape");
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(confirmMock).not.toHaveBeenCalled();
  cleanup();
  onClose.mockClear();
  await open();
  fireEvent.change(within(rows()[0]).getByRole("combobox"), { target: { value: "Reword" } });
  fireEvent.change(screen.getByRole("textbox", { name: "New message for ddddddd" }), { target: { value: "typed" } });
  confirmMock.mockResolvedValueOnce(false);
  key(document.activeElement ?? document.body, "Escape");
  await settle();
  expect(confirmMock).toHaveBeenCalledTimes(1);
  expect(onClose).not.toHaveBeenCalled();
});

test("subjects and names are shown as plain text", async () => {
  await open({ ...LIST, branch: "evil\u202ename", commits: [{ ...LIST.commits[0], subject: "<b>bold</b>\u0007" }, ...LIST.commits.slice(1)] });
  expect(screen.getByRole("heading").textContent).not.toContain("\u202e");
  expect(rows()[0].textContent).toContain("<b>bold</b>");
  expect(rows()[0].querySelector("b")).toBeNull();
});

test("it stays quick with 200 lines", async () => {
  const many: RebaseList = {
    ...LIST,
    commits: Array.from({ length: 200 }, (_, i) => {
      const hex = i.toString(16).padStart(40, "0");
      return { id: hex, short_id: hex.slice(33), subject: `commit ${i}`, message: `commit ${i}\n`, utf8: true, remote: null };
    }),
  };
  let start = performance.now();
  await open(many);
  expect(rows()).toHaveLength(200);
  rows()[0].focus();
  start = performance.now();
  for (let i = 0; i < 20; i++) key(document.activeElement!, "ArrowUp", { altKey: false }), key(document.activeElement!, "ArrowDown", { altKey: true });
  for (let i = 0; i < 20; i++) key(document.activeElement!, i % 2 ? "s" : "p");
  const perKey = (performance.now() - start) / 60;
  expect(perKey).toBeLessThan(50);
});

test("the conflict banner says how far a rebase is", async () => {
  const { ConflictBanner } = await import("../conflicts/ConflictBanner");
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a.txt"], in_progress: "Rebase", rebase_step: { number: 3, total: 7, drops_joined: false, message_refused: false } });
  refreshStatus(1);
  render(<ConflictBanner repoId={1} />);
  await settle();
  expect(screen.getByText(/Rebasing: commit 3 of 7\./)).toBeTruthy();
  cleanup();
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a.txt"], in_progress: "Merge" });
  refreshStatus(1);
  render(<ConflictBanner repoId={1} />);
  await settle();
  expect(screen.queryByText(/Rebasing:/)).toBeNull();
});

test("a stop where a commit was made by hand says Skip leaves out the stopped commit, not that one", async () => {
  const { ConflictBanner } = await import("../conflicts/ConflictBanner");
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: false, head_moved: true } });
  refreshStatus(1);
  render(<ConflictBanner repoId={1} />);
  await settle();
  expect(
    screen.getByText(
      /Nothing is conflicted\. A commit was made at this stop\. Skip leaves out the commit the rebase stopped at, not yours\. Continue to go on, or Abort to end the rebase\./,
    ),
  ).toBeTruthy();
  expect(screen.queryByText(/Skip to leave out the commit it stopped at/)).toBeNull();
});

test("a stop where a hook or signing refused the typed message says so, and so does Skip's confirmation", async () => {
  const { ConflictBanner } = await import("../conflicts/ConflictBanner");
  const { skip, attachFinish } = await import("../conflicts/finish");
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: true } });
  refreshStatus(1);
  render(<ConflictBanner repoId={1} />);
  await settle();
  expect(
    screen.getByText(
      /A hook or signing refused the message you typed for this commit, which Git made with its old message: Continue to try the message again, Skip to keep the commit with its old message, or Abort to end the rebase\./,
    ),
  ).toBeTruthy();
  const detach = attachFinish(1);
  confirmMock.mockResolvedValueOnce(false);
  skip(1, "Rebase");
  await settle();
  const body = (confirmMock.mock.calls[0] as unknown as [{ body: string }])[0].body;
  expect(body).toContain("Git made this commit with its old message, and Skip keeps it so: the message you typed is not used");
  // Everything Skip does there, Git's reset of the files included.
  expect(body).toContain("Git's skip also resets the files to this commit: changes you have not committed to tracked files are lost.");
  expect(body).not.toContain("is left out");
  detach();
});

test("the palette's rebase.interactive lists the commits a rebase can start from, then opens the dialog", async () => {
  const { commitPickers } = await import("../actions/commitActions");
  const { commitPickerRows } = await import("../palette/sections");
  const openDialog = vi.fn();
  const refs = { head: { Branch: "feature/login" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] };
  const pickers = commitPickers({ ...bench, refs: () => refs as never, openDialog }, null);
  expect(pickers.map((p) => [p.id, p.label, p.disabled])).toEqual([["rebase.interactive", "Rebase feature/login interactively from…", null]]);
  const rows = commitPickerRows("login", pickers[0], [
    { id: id("b"), short_id: "bbbbbbb", subject: "Add login form" },
    { id: id("a"), short_id: "aaaaaaa", subject: "debug printing" },
  ]);
  expect(rows.map((r) => r.text)).toEqual(["bbbbbbb Add login form"]);
  const row = rows[0];
  if (row.type !== "run") throw new Error("not a run row");
  row.action.run();
  expect(openDialog).toHaveBeenCalledWith({ kind: "RebaseInteractive", from: { Commit: id("b") }, ontoName: null });
  const detachedRefs = { ...refs, head: { Detached: id("a") } };
  expect(commitPickers({ ...bench, refs: () => detachedRefs as never }, null)[0].disabled).toBe("HEAD is not on a branch. Switch to a branch to rebase its commits interactively.");
  expect(commitPickers({ ...bench, refs: () => ({ ...refs, head: { Unborn: "main" } }) as never }, null)).toEqual([]);
});


test("Rebase stays open, showing it works, until the core answers; a refusal shows inside and keeps everything", async () => {
  let answer: { resolve: (v: unknown) => void; reject: (e: unknown) => void } = { resolve: () => {}, reject: () => {} };
  commands.rebaseInteractive.mockImplementation(() => new Promise((resolve, reject) => (answer = { resolve, reject })));
  await open();
  fireEvent.change(within(rows()[2]).getByRole("combobox"), { target: { value: "Reword" } });
  const field = () => screen.getByRole("textbox", { name: "New message for bbbbbbb" }) as HTMLTextAreaElement;
  fireEvent.change(field(), { target: { value: "Typed\n" } });
  fireEvent.click(rebaseButton());
  await settle();
  const working = screen.getByRole("button", { name: "Rebasing…" }) as HTMLButtonElement;
  expect(working.disabled).toBe(true);
  expect(onClose).not.toHaveBeenCalled();
  await act(async () => answer.reject({ kind: "GitFailed", message: "The branch changed since you opened this. Open it again.", detail: null }));
  await settle();
  expect(screen.getByText("The branch changed since you opened this. Open it again.")).toBeTruthy();
  expect(onClose).not.toHaveBeenCalled();
  expect(field().value).toBe("Typed\n");
  expect((within(rows()[2]).getByRole("combobox") as HTMLSelectElement).value).toBe("Reword");
  // Pressed again, and Git stops on a conflict: the dialog closes.
  fireEvent.click(rebaseButton());
  await settle();
  await act(async () => answer.resolve("Conflicts"));
  await settle();
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a joined field never shows a leading blank line; a lone reword keeps them", async () => {
  commands.rebaseInteractive.mockResolvedValue("Done");
  await open();
  fireEvent.change(within(rows()[1]).getByRole("combobox"), { target: { value: "Squash" } });
  const joined = screen.getByRole("textbox", { name: "Joined message for bbbbbbb" }) as HTMLTextAreaElement;
  fireEvent.change(joined, { target: { value: "\n \nBoth\n" } });
  expect(joined.value).toBe("Both\n");
  fireEvent.change(within(rows()[3]).getByRole("combobox"), { target: { value: "Reword" } });
  const lone = screen.getByRole("textbox", { name: "New message for aaaaaaa" }) as HTMLTextAreaElement;
  fireEvent.change(lone, { target: { value: "\n\nLone\n" } });
  expect(lone.value).toBe("\n\nLone\n");
  fireEvent.click(rebaseButton());
  await settle();
  const plan = commands.rebaseInteractive.mock.calls[0][1];
  expect(plan.lines[2].message).toBe("Both\n");
  expect(plan.lines[3].message).toBe("\n\nLone\n");
  expect(plan.branch).toBe("feature/login");
});

test("a commit whose message is not stored as UTF-8 cannot be reworded or joined, and says Git re-encodes it", async () => {
  await open({ ...LIST, commits: LIST.commits.map((c, i) => (i === 2 ? { ...c, utf8: false } : c)) }, "main");
  const reason = "This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.";
  const select = within(rows()[2]).getByRole("combobox") as HTMLSelectElement;
  const option = (s: HTMLSelectElement, v: string) => [...s.options].find((o) => o.value === v)!;
  expect(option(select, "Reword").disabled).toBe(true);
  expect(option(select, "Reword").title).toBe(reason);
  expect(option(select, "Squash").disabled).toBe(true);
  expect(option(select, "Fixup").disabled).toBe(false);
  expect(option(within(rows()[1]).getByRole("combobox") as HTMLSelectElement, "Squash").disabled).toBe(true);
  rows()[2].focus();
  key(rows()[2], "r");
  expect(select.value).toBe("Pick");
  expect(screen.getByText("Git saves this message as UTF-8 when it rewrites the commit.")).toBeTruthy();
  expect(screen.queryByText("This message is not UTF-8. Editing it saves it as UTF-8.")).toBeNull();
});

test("while Rebasing… shows, nothing in the dialog can change and nothing closes it but the answer", async () => {
  let answer: (v: unknown) => void = () => {};
  commands.rebaseInteractive.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
  await open();
  fireEvent.change(within(rows()[2]).getByRole("combobox"), { target: { value: "Reword" } });
  fireEvent.change(screen.getByRole("textbox", { name: "New message for bbbbbbb" }), { target: { value: "Typed\n" } });
  fireEvent.click(rebaseButton());
  await settle();
  expect((screen.getByRole("button", { name: "Cancel" }) as HTMLButtonElement).disabled).toBe(true);
  expect(rows().every((r) => (within(r).getByRole("combobox") as HTMLSelectElement).disabled)).toBe(true);
  expect((screen.getByRole("textbox", { name: "New message for bbbbbbb" }) as HTMLTextAreaElement).readOnly).toBe(true);
  key(document.activeElement ?? document.body, "Escape");
  rows()[0].focus();
  key(rows()[0], "d");
  key(rows()[0], "ArrowDown", { altKey: true });
  fireEvent.pointerDown(rows()[3].querySelector("[title='Drag to move']")!, { pointerId: 1, clientY: 100 });
  fireEvent.pointerUp(theList(), { pointerId: 1 });
  await settle();
  expect(confirmMock).not.toHaveBeenCalled();
  expect(onClose).not.toHaveBeenCalled();
  expect(rows().map((r) => within(r).getByText(/^[a-d]{7}$/).textContent)).toEqual(["ddddddd", "ccccccc", "bbbbbbb", "aaaaaaa"]);
  expect((within(rows()[0]).getByRole("combobox") as HTMLSelectElement).value).toBe("Pick");
  await act(async () => answer("Done"));
  await settle();
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("Continue asks about dropping squashed commits only when the core answers that it must, then sends the agreement", async () => {
  const { cont, attachFinish } = await import("../conflicts/finish");
  const detach = attachFinish(1);
  const stop = subscribeStatus(1, { status: () => {} });
  // The status the interface has says nothing would be dropped; the core's own look decides.
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: false } });
  refreshStatus(1);
  await settle();
  commands.opContinue.mockRejectedValueOnce({ kind: "ConfirmDrop", message: "x", detail: null });
  confirmMock.mockResolvedValueOnce(false);
  cont(1, "Rebase");
  await settle();
  expect(commands.opContinue).toHaveBeenCalledTimes(1);
  expect(commands.opContinue.mock.calls[0][1]).toBe(false);
  expect(confirmMock).toHaveBeenCalledTimes(1);
  expect((confirmMock.mock.calls[0] as unknown as [{ body: string }])[0].body).toBe("Nothing is left of this commit. Continuing drops it and the commits squashed into it.");
  // Declined: nothing more is sent. Agreed: sent again with the agreement.
  commands.opContinue.mockRejectedValueOnce({ kind: "ConfirmDrop", message: "x", detail: null });
  commands.opContinue.mockResolvedValueOnce("Done");
  confirmMock.mockResolvedValueOnce(true);
  cont(1, "Rebase");
  await settle();
  expect(commands.opContinue).toHaveBeenCalledTimes(3);
  expect(commands.opContinue.mock.calls[2][1]).toBe(true);
  stop();
  detach();
});

test("Skip sends the agreement it asked for, and asks when the core finds a drop the confirmation did not name", async () => {
  const { skip } = await import("../conflicts/finish");
  const { attachFinish } = await import("../conflicts/finish");
  const detach = attachFinish(1);
  const stop = subscribeStatus(1, { status: () => {} });
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a"], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: true, message_refused: false } });
  refreshStatus(1);
  await settle();
  commands.opSkip.mockResolvedValueOnce("Conflicts");
  skip(1, "Rebase");
  await settle();
  expect((confirmMock.mock.calls[0] as unknown as [{ body: string }])[0].body).toContain("Skipping this commit also drops the commits squashed into it.");
  expect(commands.opSkip.mock.calls[0][1]).toBe(true);
  // The status said nothing would go; the core finds otherwise and runs nothing: asked, then sent again.
  confirmMock.mockClear();
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a"], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: false } });
  refreshStatus(1);
  await settle();
  commands.opSkip.mockRejectedValueOnce({ kind: "ConfirmDrop", message: "x", detail: null });
  commands.opSkip.mockResolvedValueOnce("Conflicts");
  skip(1, "Rebase");
  await settle();
  expect(commands.opSkip.mock.calls[1][1]).toBe(false);
  expect(confirmMock).toHaveBeenCalledTimes(2);
  expect((confirmMock.mock.calls[1] as unknown as [{ body: string }])[0].body).toBe("Skipping this commit also drops the commits squashed into it.");
  expect(commands.opSkip.mock.calls[2][1]).toBe(true);
  stop();
  detach();
});

test("a drag measures the lines once, when it starts", async () => {
  await open();
  const spy = vi.spyOn(Element.prototype, "getBoundingClientRect");
  const handle = rows()[3].querySelector("[title='Drag to move']")!;
  fireEvent.pointerDown(handle, { pointerId: 1, clientY: 100 });
  const atStart = spy.mock.calls.length;
  const list = theList();
  for (let y = 90; y > 0; y -= 10) fireEvent.pointerMove(list, { pointerId: 1, clientY: y });
  expect(spy.mock.calls.length).toBe(atStart);
  expect(atStart).toBeLessThanOrEqual(4);
  fireEvent.pointerUp(list, { pointerId: 1 });
  spy.mockRestore();
});

test("Skip of a commit others are joined into says they go with it", async () => {
  const { skip } = await import("../conflicts/finish");
  // The banner that offers Skip follows the status, as here.
  const stop = subscribeStatus(1, { status: () => {} });
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a.txt"], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: true, message_refused: false } });
  refreshStatus(1);
  await settle();
  confirmMock.mockResolvedValueOnce(false);
  skip(1, "Rebase");
  await settle();
  expect(confirmMock).toHaveBeenCalledTimes(1);
  expect((confirmMock.mock.calls[0] as unknown as [{ body: string }])[0].body).toContain("Skipping this commit also drops the commits squashed into it.");
  confirmMock.mockClear();
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a.txt"], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: false } });
  refreshStatus(1);
  await settle();
  confirmMock.mockResolvedValueOnce(false);
  skip(1, "Rebase");
  await settle();
  expect((confirmMock.mock.calls[0] as unknown as [{ body: string }])[0].body).not.toContain("squashed into it");
  stop();
});

describe("a preset from the run's menu", () => {
  const squash = { action: "Squash" as const, ids: [id("d"), id("c"), id("b")] };
  async function openPreset(preset: { action: "Squash" | "Drop"; ids: string[] }) {
    commands.rebaseList.mockResolvedValue(LIST);
    render(<RebaseDialog bench={bench} from={{ Commit: id("a") }} ontoName={null} preset={preset} onClose={onClose} />);
    await settle();
  }
  const actionOf = (r: HTMLElement) => (within(r).getByRole("combobox") as HTMLSelectElement).value;

  test("a squash preset opens with those lines set and the joined message in the oldest's field", async () => {
    await openPreset(squash);
    expect(rows().map(actionOf)).toEqual(["Squash", "Squash", "Squash", "Pick"]);
    const field = screen.getByRole("textbox", { name: "Joined message for aaaaaaa" }) as HTMLTextAreaElement;
    expect(field.value).toBe("debug printing\n\nAdd login form\n\nwip\n\nFix the typo in the login error\n");
    expect(screen.getByText("Result: 1 commit.")).toBeTruthy();
  });

  test("Escape on an untouched preset closes without asking", async () => {
    await openPreset(squash);
    key(document.activeElement ?? document.body, "Escape");
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(confirmMock).not.toHaveBeenCalled();
  });

  test("Rebase sends the plan with the preset's actions", async () => {
    commands.rebaseInteractive.mockResolvedValue("Done");
    await openPreset({ action: "Drop", ids: [id("d"), id("c")] });
    expect(rows().map(actionOf)).toEqual(["Drop", "Drop", "Pick", "Pick"]);
    fireEvent.click(rebaseButton());
    await settle();
    expect(commands.rebaseInteractive).toHaveBeenCalledTimes(1);
    expect(commands.rebaseInteractive.mock.calls[0][1].lines).toEqual([
      { id: id("d"), action: "Drop", message: null },
      { id: id("c"), action: "Drop", message: null },
      { id: id("b"), action: "Pick", message: null },
      { id: id("a"), action: "Pick", message: null },
    ]);
  });
});

describe("a preset naming commits the list lacks", () => {
  // Newer commits off the branch (the oldest on it), and a run reaching above the tip.
  test.each([
    ["Drop", "a newer commit off the branch", [id("e"), id("a")]],
    ["Squash", "a newer commit off the branch", [id("e")]],
    ["Drop", "a run reaching above the tip", [id("f"), id("d"), id("c")]],
  ] as const)("%s, %s: shows `These commits are not all on the current branch.` and no list", async (action, _shape, ids) => {
    commands.rebaseList.mockResolvedValue(LIST);
    render(<RebaseDialog bench={bench} from={{ Commit: ids[ids.length - 1] }} ontoName={null} preset={{ action, ids: [...ids] }} onClose={onClose} />);
    await settle();
    expect(screen.getByText("These commits are not all on the current branch.")).toBeTruthy();
    expect(screen.queryByRole("list", { name: "Commits, newest first" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Rebase" })).toBeNull();
    expect(screen.getByRole("heading").textContent).toBe("Rebase interactively");
  });
});

test("the refusal in place of the list and the one under it are marked `select-text`", async () => {
  commands.rebaseList.mockRejectedValueOnce({ kind: "GitFailed", message: "That commit is not on the current branch." });
  render(<RebaseDialog bench={bench} from={{ Commit: id("a") }} ontoName={null} onClose={onClose} />);
  await settle();
  expect(screen.getByText("That commit is not on the current branch.").classList.contains("select-text")).toBe(true);
  cleanup();
  commands.rebaseInteractive.mockRejectedValue({ kind: "GitFailed", message: "The branch changed since you opened this. Open it again.", detail: null });
  await open(LIST, "main");
  fireEvent.click(rebaseButton());
  await settle();
  expect(screen.getByText("The branch changed since you opened this. Open it again.").classList.contains("select-text")).toBe(true);
});

test("a drag stays right when the list scrolls under it", async () => {
  await open(LIST, "main");
  const order = () => rows().map((r) => within(r).getByText(/^[a-d]{7}$/).textContent);
  // Four lines of 30 px from the top of the window: their middles at 15, 45, 75 and 105.
  const boxes = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const i = rows().indexOf(this as HTMLElement);
    return { top: i * 30, height: 30, bottom: i * 30 + 30, left: 0, right: 100, width: 100, x: 0, y: i * 30, toJSON: () => ({}) } as DOMRect;
  });
  // The newest line, held and moved down.
  fireEvent.pointerDown(rows()[0].querySelector("[title='Drag to move']")!, { pointerId: 1, clientY: 10 });
  // A wheel scrolls the list two lines down under the held line: the pointer at 20 is now
  // over the fourth line's top half (80 in the list), not the second's.
  theList().scrollTop = 60;
  fireEvent.scroll(theList());
  fireEvent.pointerMove(theList(), { pointerId: 1, clientY: 20 });
  fireEvent.pointerUp(theList(), { pointerId: 1 });
  await settle();
  boxes.mockRestore();
  expect(order()).toEqual(["ccccccc", "bbbbbbb", "ddddddd", "aaaaaaa"]);
});

test("a drag in progress when Rebase is pressed moves nothing on release, and a refusal gives the focus back to Rebase", async () => {
  let answer: (v: unknown) => void = () => {};
  commands.rebaseInteractive.mockImplementation(() => new Promise((_, reject) => (answer = reject)));
  await open(LIST, "main");
  const order = () => rows().map((r) => within(r).getByText(/^[a-d]{7}$/).textContent);
  // Hold the oldest line's handle and drag it to the top, then press Rebase by keyboard.
  fireEvent.pointerDown(rows()[3].querySelector("[title='Drag to move']")!, { pointerId: 1, clientY: 100 });
  fireEvent.pointerMove(theList(), { pointerId: 1, clientY: -10 });
  fireEvent.click(rebaseButton());
  fireEvent.pointerUp(theList(), { pointerId: 1 });
  await settle();
  expect(order()).toEqual(["ddddddd", "ccccccc", "bbbbbbb", "aaaaaaa"]);
  expect(commands.rebaseInteractive.mock.calls[0][1].lines.map((l: { id: string }) => l.id)).toEqual([id("d"), id("c"), id("b"), id("a")]);
  await act(async () => answer({ kind: "Busy", message: "Refused.", detail: null }));
  await settle();
  expect(order()).toEqual(["ddddddd", "ccccccc", "bbbbbbb", "aaaaaaa"]);
  expect(document.activeElement).toBe(rebaseButton());
});

test("a refusal that leaves Rebase disabled gives the focus to Cancel", async () => {
  let answer: (v: unknown) => void = () => {};
  commands.rebaseInteractive.mockImplementation(() => new Promise((_, reject) => (answer = reject)));
  await open(LIST, "main");
  fireEvent.click(rebaseButton());
  await settle();
  // While the core worked, the status came to show uncommitted changes.
  commands.status.mockResolvedValue({ staged: [], unstaged: [{ path: "a.txt", old_path: null, kind: "Modified" }], conflicted: [], in_progress: null });
  refreshStatus(1);
  await act(async () => answer({ kind: "Busy", message: "Refused.", detail: null }));
  await settle();
  expect((rebaseButton() as HTMLButtonElement).disabled).toBe(true);
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" }));
});

test("a rebase cancelled while it runs says so when the dialog unlocks", async () => {
  let answer: (v: unknown) => void = () => {};
  commands.rebaseInteractive.mockImplementation(() => new Promise((_, reject) => (answer = reject)));
  await open(LIST, "main");
  fireEvent.click(rebaseButton());
  await settle();
  await act(async () => answer({ kind: "Cancelled", message: "Cancelled.", detail: null }));
  await settle();
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByText("The rebase was cancelled. If Git had begun it, the conflict banner shows it in progress: continue or abort it there.")).toBeTruthy();
});

test("Escape asks about discarding only when a message was typed", async () => {
  const blank = { ...LIST, commits: LIST.commits.map((c, i) => (i === 2 ? { ...c, message: "\n\nAdd login form\n" } : c)) };
  await open(blank);
  // A Reword with a Fixup on it: the field shows the message without its leading blank lines.
  fireEvent.change(within(rows()[2]).getByRole("combobox"), { target: { value: "Reword" } });
  fireEvent.change(within(rows()[1]).getByRole("combobox"), { target: { value: "Fixup" } });
  key(document.body, "Escape");
  await settle();
  expect(confirmMock).not.toHaveBeenCalled();
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("Continue of a rebase with unstaged changes runs: Git decides, and the core's sentence is shown", async () => {
  const { cont } = await import("../conflicts/finish");
  const { notifications } = await import("../notify/store");
  const stop = subscribeStatus(1, { status: () => {} });
  commands.status.mockResolvedValue({
    staged: [],
    unstaged: [{ path: "a", old_path: null, kind: "Modified" }],
    conflicted: [],
    in_progress: "Rebase",
    rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: false },
  });
  refreshStatus(1);
  await settle();
  commands.opContinue.mockRejectedValueOnce({ kind: "GitFailed", message: "Stage your changes or discard them, then continue.", detail: null });
  cont(1, "Rebase");
  await settle();
  expect(confirmMock).not.toHaveBeenCalled();
  expect(commands.opContinue).toHaveBeenCalledTimes(1);
  expect(notifications().some((n) => n.message === "Stage your changes or discard them, then continue.")).toBe(true);
  stop();
});

test("Escape after an error that left a rebase in progress does not say the rebase is cancelled", async () => {
  await open();
  fireEvent.change(within(rows()[0]).getByRole("combobox"), { target: { value: "Reword" } });
  fireEvent.change(screen.getByRole("textbox", { name: "New message for ddddddd" }), { target: { value: "typed" } });
  commands.rebaseInteractive.mockRejectedValueOnce({ kind: "GitFailed", message: "Git could not commit the message you typed.", detail: null });
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: "Rebase", rebase_step: { number: 2, total: 4, drops_joined: false, message_refused: true } });
  fireEvent.click(rebaseButton());
  await settle();
  refreshStatus(1);
  await settle();
  confirmMock.mockResolvedValueOnce(false);
  key(document.activeElement ?? document.body, "Escape");
  await settle();
  const question = (confirmMock.mock.calls[0] as unknown as [{ body: string }])[0];
  expect(question.body).not.toMatch(/cancelled/);
  expect(question.body).toContain("The rebase Git began stays in progress");
});
