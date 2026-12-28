/**
 * The whole app over one stand-in for the core (`test/bindings.ts`): a push held in one
 * tab while the person works in another, a credential prompt in between, and the push
 * refused at the end.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";

vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);

import App from "./App";
import { resetConfirmsForTests } from "./features/confirm/confirm";
import { resetViews, saveView } from "./features/layout/viewState";
import { runningWrite } from "./features/layout/writeGate";
import { clearNotices } from "./features/oplog/Notice";
import { resetOpsForTests } from "./features/remotes/ops";
import { resetPromptsForTests } from "./features/remotes/PromptDialog";
import { commands, emit, resetBindings } from "./test/bindings";
import { passArming } from "./test/clock";
import { quietSteps } from "./test/steps";
import { loadDialogs } from "./features/layout/lazyDialog";

const alpha = { id: 1, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };
const beta = { id: 2, name: "beta", path: "/work/beta", head: { Branch: "trunk" } };

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}

// The palette and the conflict editor are each their own chunk (`lazyDialog`), loaded in the
// app after the first frame: in before any test, so a first open shows them at once.
beforeAll(() => loadDialogs());

beforeEach(() => {
  resetBindings();
  resetOpsForTests();
  resetPromptsForTests();
  resetConfirmsForTests();
  clearNotices();
  // jsdom has no canvas; the graph skips drawing without a context.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  // The core's session: two tabs; activating one is answered by the next read.
  let active = 0;
  let seq = 1;
  commands.sessionRestore.mockImplementation(() =>
    Promise.resolve({ tabs: [alpha, beta], active, recent: [], dropped: [], notices: [], seq: seq++ }),
  );
  commands.tabActivate.mockImplementation((id: number) => {
    active = id === alpha.id ? 0 : 1;
    return Promise.resolve(null);
  });
  commands.refsList.mockImplementation((id: number) =>
    Promise.resolve({
      head: { Branch: id === alpha.id ? "main" : "trunk" },
      locals: [{ name: id === alpha.id ? "main" : "trunk", oid: "a".repeat(40), upstream: "origin/main", upstream_remote: "origin", upstream_branch: "main", ahead: 1, behind: 0, is_head: true }],
      remotes: [],
      tags: [],
      stashes: [],
      remote_names: ["origin"],
      active_remote: "origin",
      worktrees: [],
    }),
  );
});

afterEach(() => {
  cleanup();
  resetViews();
  vi.useRealTimers();
});

test("a push held in one tab, a prompt answered in another, then refused: the person is told, the gate is free, and the first tab is as it was left", async () => {
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();

  // In alpha: a search typed (view state), then a push that the core holds.
  fireEvent.change(screen.getByRole("searchbox", { name: "Search commits" }), { target: { value: "fix login" } });
  let refuse!: (e: unknown) => void;
  commands.pushBranch.mockReturnValue(new Promise((_, reject) => (refuse = reject)));
  fireEvent.click(screen.getByRole("button", { name: "Push" }));
  await settle();
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  const [, branch, , lease, opId] = commands.pushBranch.mock.calls[0];
  expect(branch).toBeNull();
  expect(lease).toBeNull();
  expect(runningWrite(alpha.id)?.opId).toBe(opId);

  // To beta.
  fireEvent.click(screen.getByRole("tab", { name: "alpha" }).closest("[role=tablist]")!.querySelectorAll("[role=tab]")[1]);
  expect(await screen.findByRole("tab", { name: "beta", selected: true })).toBeTruthy();
  await settle();

  // The push asks for a secret: the prompt takes the keyboard.
  await emit("promptRequested", {
    prompt_id: 7,
    text: "Password for 'https://git.example.com': ",
    secret: true,
    context: { op_id: opId, operation: "Push", asker: { kind: "Repository", id: alpha.id, name: "alpha" } },
  });
  const dialog = screen.getByRole("dialog");
  expect(dialog.textContent).toContain("Push in the repository “alpha” asks for a secret");
  const secret = within(dialog).getByLabelText("Secret answer") as HTMLInputElement;
  expect(document.activeElement).toBe(secret);
  // A key aimed at the tab bar behind it does not reach it.
  const behind = screen.getByRole("tab", { name: "beta" });
  expect(fireEvent.keyDown(behind, { key: "ArrowLeft" })).toBe(false);
  expect(commands.tabActivate).not.toHaveBeenCalledWith(alpha.id);
  expect(document.activeElement).toBe(secret);

  fireEvent.change(secret, { target: { value: "hunter2" } });
  passArming();
  fireEvent.submit(dialog);
  expect(commands.promptAnswer).toHaveBeenCalledWith(7, "hunter2");
  expect(screen.queryByRole("dialog")).toBeNull();

  // The remote refuses the push.
  await act(async () => refuse({ kind: "PushRejected", message: "The remote has commits you do not have.", detail: null }));
  await settle();
  const notice = screen.getByRole("alert");
  expect(notice.textContent).toContain("Pushing main in alpha was refused.");
  expect(within(notice).getByRole("button", { name: "Force push…" })).toBeTruthy();
  expect(runningWrite(alpha.id)).toBeNull();

  // Back to alpha: its search is as it was left.
  fireEvent.click(screen.getByRole("tab", { name: "alpha" }));
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  expect((screen.getByRole("searchbox", { name: "Search commits" }) as HTMLInputElement).value).toBe("fix login");
  expect((screen.getByRole("button", { name: "Push" }) as HTMLButtonElement).disabled).toBe(false);
});

test("the status bar shows the active branch with its counts, follows the tab, and is the window's last line", async () => {
  const { container } = render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  const root = container.firstElementChild!;
  expect(root.lastElementChild!.textContent).toContain("main ↑1 ↓0");

  fireEvent.click(screen.getByRole("tab", { name: "beta" }));
  expect(await screen.findByRole("tab", { name: "beta", selected: true })).toBeTruthy();
  await settle();
  expect(root.lastElementChild!.textContent).toContain("trunk ↑1 ↓0");
  expect(root.querySelector("header p")!.textContent).toBe("trunk");
});

test("Cmd+K, type, Enter fetches the active repository", async () => {
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  fireEvent.keyDown(document.body, { key: "k", metaKey: true });
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "fetch" } });
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "Enter" });
  await settle();
  expect(commands.fetchAll).toHaveBeenCalledWith(alpha.id, expect.any(String));
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("the receipt follows the active tab and a fetch in another tab does not replace it", async ({ onTestFinished }) => {
  const { resetStepsForTests } = await import("./features/steps/store");
  resetStepsForTests();
  // Undone whether or not an assertion fails, so nothing leaks to a test after this one.
  onTestFinished(() => {
    commands.stepsList.mockReset();
    commands.stepsList.mockResolvedValue(quietSteps());
    resetStepsForTests();
  });
  const step = (number: number, title: string, main_command: string) => ({
    number,
    kind: title === "Fetch" ? "Fetch" : "Stage",
    title,
    started_ms: 0,
    duration_ms: 31,
    ok: true,
    main_entry: null,
    main_command,
    main_exit_code: 0,
    undo: title === "Fetch" ? { Cannot: "NothingToUndo" } : "CanBeUndone",
    waiting: null,
  });
  const fetch = "git -c protocol.ext.allow=never -c protocol.fd.allow=never fetch --all --prune --progress";
  let betaSteps: unknown[] = [];
  commands.stepsList.mockImplementation((id: number) =>
    Promise.resolve(
      id === alpha.id
        ? { steps: [step(3, "Stage src/a.ts", "git add --all --pathspec-from-file=- --pathspec-file-nul --")], target: { Nothing: { older: false } } }
        : { steps: betaSteps, target: { Nothing: { older: false } } },
    ),
  );
  const { container } = render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  const bar = () => container.firstElementChild!.lastElementChild!;
  expect(within(bar() as HTMLElement).getByRole("button", { name: "Last step: Stage src/a.ts, 31 ms. Show in the operation log." })).toBeTruthy();

  // A fetch ends in beta while alpha is shown.
  betaSteps = [step(1, "Fetch", fetch)];
  await emit("stepsChanged", { id: beta.id });
  await settle();
  expect(bar().textContent).toContain("git add --all --pathspec-from-file=- --pathspec-file-nul -- · 31 ms");
  expect(bar().textContent).not.toContain("fetch");

  fireEvent.click(screen.getByRole("tab", { name: "beta" }));
  expect(await screen.findByRole("tab", { name: "beta", selected: true })).toBeTruthy();
  await settle();
  expect(bar().textContent).toContain("git -c … fetch --all --prune --progress · 31 ms");
});

test("Cmd+Z, Enter undoes the newest step of the active repository", async () => {
  commands.stepsList.mockImplementation((id: number) =>
    Promise.resolve(
      id === alpha.id
        ? { steps: [], target: { Step: { number: 5, title: "Stage a.txt", finish: false, first_command: "GitPerseus puts the saved staging area in place" } } }
        : { steps: [], target: { Nothing: { older: false } } },
    ),
  );
  commands.undoPlan.mockResolvedValue({
    step: 5,
    title: "Undo: Stage a.txt",
    lines: [{ text: "Puts the staging area back as it was.", paths: [] }],
    commands: ["GitPerseus puts the saved staging area in place"],
    refusal: null,
  });
  commands.undoRun.mockResolvedValue({ title: "Stage a.txt", commit_message: null });
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  fireEvent.keyDown(document.body, { key: "z", metaKey: true });
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledWith(alpha.id);
  fireEvent.keyDown(within(screen.getByRole("dialog")).getByRole("button", { name: "Undo" }), { key: "Enter" });
  await settle();
  expect(commands.undoRun).toHaveBeenCalledWith(alpha.id, 5, expect.any(String));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a click on Current branch asks the core for the active tab, and the chip follows the core's answer", async () => {
  commands.graphLen.mockResolvedValue({ generation: 0, known: 0, complete: true, truncated: false, scope: "All", limit: 1000, email: "ana@example.com" });
  let answer!: (len: unknown) => void;
  commands.graphSetScope.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  const chips = screen.getByRole("radiogroup", { name: "Commits shown" });
  const current = within(chips).getByRole("radio", { name: "Current branch" });
  expect(within(chips).getByRole("radio", { name: "All" }).getAttribute("aria-checked")).toBe("true");

  fireEvent.click(current);
  await settle();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  expect(commands.graphSetScope).toHaveBeenCalledWith(alpha.id, "CurrentBranch");
  // Not before the core answers.
  expect(current.getAttribute("aria-checked")).toBe("false");

  await act(async () => answer({ generation: 1, known: 0, complete: false, truncated: false, scope: "CurrentBranch", limit: 1000, email: "ana@example.com" }));
  await settle();
  expect(current.getAttribute("aria-checked")).toBe("true");
  expect(within(chips).getByRole("radio", { name: "All" }).getAttribute("aria-checked")).toBe("false");
});

test("All shown, Mine asked, then All asked before Mine's answer: the last ask is for All", async () => {
  commands.graphLen.mockResolvedValue({ generation: 0, known: 0, complete: true, truncated: false, scope: "All", limit: 1000, email: "ana@example.com" });
  commands.graphSetScope.mockReturnValue(new Promise(() => {}));
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  const chips = screen.getByRole("radiogroup", { name: "Commits shown" });
  const all = within(chips).getByRole("radio", { name: "All" });
  fireEvent.click(within(chips).getByRole("radio", { name: "Mine" }));
  await settle();
  // Mine's answer has not come: All is still the chip shown as checked.
  expect(all.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(all);
  await settle();
  expect(commands.graphSetScope.mock.calls).toEqual([
    [alpha.id, "Mine"],
    [alpha.id, "All"],
  ]);
});

test("with a commit selected, choosing the working row shows the working changes", async () => {
  const oid = "c".repeat(40);
  commands.graphLen.mockResolvedValue({ generation: 0, known: 1, complete: true, truncated: false, scope: "All", limit: 1000, email: null });
  commands.graphRows.mockResolvedValue({
    generation: 0,
    rows: [{ oid, lane: 0, color: 0, edges: [], is_merge: false, summary: "Fix the parser", author: "Avery", time: 0, refs: [] }],
  });
  commands.graphIndexOf.mockResolvedValue({ generation: 0, index: 0, past_limit: false, outside_scope: false });
  commands.status.mockResolvedValue({ staged: [], unstaged: [{ path: "a.txt", old_path: null, kind: "Modified" }], conflicted: [], in_progress: null });
  saveView(alpha.id, { selectedOid: oid });
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  expect(screen.getByRole("complementary", { name: "Commit details" })).toBeTruthy();
  const row = screen.getByRole("button", { name: "Working changes: 1 changed" });
  expect(row.getAttribute("aria-pressed")).toBe("false");

  fireEvent.click(row);
  await settle();
  expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  expect(screen.queryByRole("complementary", { name: "Commit details" })).toBeNull();
  expect(row.getAttribute("aria-pressed")).toBe("true");
});
