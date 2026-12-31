/**
 * The remote operations in the interface: each run's operation id, progress and Cancel; the
 * credential prompts (masking, queueing, withdrawal, focus); a push's force offer and its
 * confirmation, withdrawn when what it names moves; the toolbar while a run holds the gate;
 * the clone dialog and its retry, never keeping a password; the active remote.
 */
import { headOidFromRefs } from "../../test/headOid";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import type { PromptRequest, Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  // Not connected to GitHub: the Clone dialog offers no `Choose from GitHub…`.
  githubStatus: vi.fn(() => Promise.resolve(null)),
  fetchAll: vi.fn(),
  pull: vi.fn(),
  pushBranch: vi.fn(),
  pushTarget: vi.fn(),
  refsList: vi.fn(),
  // HEAD's id, as the references above say it (`useWorkingRow` asks for it when the tree goes clean).
  headOid: vi.fn(),
  opCancel: vi.fn(),
  clone: vi.fn(),
  pickDirectory: vi.fn(),
  promptAnswer: vi.fn(),
  promptCurrent: vi.fn(),
  shellEnvFallback: vi.fn(() => Promise.resolve(null)),
  promptHelperMissing: vi.fn(() => Promise.resolve(null)),
  // No new version of GitPerseus.
  updateCheck: vi.fn(() => Promise.resolve(null)),
  status: vi.fn(),
  // A pull that stops with conflicts: the setting to resolve them at once is off, and the
  // banner reads the files resolved automatically (none).
  settingsGet: vi.fn(() => Promise.resolve({ auto_resolve_conflicts: false })),
  conflictAutoResolved: vi.fn(() => Promise.resolve([])),
  // The app around the clone dialog.
  appVersion: vi.fn(),
  startupCheck: vi.fn(),
  sessionRestore: vi.fn(),
}));
type Listener = (e: { payload: unknown }) => void;
const { listeners, event } = vi.hoisted(() => {
  const listeners = { map: new Map<string, Listener[]>() };
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.map.set(name, (listeners.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return { listeners, event };
});
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    opProgress: event("progress"),
    clonePasswordIgnored: event("passwordIgnored"),
    promptRequested: event("promptRequested"),
    promptWithdrawn: event("promptWithdrawn"),
    githubSignInNeeded: event("githubSignInNeeded"),
    githubSignInBlocked: event("githubSignInBlocked"),
    githubSignInPushBlocked: event("githubSignInPushBlocked"),
    repoChanged: event("changed"),
    repoGone: event("gone"),
    opLogAdded: event("opLogAdded"),
  },
}));
// The repository's panes have their own tests; the clone test is about tabs.
vi.mock("../layout/Workspace", () => ({ Workspace: () => null }));

import { passArming } from "../../test/clock";
import App from "../../App";
import { resetConfirmsForTests } from "../confirm/confirm";
import { runningWrite, runWrite } from "../layout/writeGate";
import { confirm } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { ConflictBanner } from "../conflicts/ConflictBanner";
import { clearNotices, Notices } from "../oplog/Notice";
import { notifications, setActiveRepo } from "../notify/store";
import type { Workbench } from "../refs/actions";
import { fetchRepo, pushRepo, resetOpsForTests } from "./ops";
import { RunningIndicator } from "../status/RunningIndicator";
import { PASSWORD_IGNORED } from "./ops";
import { KEYBOARD_CLOSE_QUIET_MS, PromptLayer, resetPromptsForTests } from "./PromptDialog";
import { Toolbar } from "./Toolbar";
import { loadDialogs } from "../layout/lazyDialog";

// The dialogs' chunks load once before the tests, as the app loads them after its first frame.
beforeAll(() => loadDialogs());

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const LOCAL = "a".repeat(40);
const TRACKING = "b".repeat(40);

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}

async function emit(name: string, payload: unknown) {
  await act(async () => {
    for (const l of listeners.map.get(name) ?? []) l({ payload });
  });
}

const status = (over: object = {}) => ({ staged: [], unstaged: [], conflicted: [], in_progress: null, ...over });

const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [{ name: "main", oid: LOCAL, upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", upstream_kind: { Remote: { remote: "origin", branch: "main" } }, ahead: 1, behind: 1, is_head: true, worktree: null }],
  remotes: [{ name: "origin/main", oid: TRACKING }],
  tags: [],
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};

/** Subjects watched by repository 1's actions, as the workspace keeps them. */
const watches = new Set<{ still: (r: Refs_Serialize) => boolean; ctrl: AbortController }>();

/** The toolbar of repository 1 with what shows its results, as the app mounts them. */
function Repo() {
  const bench: Workbench = {
    repoId: 1,
    refs: () => REFS,
    watch(still) {
      const entry = { still, ctrl: new AbortController() };
      watches.add(entry);
      return { signal: entry.ctrl.signal, stop: () => watches.delete(entry) };
    },
    openDialog: () => {},
  };
  return (
    <>
      <Notices />
      <Toolbar bench={bench} refs={REFS} name="app" head={REFS.head} />
      <ConflictBanner repoId={1} />
      <ConfirmDialog />
      <PromptLayer />
      <RunningIndicator repoId={1} />
    </>
  );
}

const fetchContext = {
  op_id: "0b7c4f2e-1d3a-4c5b-8e9f-a0b1c2d3e4f5",
  operation: "Fetch" as const,
  asker: { kind: "Repository" as const, id: 1, name: "app" },
};
const prompt = (over: Partial<PromptRequest> = {}): PromptRequest => ({
  prompt_id: 1,
  text: "Password for 'https://git.example.com': ",
  secret: true,
  context: fetchContext,
  ...over,
});

/** The running indicator's visible part, or null while nothing runs. */
const indicator = () => screen.queryByRole("group", { name: "Running operations" });
/** The one region the running indicator speaks through. */
const spokenRegion = () => document.querySelector<HTMLElement>("[data-mg-indicator] [role=status]")!;
const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map.clear();
  watches.clear();
  resetOpsForTests();
  resetPromptsForTests();
  resetConfirmsForTests();
  clearNotices();
  // No tab is the shown one unless a test says so: a refused push's question waits for a press.
  setActiveRepo(null);
  commands.status.mockResolvedValue(status());
  commands.opCancel.mockResolvedValue(null);
  commands.promptAnswer.mockResolvedValue(null);
  commands.promptCurrent.mockResolvedValue([]);
  commands.refsList.mockResolvedValue(REFS);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("Fetch, Pull and Push each create an op_id, show progress, and clear on completion", async () => {
  render(<Repo />);
  await settle();
  const cases = [
    { label: "Fetch", command: commands.fetchAll, result: null, opIdAt: 1 },
    { label: "Pull", command: commands.pull, result: "Done", opIdAt: 2 },
    { label: "Push", command: commands.pushBranch, result: null, opIdAt: 4 },
  ];
  const seen: string[] = [];
  for (const c of cases) {
    const run = deferred<unknown>();
    c.command.mockReturnValueOnce(run.promise);
    fireEvent.click(button(c.label));
    await settle();
    expect(c.command).toHaveBeenCalledTimes(1);
    const args = c.command.mock.calls[0];
    expect(args[0]).toBe(1);
    if (c.label === "Push") expect(args[1]).toBeNull();
    const opId = args[c.opIdAt] as string;
    expect(opId).toMatch(UUID);
    seen.push(opId);

    expect(indicator()!.textContent).toContain("Starting…");
    await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 42 });
    expect(indicator()!.textContent).toContain("Receiving objects 42%");
    // Another operation's progress is not this one's.
    await emit("progress", { op_id: "11111111-2222-4333-8444-555555555555", phase: "Writing objects", percent: 99 });
    expect(indicator()!.textContent).not.toContain("Writing objects");

    await act(async () => run.resolve(c.result));
    await settle();
    expect(indicator()).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  }
  expect(new Set(seen).size).toBe(3);
});

test("Cancel calls op_cancel with that op_id", async () => {
  render(<Repo />);
  await settle();
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Fetch"));
  await settle();
  const opId = commands.fetchAll.mock.calls[0][1];

  fireEvent.click(within(indicator()!).getByRole("button", { name: "Cancel Fetching app" }));
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
  const cancelling = within(indicator()!).getByRole("button", { name: "Cancel Fetching app" });
  expect(cancelling.textContent).toBe("Cancelling…");
  expect(cancelling).toHaveProperty("disabled", true);

  // A cancellation the person asked for is a result, not an error.
  await act(async () => run.reject({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await settle();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(within(indicator()!).getByText(/cancelled\./)).toBeTruthy();
  expect(button("Fetch").disabled).toBe(false);
});

test("the repository going away cancels its running fetch", async () => {
  render(<Repo />);
  await settle();
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Fetch"));
  await settle();
  await emit("gone", { id: 2 });
  expect(commands.opCancel).not.toHaveBeenCalled();
  await emit("gone", { id: 1 });
  expect(commands.opCancel).toHaveBeenCalledWith(commands.fetchAll.mock.calls[0][1]);
  await act(async () => run.reject({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await settle();
  expect(screen.queryByRole("alert")).toBeNull();
});

test("PromptDialog masks input when secret is true and shows it when false", async () => {
  render(<Repo />);
  await settle();
  await emit("promptRequested", prompt());
  const dialog = screen.getByRole("dialog");
  // Who asks, then Git's own text.
  expect(dialog.textContent).toContain("Fetch in the repository “app” asks for a secret");
  expect(dialog.textContent).toContain("Password for 'https://git.example.com': ");
  const secret = within(dialog).getByLabelText("Secret answer") as HTMLInputElement;
  expect(secret.type).toBe("password");
  expect(secret.getAttribute("autocomplete")).toBe("off");
  expect(secret.getAttribute("autocorrect")).toBe("off");
  expect(secret.getAttribute("spellcheck")).toBe("false");
  expect(document.activeElement).toBe(secret);
  expect(within(dialog).queryByRole("button", { name: /show/i })).toBeNull();

  fireEvent.change(secret, { target: { value: "hunter2" } });
  passArming();
  fireEvent.submit(dialog);
  expect(commands.promptAnswer).toHaveBeenCalledWith(1, "hunter2");
  expect(secret.value).toBe("");
  expect(screen.queryByRole("dialog")).toBeNull();
  // Sent once: the same id again is not shown.
  await emit("promptRequested", prompt());
  expect(screen.queryByRole("dialog")).toBeNull();

  await emit("promptRequested", prompt({ prompt_id: 2, text: "Username for 'https://git.example.com': ", secret: false }));
  const visible = screen.getByLabelText("Answer") as HTMLInputElement;
  expect(visible.type).toBe("text");
  expect(visible.getAttribute("autocomplete")).toBe("off");
  fireEvent.change(visible, { target: { value: "alice" } });
  passArming();
  fireEvent.submit(screen.getByRole("dialog"));
  expect(commands.promptAnswer).toHaveBeenLastCalledWith(2, "alice");
  expect(commands.promptAnswer).toHaveBeenCalledTimes(2);
});

test("closing PromptDialog answers None", async () => {
  render(<Repo />);
  await settle();
  await emit("promptRequested", prompt());
  const dialog = screen.getByRole("dialog");
  expect(dialog.textContent).toContain("Refusing answers nothing, so the fetch fails to sign in.");
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "half-typed" } });
  fireEvent.keyDown(field, { key: "Escape" });
  expect(commands.promptAnswer).toHaveBeenCalledWith(1, null);
  expect(field.value).toBe("");
  expect(screen.queryByRole("dialog")).toBeNull();

  await emit("promptRequested", prompt({ prompt_id: 2 }));
  fireEvent.click(button("Refuse"));
  expect(commands.promptAnswer).toHaveBeenLastCalledWith(2, null);
  expect(commands.promptAnswer).toHaveBeenCalledTimes(2);
});

test("prompt text renders as text", async () => {
  render(<Repo />);
  await settle();
  const text = "<img src=x onerror=alert(1)><b>Are you sure</b> you want to continue connecting\n(yes/no/[fingerprint])? ";
  await emit("promptRequested", prompt({ text, secret: false }));
  const dialog = screen.getByRole("dialog");
  expect(dialog.querySelector("img, b")).toBeNull();
  const shown = within(dialog).getByText((_, el) => el?.tagName === "P" && el.textContent === text);
  expect(shown.className).toContain("whitespace-pre-wrap");
  expect(shown.classList).toContain("select-text");
  // A yes/no question is answered by typing, not by buttons that hide what was asked.
  expect(within(dialog).queryByRole("button", { name: /^yes$/i })).toBeNull();
});

test("a prompt raised before the app listened is shown once, and a withdrawn one closes and is cleared", async () => {
  commands.promptCurrent.mockResolvedValue([prompt()]);
  render(<Repo />);
  await settle();
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  await emit("promptRequested", prompt());
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "typed" } });
  await emit("promptWithdrawn", { prompt_id: 1 });
  expect(field.value).toBe("");
  expect(screen.queryByLabelText("Secret answer")).toBeNull();
  expect(screen.getByRole("dialog").textContent).toContain("no longer needs this.Nothing was sent.");
  // A pointer click (detail 1) closes it at once.
  fireEvent.click(button("Close"), { detail: 1 });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(commands.promptAnswer).not.toHaveBeenCalled();
});

/** Every editable element's text, to see that none received a character. */
function typedAnywhere(): string {
  return [...document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")].map((el) => el.value).join("");
}

test("a passphrase typed straight through a withdrawal reaches nothing, and the queued prompt waits for a quiet close", async () => {
  const user = userEvent.setup();
  render(
    <>
      <textarea aria-label="Commit message" />
      <Repo />
    </>,
  );
  await settle();
  const message = screen.getByLabelText("Commit message") as HTMLTextAreaElement;
  message.focus();
  await emit("promptRequested", prompt({ text: "Enter passphrase for key '/Users/me/.ssh/id_ed25519': " }));
  await emit("promptRequested", prompt({ prompt_id: 2, text: "Password for 'https://other.example': " }));
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  expect(document.activeElement).toBe(field);
  // Only the clock is faked: the time between keys stays zero, as for fast typing.
  vi.useFakeTimers({ toFake: ["Date"] });
  await user.keyboard("correct");
  expect(field.value).toBe("correct");

  await emit("promptWithdrawn", { prompt_id: 1 });
  expect(field.value).toBe("");
  await user.keyboard(" horse battery staple{Enter}");
  await settle();
  // Still the notice; the queued prompt has not mounted; nothing was sent or typed anywhere.
  expect(screen.getByRole("dialog").textContent).toContain("no longer needs this");
  expect(screen.getByRole("dialog").textContent).toContain("Stop typing to close this with the keyboard.");
  expect(screen.queryByLabelText("Secret answer")).toBeNull();
  expect(commands.promptAnswer).not.toHaveBeenCalled();
  expect(typedAnywhere()).toBe("");
  expect(document.activeElement).toBe(button("Close"));
  expect(document.activeElement).not.toBe(message);

  // Each key restarts the quiet moment: a key just short of it does not close.
  vi.setSystemTime(Date.now() + KEYBOARD_CLOSE_QUIET_MS - 1);
  await user.keyboard("{Enter}");
  expect(screen.getByRole("dialog").textContent).toContain("no longer needs this");

  // After a quiet moment, Enter closes it and the queued prompt appears, empty.
  vi.setSystemTime(Date.now() + KEYBOARD_CLOSE_QUIET_MS);
  await user.keyboard("{Enter}");
  await settle();
  const next = screen.getByLabelText("Secret answer") as HTMLInputElement;
  expect(screen.getByRole("dialog").textContent).toContain("Password for 'https://other.example': ");
  expect(next.value).toBe("");
  expect(document.activeElement).toBe(next);
  expect(commands.promptAnswer).not.toHaveBeenCalled();
  expect(message.value).toBe("");
});

test("a click on Close closes the notice at once, and focus is left off the text field", async () => {
  const user = userEvent.setup();
  render(
    <>
      <textarea aria-label="Commit message" />
      <Repo />
    </>,
  );
  await settle();
  const message = screen.getByLabelText("Commit message") as HTMLTextAreaElement;
  message.focus();
  await emit("promptRequested", prompt());
  await user.keyboard("hun");
  await emit("promptWithdrawn", { prompt_id: 1 });
  await user.click(button("Close"));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).not.toBe(message);
  await user.keyboard("ter2");
  expect(typedAnywhere()).toBe("");
  expect(commands.promptAnswer).not.toHaveBeenCalled();
});

test("after the person's own Send, focus goes back to where it was", async () => {
  render(
    <>
      <textarea aria-label="Commit message" />
      <Repo />
    </>,
  );
  await settle();
  const message = screen.getByLabelText("Commit message");
  message.focus();
  await emit("promptRequested", prompt());
  fireEvent.change(screen.getByLabelText("Secret answer"), { target: { value: "pw" } });
  passArming();
  fireEvent.submit(screen.getByRole("dialog"));
  await settle();
  expect(document.activeElement).toBe(message);
});

test("who asks is isolated and bounded, so the field and buttons stay in view", async () => {
  render(<Repo />);
  await settle();
  const long = "\u202e" + "x".repeat(2000);
  await emit("promptRequested", prompt({ context: { ...fetchContext, asker: { kind: "Repository", id: 1, name: long } } }));
  const title = screen.getByRole("heading", { level: 2 });
  expect(title.className).toContain("max-h-24");
  expect(title.className).toContain("overflow-y-auto");
  expect(title.querySelector("bdi")?.textContent).toBe(long);
  expect(screen.getByLabelText("Secret answer")).toBeTruthy();
  expect(button("Send")).toBeTruthy();
});

test("queued prompts are shown one at a time, oldest first, each answered to its own id", async () => {
  render(<Repo />);
  await settle();
  await emit("promptRequested", prompt({ prompt_id: 4, text: "Password for 'b': " }));
  await emit("promptRequested", prompt({ prompt_id: 3, text: "Username for 'a': ", secret: false }));
  expect(screen.getByRole("dialog").textContent).toContain("Username for 'a'");
  expect(screen.getByRole("dialog").textContent).toContain("1 more waiting");
  fireEvent.change(screen.getByLabelText("Answer"), { target: { value: "alice" } });
  passArming();
  fireEvent.submit(screen.getByRole("dialog"));
  expect(commands.promptAnswer).toHaveBeenLastCalledWith(3, "alice");
  const next = screen.getByLabelText("Secret answer") as HTMLInputElement;
  expect(next.value).toBe("");
  fireEvent.change(next, { target: { value: "pw" } });
  passArming();
  fireEvent.submit(screen.getByRole("dialog"));
  expect(commands.promptAnswer).toHaveBeenLastCalledWith(4, "pw");
});

test("a prompt over an open confirmation takes every key, and the confirmation never takes the prompt's focus", async () => {
  render(<Repo />);
  await settle();
  const answered = vi.fn();
  const withdraw = new AbortController();
  act(() => {
    confirm({ title: "Drop stash 0?", body: "Lost.", action: "Drop", danger: true, signal: withdraw.signal }).then(answered);
  });
  expect(document.activeElement).toBe(button("Cancel"));

  await emit("promptRequested", prompt());
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  expect(document.activeElement).toBe(field);
  // The confirmation below is inert and out of reach.
  const alert = document.querySelector("[data-confirm-dialog]")!;
  expect(alert.closest("[inert]")).not.toBeNull();
  fireEvent.change(field, { target: { value: "pw" } });
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.keyDown(alert, { key: "Escape" });
  fireEvent.click(within(alert as HTMLElement).getByText("Drop"));
  await settle();
  expect(answered).not.toHaveBeenCalled();
  passArming();
  fireEvent.submit(screen.getByRole("dialog"));
  expect(commands.promptAnswer).toHaveBeenCalledWith(1, "pw");
  await settle();
  // The prompt gone, the confirmation is live again, focused on Cancel.
  expect(alert.closest("[inert]")).toBeNull();
  expect(document.activeElement?.textContent).toBe("Cancel");
  expect(answered).not.toHaveBeenCalled();

  // The other way round: a confirmation asked while a prompt is open leaves focus in it.
  await emit("promptRequested", prompt({ prompt_id: 2 }));
  const second = screen.getByLabelText("Secret answer");
  act(() => {
    confirm({ title: "Discard?", body: "Lost.", action: "Discard", danger: true, signal: withdraw.signal });
  });
  await settle();
  expect(document.activeElement).toBe(second);
  act(() => withdraw.abort());
  await settle();
  expect(answered).toHaveBeenCalledWith(false);
});

/** The notice of a rejected push. */
const rejection = () => screen.getAllByRole("alert").find((n) => n.textContent?.includes("refused"))!;

test("Push offers force only after a rejection, as a button on its notice, and asks for confirmation naming --force-with-lease", async () => {
  render(<Repo />);
  await settle();
  // An accepted push offers nothing.
  commands.pushBranch.mockResolvedValueOnce(null);
  fireEvent.click(button("Push"));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  expect(commands.pushTarget).not.toHaveBeenCalled();

  // Any other failure is a notice, without force.
  commands.pushBranch.mockRejectedValueOnce({ kind: "GitFailed", message: "pre-receive hook declined", detail: "! [remote rejected]" });
  fireEvent.click(button("Push"));
  await settle();
  expect(screen.getByRole("alert").textContent).toContain("pre-receive hook declined");
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  clearNotices();

  // A rejection as behind: a notice naming the repository and the branch; with its tab not
  // the one shown, nothing opens by itself.
  commands.pushBranch.mockRejectedValueOnce({ kind: "PushRejected", message: "The push was refused: origin/main has commits that this branch does not have.", detail: "! [rejected] main -> main (fetch first)" });
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(button("Push"));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(rejection().textContent).toContain("app");
  expect(rejection().textContent).toContain("main");
  expect(rejection().textContent).toContain("origin/main has commits that this branch does not have");
  expect(commands.pushTarget).not.toHaveBeenCalled();

  // The person presses Force push…: the confirmation names the command and the leased commit.
  fireEvent.click(within(rejection()).getByRole("button", { name: "Force push…" }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("Force push main to origin/main?");
  expect(dialog.textContent).toContain("git push --force-with-lease");
  expect(dialog.textContent).toContain(`still at ${TRACKING.slice(0, 7)}`);
  expect(dialog.textContent).toContain("including commits other people pushed there");

  commands.pushBranch.mockRejectedValueOnce({ kind: "GitFailed", message: "The forced push was refused: origin/main is no longer at bbbbbbbbbb, the commit you confirmed.", detail: "(stale info)" });
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Force push" }));
  await settle();
  // A yes asks the last question; nothing is sent before its yes.
  expect(commands.pushBranch).toHaveBeenCalledTimes(3);
  const last = screen.getByRole("alertdialog");
  expect(last.textContent).toContain("Replace origin/main for good?");
  expect(last.textContent).toContain("This is the last question.");
  expect(last.textContent).toContain("the commits on origin/main that main does not contain are removed from the remote, for everyone");
  expect(last.textContent).toContain("The app cannot undo a push.");
  passArming();
  fireEvent.click(within(last).getByRole("button", { name: "Yes, force push" }));
  await settle();
  const forced = commands.pushBranch.mock.calls[3];
  expect(forced[0]).toBe(1);
  // The toolbar's push: the current branch.
  expect(forced[1]).toBeNull();
  // Its upstream: no destination named.
  expect(forced[2]).toBeNull();
  // The lease, with the remote, branch and source confirmed (the core refuses any other).
  expect(forced[3]).toEqual({ lease: TRACKING, remote: "origin", branch: "main", source: "main", source_oid: LOCAL });
  expect(forced[4]).toMatch(UUID);
  // A refused forced push is shown, and force is not offered again.
  expect(screen.getByRole("alert").textContent).toContain("no longer at");
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushTarget).toHaveBeenCalledTimes(1);
});

/** Pushes and is rejected as behind; returns the rejection notice. */
async function rejectPush() {
  commands.pushBranch.mockRejectedValueOnce({ kind: "PushRejected", message: "The push was refused.", detail: null });
  fireEvent.click(button("Push"));
  await settle();
  return rejection();
}

/** Pushes, is rejected as behind, and opens the force confirmation from the notice. */
async function openForceConfirmation() {
  const notice = await rejectPush();
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  return screen.getByRole("alertdialog");
}

test("cancelling the force confirmation sends nothing, and the notice still offers it", async () => {
  render(<Repo />);
  await settle();
  const dialog = await openForceConfirmation();
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
});

test("Force push… while another write runs asks nothing and keeps its card; it says, as information, what to wait for", async () => {
  render(<Repo />);
  await settle();
  const notice = await rejectPush();
  let finish!: (v: null) => void;
  act(() => void runWrite(1, "Fetching app", () => new Promise<null>((r) => (finish = r))));
  try {
    fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
    await settle();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(commands.pushTarget).not.toHaveBeenCalled();
    expect(notifications().find((n) => n.message === "Wait for “Fetching app” to finish.")?.kind).toBe("info");
    expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  } finally {
    await act(async () => finish(null));
    await settle();
  }
});

test("a write that starts while the force confirmation is open blocks Force push with the reason; the card stays until the push is sent", async () => {
  render(<Repo />);
  await settle();
  const dialog = await openForceConfirmation();
  let finish!: (v: null) => void;
  act(() => void runWrite(1, "Fetching app", () => new Promise<null>((r) => (finish = r))));
  passArming();
  const action = within(dialog).getByRole("button", { name: "Force push" });
  try {
    expect(action.getAttribute("aria-disabled")).toBe("true");
    expect(action.title).toBe("Wait for “Fetching app” to finish");
    fireEvent.click(action);
    await settle();
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    expect(commands.pushBranch).toHaveBeenCalledTimes(1);
    expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  } finally {
    await act(async () => finish(null));
    await settle();
  }
  commands.pushBranch.mockResolvedValueOnce(null);
  fireEvent.click(action);
  await settle();
  // The last question; its yes sends the forced push.
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Yes, force push" }));
  await settle();
  expect(commands.pushBranch).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
});

/** A references change of repository 1, read as `r`. */
async function refsChange(r: Refs_Serialize) {
  commands.refsList.mockResolvedValue(r);
  await emit("changed", { id: 1, scopes: ["Refs"] });
  await settle();
}

test("the force confirmation is withdrawn when HEAD, the branch or the remote-tracking branch moves", async () => {
  render(<Repo />);
  await settle();
  const moved: Refs_Serialize[] = [
    { ...REFS, remotes: [{ name: "origin/main", oid: "c".repeat(40) }] },
    { ...REFS, locals: [{ ...REFS.locals[0], oid: "d".repeat(40) }] },
    { ...REFS, head: { Branch: "other" } },
    // HEAD switched to another branch at the same commit with the same upstream.
    { ...REFS, head: { Branch: "other" }, locals: [{ ...REFS.locals[0], is_head: false, worktree: null }, { ...REFS.locals[0], name: "other" }] },
  ];
  for (const refs of moved) {
    commands.refsList.mockResolvedValue(REFS);
    await openForceConfirmation();
    // A read that shows nothing moved keeps it open.
    await refsChange(REFS);
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    await refsChange(refs);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    clearNotices();
  }
  // Only the four rejected pushes were sent; nothing was forced.
  expect(commands.pushBranch).toHaveBeenCalledTimes(4);
  expect(commands.pushBranch.mock.calls.every((c) => c[3] === null)).toBe(true);
});

test("a references change while the force offer reads where the push goes withdraws the confirmation", async () => {
  render(<Repo />);
  await settle();
  commands.refsList.mockResolvedValue(REFS);
  const notice = await rejectPush();
  let target = (_: unknown) => {};
  commands.pushTarget.mockReturnValueOnce(new Promise((r) => (target = r)));
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  // The branch moves before the push target answers; the offer's own read saw it before.
  const plan = { source: "main", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false };
  commands.pushTarget.mockResolvedValue(plan);
  await refsChange({ ...REFS, locals: [{ ...REFS.locals[0], oid: "d".repeat(40) }] });
  await act(async () => target(plan));
  await settle();
  // Read again: the branch is not where the push would take it from; nothing is asked.
  expect(commands.pushTarget).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
});

test("the force confirmation names and sends the source the push target gives, and is withdrawn when the current branch is no longer it", async () => {
  render(<Repo />);
  await settle();
  commands.refsList.mockResolvedValue(REFS);
  const dialog = await openForceConfirmation();
  expect(dialog.textContent).toContain("Force push main to origin/main?");
  expect(dialog.textContent).toContain(`your main (${LOCAL.slice(0, 7)})`);
  // The current branch is no longer the source the dialog named: withdrawn, nothing sent.
  await refsChange({ ...REFS, head: { Branch: "other" }, locals: [{ ...REFS.locals[0], name: "other" }] });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  clearNotices();

  // The push target names another source than the references read (HEAD switched between
  // the two reads): no confirmation opens, nothing is forced.
  commands.refsList.mockResolvedValue(REFS);
  await rejectPush();
  commands.pushTarget.mockResolvedValueOnce({ source: "other", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(rejection()).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  // Nor when it names another commit of the same branch.
  clearNotices();
  await rejectPush();
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: "f".repeat(40), remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(rejection()).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushBranch.mock.calls.every((c) => c[3] === null)).toBe(true);
});

/** `REFS` with `fork` configured too, and `over` applied. */
const withFork = (over: Partial<Refs_Serialize>): Refs_Serialize => ({ ...REFS, remote_names: ["fork", "origin"], ...over });
/** `REFS` with the head branch's configured upstream set to `remote` and `branch`. */
const upstreamOn = (remote: string | null, branch: string | null): Refs_Serialize =>
  withFork({
    locals: [
      {
        ...REFS.locals[0],
        upstream_remote: remote,
        upstream_branch: branch,
        upstream_kind: remote === null || branch === null ? null : remote === "." ? { Local: { branch } } : { Remote: { remote, branch } },
      },
    ],
  });

test("the force confirmation is withdrawn when the head branch's upstream changes", async () => {
  render(<Repo />);
  await settle();
  const changed: Refs_Serialize[] = [upstreamOn("fork", "main"), upstreamOn("origin", "trunk"), upstreamOn(null, null)];
  for (const refs of changed) {
    commands.refsList.mockResolvedValue(REFS);
    await openForceConfirmation();
    await refsChange(withFork({}));
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    await refsChange(refs);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    clearNotices();
  }
  // Nothing was forced.
  expect(commands.pushBranch.mock.calls.every((c) => c[3] === null)).toBe(true);
});

test("a change of the active remote keeps the force offer of a branch whose upstream is on a remote: its push never depended on it (B170)", async () => {
  render(<Repo />);
  await settle();
  commands.refsList.mockResolvedValue(REFS);
  await openForceConfirmation();
  await refsChange(withFork({ active_remote: "fork" }));
  expect(screen.getByRole("alertdialog")).toBeTruthy();
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  // The notice alone stays too.
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  await refsChange(withFork({ active_remote: "origin" }));
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
});

test("the Force push… notice is withdrawn once the push would go elsewhere than where it was refused", async () => {
  render(<Repo />);
  await settle();
  // A read where the destination is the same keeps it; a change of the upstream withdraws it.
  commands.refsList.mockResolvedValue(REFS);
  await rejectPush();
  await refsChange({ ...REFS, remotes: [{ name: "origin/main", oid: "e".repeat(40) }] });
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  await refsChange(upstreamOn("fork", "main"));
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();

  // Changed before any read reached the notice: pressing it withdraws it and asks nothing.
  clearNotices();
  commands.refsList.mockResolvedValue(withFork({}));
  await refsChange(withFork({}));
  const notice = await rejectPush();
  commands.refsList.mockResolvedValue(upstreamOn("origin", "trunk"));
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: LOCAL, remote: "origin", branch: "trunk", tracking: "origin/trunk", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  expect(commands.pushBranch.mock.calls.every((c) => c[3] === null)).toBe(true);
});

test("a push rejected while its toolbar is gone (another tab shown) is still told, and force can still be asked for", async () => {
  const run = deferred<null>();
  commands.pushBranch.mockReturnValueOnce(run.promise);
  const { rerender } = render(<Repo />);
  await settle();
  fireEvent.click(button("Push"));
  await settle();
  // Another tab is shown: this repository's toolbar and workspace are gone.
  rerender(
    <>
      <Notices />
      <ConfirmDialog />
    </>,
  );
  await act(async () => run.reject({ kind: "PushRejected", message: "The push was refused.", detail: null }));
  await settle();
  const notice = rejection();
  expect(notice.textContent).toContain("app");
  expect(notice.textContent).toContain("main");
  expect(screen.queryByRole("alertdialog")).toBeNull();
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("Force push main to origin/main?");
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
});

test("after a rejection the references change: the notice stays and its confirmation leases on the new commit", async () => {
  render(<Repo />);
  await settle();
  const notice = await rejectPush();
  const fetched = { ...REFS, remotes: [{ name: "origin/main", oid: "e".repeat(40) }] };
  await refsChange(fetched);
  expect(rejection()).toBe(notice);
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: "e".repeat(40), sets_upstream: false });
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain(`still at ${"e".repeat(7)}`);
});

const MOVED = "The remote branch moved. Push again to see what a forced push does now.";
const said = (text: string) => screen.queryAllByRole("status").concat(screen.queryAllByRole("alert")).some((n) => n.textContent?.includes(text));

test("a force offer that no longer holds says so in words, in each of its three ways (B150)", async () => {
  render(<Repo />);
  await settle();
  // (b) The confirmation is withdrawn because the remote-tracking branch moved (a background fetch).
  commands.refsList.mockResolvedValue(REFS);
  await openForceConfirmation();
  expect(said(MOVED)).toBe(false);
  await refsChange({ ...REFS, remotes: [{ name: "origin/main", oid: "c".repeat(40) }] });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(said(MOVED)).toBe(true);
  // Under its repository, as every notice about one.
  expect(notifications().find((n) => n.message === MOVED)?.repoId).toBe(1);
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  clearNotices();

  // (a) The two reads disagree at the press: nothing opens, and the person is told.
  commands.refsList.mockResolvedValue(REFS);
  await rejectPush();
  commands.pushTarget.mockResolvedValueOnce({ source: "other", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(rejection()).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(said(MOVED)).toBe(true);
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
  clearNotices();

  // (c) The push would now go elsewhere: the stale offer is dismissed, and the person is told.
  commands.refsList.mockResolvedValue(REFS);
  const notice = await rejectPush();
  commands.refsList.mockResolvedValue(upstreamOn("origin", "trunk"));
  commands.pushTarget.mockResolvedValueOnce({ source: "main", source_oid: LOCAL, remote: "origin", branch: "trunk", tracking: "origin/trunk", tracking_oid: TRACKING, sets_upstream: false });
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(said(MOVED)).toBe(true);
  // Cancelled by the person: no words.
  clearNotices();
  commands.refsList.mockResolvedValue(REFS);
  const dialog = await openForceConfirmation();
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(said(MOVED)).toBe(false);
  expect(commands.pushBranch.mock.calls.every((c) => c[3] === null)).toBe(true);
});

const PLAN = { source: "main", source_oid: LOCAL, remote: "origin", branch: "main", tracking: "origin/main", tracking_oid: TRACKING, sets_upstream: false };

/** With repository 1's tab shown: pushes, is rejected as behind; returns the first confirmation, opened by itself. */
async function rejectShown() {
  setActiveRepo(1);
  commands.pushTarget.mockResolvedValueOnce(PLAN);
  await rejectPush();
  return screen.getByRole("alertdialog");
}

/** Answers yes to the open confirmation, once it is armed. */
async function yes(name: string) {
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name }));
  await settle();
}

test("a push refused while its tab is shown asks the force question by itself; the notice keeps its button", async () => {
  render(<Repo />);
  await settle();
  const dialog = await rejectShown();
  expect(dialog.textContent).toContain("Force push main to origin/main?");
  expect(dialog.textContent).toContain("git push --force-with-lease");
  expect(commands.pushTarget).toHaveBeenCalledTimes(1);
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  // Escape sends nothing; the button is the way back to the question.
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  commands.pushTarget.mockResolvedValueOnce(PLAN);
  fireEvent.click(within(rejection()).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("Force push main to origin/main?");
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
});

test("a push refused while another tab is shown only posts the notice", async () => {
  render(<Repo />);
  await settle();
  setActiveRepo(2);
  await rejectPush();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushTarget).not.toHaveBeenCalled();
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
});

test("a yes to the force question then a no to the last one sends nothing and keeps the notice's button", async () => {
  render(<Repo />);
  await settle();
  await rejectShown();
  await yes("Force push");
  const last = screen.getByRole("alertdialog");
  expect(last.textContent).toContain("Replace origin/main for good?");
  fireEvent.click(within(last).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  expect(within(rejection()).getByRole("button", { name: "Force push…" })).toBeTruthy();
  expect(said(MOVED)).toBe(false);
});

test("a yes to both questions sends the forced push once, leased on the commit shown", async () => {
  render(<Repo />);
  await settle();
  await rejectShown();
  commands.pushBranch.mockResolvedValueOnce(null);
  await yes("Force push");
  await yes("Yes, force push");
  expect(commands.pushBranch).toHaveBeenCalledTimes(2);
  expect(commands.pushBranch.mock.calls[1][3]).toEqual({ lease: TRACKING, remote: "origin", branch: "main", source: "main", source_oid: LOCAL });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.queryByRole("button", { name: "Force push…" })).toBeNull();
});

test("the last question is withdrawn when the remote branch moves, and the person is told", async () => {
  render(<Repo />);
  await settle();
  commands.refsList.mockResolvedValue(REFS);
  await rejectShown();
  await yes("Force push");
  expect(screen.getByRole("alertdialog").textContent).toContain("Replace origin/main for good?");
  await refsChange({ ...REFS, remotes: [{ name: "origin/main", oid: "c".repeat(40) }] });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(said(MOVED)).toBe(true);
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  expect(commands.pushBranch.mock.calls.every((c) => c[3] === null)).toBe(true);
});

test("a refused push's watch reads the references no more once its card is dismissed (B256)", async () => {
  render(<Repo />);
  await settle();
  commands.refsList.mockResolvedValue(REFS);
  const notice = await rejectPush();
  // While the card shows: one references read per references change.
  commands.refsList.mockClear();
  await refsChange(REFS);
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  // The card dismissed (the notice stays in the inbox): no read at the next changes.
  fireEvent.click(within(notice).getByRole("button", { name: "Dismiss" }));
  await settle();
  commands.refsList.mockClear();
  await refsChange(REFS);
  await refsChange(upstreamOn("fork", "main"));
  expect(commands.refsList).not.toHaveBeenCalled();
});

test("toolbar buttons are disabled while an operation runs on that repository", async () => {
  render(<Repo />);
  await settle();
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Fetch"));
  await settle();
  for (const name of ["Fetch", "Pull", "Push", "Branch", "Stash"]) expect(button(name).disabled).toBe(true);
  expect(button("Pull").title).toBe("Wait for “Fetching app” to finish");
  // Cancel is not a write: it stays available.
  expect(within(indicator()!).getByRole("button", { name: "Cancel Fetching app" })).toHaveProperty("disabled", false);
  await act(async () => run.resolve(null));
  await settle();
  for (const name of ["Fetch", "Pull", "Push", "Stash"]) expect(button(name).disabled).toBe(false);
  expect(commands.fetchAll).toHaveBeenCalledTimes(1);
});

test("a pull that returns Conflicts shows the conflict banner", async () => {
  render(<Repo />);
  await settle();
  expect(screen.queryByRole("region", { name: "Operation in progress" })).toBeNull();
  commands.pull.mockImplementationOnce(() => {
    commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt"] }));
    return Promise.resolve("Conflicts");
  });
  fireEvent.click(button("Pull"));
  await settle();
  const banner = screen.getByRole("region", { name: "Operation in progress" });
  expect(banner.textContent).toContain("The merge stopped.");
  expect(screen.queryByRole("alert")).toBeNull();
});

const tab = (id: number, name: string) => ({ id, name, path: `/src/${name}`, head: { Branch: "main" } });

test("CloneDialog takes a URL, picks a destination through pick_directory, and opens the result in a new tab", async () => {
  commands.appVersion.mockResolvedValue("GitPerseus 0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [tab(1, "alpha")], active: 0, recent: [], dropped: [] });
  render(<App />);
  await settle();

  fireEvent.click(button("Clone…"));
  const dialog = screen.getByRole("dialog", { name: "Clone a repository" });
  expect(button("Clone").disabled).toBe(true);
  fireEvent.change(within(dialog).getByRole("textbox"), { target: { value: "  https://git.example.com/team/app.git \n" } });
  commands.pickDirectory.mockResolvedValueOnce("/Users/me/src");
  fireEvent.click(button("Choose folder…"));
  await settle();
  expect(dialog.textContent).toContain("a new folder inside /Users/me/src, named after the repository");
  expect(within(dialog).getByText("/Users/me/src").classList).toContain("select-text");

  const run = deferred<unknown>();
  commands.clone.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Clone"));
  await settle();
  expect(commands.pickDirectory).toHaveBeenCalledTimes(1);
  const [url, dest, opId] = commands.clone.mock.calls[0];
  expect(url).toBe("https://git.example.com/team/app.git");
  expect(dest).toBe("/Users/me/src");
  expect(opId).toMatch(UUID);
  expect(screen.queryByRole("dialog")).toBeNull();
  // Its progress and Cancel have a home with no tab of their own.
  expect(indicator()!.textContent).toContain("Cloning into /Users/me/src");

  commands.sessionRestore.mockResolvedValue({ tabs: [tab(1, "alpha"), tab(2, "app")], active: 1, recent: [], dropped: [] });
  await act(async () => run.resolve(tab(2, "app")));
  await settle();
  expect(indicator()).toBeNull();
  expect(screen.getByRole("tab", { name: "app" }).getAttribute("aria-selected")).toBe("true");
});

test("a password pasted in a clone address is said not to be used, and a user name is hinted at without echoing it", async () => {
  commands.appVersion.mockResolvedValue("GitPerseus 0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  render(<App />);
  await settle();
  fireEvent.click(button("Clone…"));
  const dialog = screen.getByRole("dialog", { name: "Clone a repository" });
  const field = within(dialog).getByRole("textbox");
  fireEvent.change(field, { target: { value: "https://ghp_tok3n@git.example.com/team/app.git" } });
  expect(dialog.textContent).toContain("The user name in this address is kept in the new repository’s settings");
  expect(dialog.textContent).not.toContain("ghp_tok3n");
  fireEvent.change(field, { target: { value: "https://alice:s3cret@git.example.com/team/app.git" } });
  expect(dialog.textContent).toContain("This address holds a password. It will not be used or saved");
  fireEvent.change(field, { target: { value: "git@git.example.com:team/app.git" } });
  expect(dialog.textContent).not.toContain("user name in this address");

  fireEvent.change(field, { target: { value: "https://alice:s3cret@git.example.com/team/app.git" } });
  commands.pickDirectory.mockResolvedValueOnce("/Users/me/src");
  fireEvent.click(button("Choose folder…"));
  await settle();
  const run = deferred<unknown>();
  commands.clone.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Clone"));
  await settle();
  const opId = commands.clone.mock.calls[0][2];
  await emit("passwordIgnored", { op_id: "11111111-2222-4333-8444-555555555555" });
  expect(document.body.textContent).not.toContain("not used");
  // Said once, as information, through the notices (the card showed it before).
  await emit("passwordIgnored", { op_id: opId });
  expect(PASSWORD_IGNORED).toBe("The address held a password. It was not used and is not saved: Git asks for it instead.");
  expect(screen.getAllByRole("status").filter((r) => r.textContent?.includes(PASSWORD_IGNORED))).toHaveLength(1);
  expect(document.body.textContent).not.toContain("s3cret");

  // The clone's prompt says which clone asks.
  await emit("promptRequested", prompt({
    text: "Password for 'https://alice@git.example.com': ",
    context: { op_id: opId, operation: "Clone", asker: { kind: "Clone", folder: "app", address: "https://git.example.com/team/app.git" } },
  }));
  expect(screen.getByRole("dialog").textContent).toContain("Clone of https://git.example.com/team/app.git into a new folder “app” asks for a secret");

  // Failing, it is shown as the core says; nothing is opened.
  await act(async () => run.reject({ kind: "GitFailed", message: "Authentication failed", detail: null }));
  await settle();
  expect(screen.getByRole("alert").textContent).toContain("Authentication failed");
  expect(indicator()).toBeNull();
  expect(screen.queryByRole("tab")).toBeNull();
});

test("the indicator's spoken progress changes at most once a second; the visible text follows every report", async () => {
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  render(<Repo />);
  await act(async () => {});
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Fetch"));
  await act(async () => {});
  const opId = commands.fetchAll.mock.calls[0][1];
  const spoken = () => spokenRegion().textContent;
  const first = spoken();
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 10 });
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 20 });
  expect(indicator()!.textContent).toContain("Receiving objects 20%");
  expect(spoken()).toBe(first);
  await act(async () => vi.advanceTimersByTime(1000));
  expect(spoken()).toContain("Receiving objects 20%");
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 30 });
  expect(spoken()).toContain("Receiving objects 20%");
  await act(async () => vi.advanceTimersByTime(1000));
  expect(spoken()).toContain("Receiving objects 30%");
  await act(async () => run.resolve(null));
});

test("a clone the core refuses can be tried again from its notice, with the address and folder kept", async () => {
  commands.appVersion.mockResolvedValue("GitPerseus 0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  render(<App />);
  await settle();
  fireEvent.click(button("Clone…"));
  fireEvent.change(within(screen.getByRole("dialog")).getByRole("textbox"), { target: { value: "ext::sh -c touch% /tmp/x" } });
  commands.pickDirectory.mockResolvedValueOnce("/Users/me/src");
  fireEvent.click(button("Choose folder…"));
  await settle();
  commands.clone.mockRejectedValueOnce({ kind: "Internal", message: "This address cannot be cloned safely.", detail: null });
  fireEvent.click(button("Clone"));
  await settle();
  const notice = screen.getByRole("alert");
  expect(notice.textContent).toContain("This address cannot be cloned safely.");
  expect(screen.queryByRole("dialog", { name: "Clone a repository" })).toBeNull();
  fireEvent.click(within(notice).getByRole("button", { name: "Edit and try again…" }));
  const dialog = screen.getByRole("dialog", { name: "Clone a repository" });
  expect((within(dialog).getByRole("textbox") as HTMLInputElement).value).toBe("ext::sh -c touch% /tmp/x");
  expect(dialog.textContent).toContain("/Users/me/src");
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a run that ends cancelled while its spoken text waits leaves no timer behind once its line has gone", async () => {
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  render(<Repo />);
  await act(async () => {});
  const idle = vi.getTimerCount();
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Fetch"));
  await act(async () => {});
  const opId = commands.fetchAll.mock.calls[0][1];
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 10 });
  // The spoken text waits for its second: one timer.
  expect(vi.getTimerCount()).toBe(idle + 1);
  await act(async () => run.reject({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await act(async () => {});
  expect(indicator()!.textContent).toMatch(/cancelled\./);
  // The spoken text's wait and the removal of the cancelled line.
  expect(vi.getTimerCount()).toBe(idle + 2);
  await act(async () => vi.advanceTimersByTime(10_000));
  expect(indicator()).toBeNull();
  expect(vi.getTimerCount()).toBe(idle);
});

test("a clone retried from its notice never shows or keeps a password typed in the address", async () => {
  commands.appVersion.mockResolvedValue("GitPerseus 0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
  render(<App />);
  await settle();
  fireEvent.click(button("Clone…"));
  fireEvent.change(within(screen.getByRole("dialog")).getByRole("textbox"), { target: { value: "https://alice:s3cret@git.example.com/team/app.git" } });
  commands.pickDirectory.mockResolvedValueOnce("/Users/me/src");
  fireEvent.click(button("Choose folder…"));
  await settle();
  commands.clone.mockRejectedValueOnce({ kind: "GitFailed", message: "Authentication failed", detail: null });
  fireEvent.click(button("Clone"));
  await settle();
  fireEvent.click(within(screen.getByRole("alert")).getByRole("button", { name: "Edit and try again…" }));
  const field = within(screen.getByRole("dialog", { name: "Clone a repository" })).getByRole("textbox") as HTMLInputElement;
  expect(field.value).toBe("https://git.example.com/team/app.git");
  expect(document.body.innerHTML).not.toContain("s3cret");
});

test("a fetch's operation id is the write's own, so Cancel in the running indicator stops the same run", async () => {
  render(<Repo />);
  await settle();
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  fireEvent.click(button("Fetch"));
  await settle();
  expect(runningWrite(1)?.opId).toBe(commands.fetchAll.mock.calls[0][1]);
  await act(async () => run.resolve(null));
  await settle();
  expect(runningWrite(1)).toBeNull();
});

describe("Fetch, Pull and Push with no remote", () => {
  const NO_REMOTE = "Add a remote first: the plus beside REMOTE";
  const bench: Workbench = { repoId: 1, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: () => {} };
  const bare: Refs_Serialize = { ...REFS, locals: [{ ...REFS.locals[0], upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, upstream_kind: null }], remotes: [], remote_names: [], active_remote: null };
  const three = () => ["Fetch", "Pull", "Push"].map(button);

  test("with the references read and no remote, they are disabled and say to add one", () => {
    render(<Toolbar bench={bench} refs={bare} name="app" head={bare.head} />);
    for (const b of three()) {
      expect(b.disabled).toBe(true);
      expect(b.title).toBe(NO_REMOTE);
    }
    fireEvent.click(button("Fetch"));
    expect(commands.fetchAll).not.toHaveBeenCalled();
  });

  test("with a remote, even one with no branches yet, Fetch and Push are enabled; Pull waits for an upstream", () => {
    render(<Toolbar bench={bench} refs={{ ...bare, remote_names: ["origin"], active_remote: "origin" }} name="app" head={bare.head} />);
    // Changed on purpose (remotes design): Fetch is every remote; Push asks where; Pull needs an upstream.
    expect(three().map((b) => [b.disabled, b.title])).toEqual([
      [false, "Fetch every remote and remove remote branches that are gone from it"],
      [true, "main has no upstream. Set one from its menu."],
      [false, "Push main… (choose where)"],
    ]);
  });

  test("before the first references read, they are as before", () => {
    render(<Toolbar bench={bench} refs={null} name="app" head={bare.head} />);
    expect(three().map((b) => b.disabled)).toEqual([false, false, false]);
  });

  test("a running write still wins", async () => {
    let finish = () => {};
    act(() => void runWrite(1, "Merging feat", () => new Promise<void>((r) => (finish = r))));
    render(<Toolbar bench={bench} refs={bare} name="app" head={bare.head} />);
    for (const b of three()) expect(b.title).toBe("Wait for “Merging feat” to finish");
    await act(async () => finish());
    for (const b of three()) expect(b.title).toBe(NO_REMOTE);
  });
});

describe("the active remote", () => {
  const bench: Workbench = { repoId: 1, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: () => {} };

  test("a branch tracking origin/main with fork active: the tips name origin/main, and Push runs the core's push to it", async () => {
    const refs: Refs_Serialize = { ...REFS, remote_names: ["fork", "origin"], active_remote: "fork" };
    commands.pushBranch.mockResolvedValue(null);
    render(<Toolbar bench={{ ...bench, refs: () => refs }} refs={refs} name="app" head={refs.head} />);
    // Changed on purpose (remotes design): the upstream decides, not the active remote.
    expect(["Fetch", "Pull", "Push"].map((n) => button(n).title)).toEqual([
      "Fetch every remote and remove remote branches that are gone from it",
      "Pull origin/main into main (fast-forward if possible)",
      "Push main to origin/main",
    ]);
    fireEvent.click(button("Push"));
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, null, null, null, expect.stringMatching(UUID));
  });

  test("a label with a direction override is shown, titled and named on one line, with its code point", async () => {
    render(<RunningIndicator repoId={1} />);
    const run = deferred<null>();
    commands.pushBranch.mockReturnValueOnce(run.promise);
    let done!: Promise<unknown>;
    act(() => void (done = pushRepo(1, "feat\u202Eevil", "feat\u202Eevil", null, null)));
    await settle();
    const shown = "Pushing feat[U+202E]evil";
    const box = indicator()!;
    expect(box.textContent).toContain(shown);
    expect(box.innerHTML).not.toContain("\u202E");
    expect(within(box).getByTitle(`${shown} · Starting…`)).toBeTruthy();
    expect(within(box).getByRole("button", { name: `Cancel ${shown}` })).toBeTruthy();
    await act(async () => run.resolve(null));
    await settle();
    await done;
  });

  test("Fetch runs fetch_all as the repository's write, with its progress shown", async () => {
    render(<RunningIndicator repoId={1} />);
    const run = deferred<null>();
    commands.fetchAll.mockReturnValueOnce(run.promise);
    let done!: Promise<unknown>;
    act(() => void (done = fetchRepo(1, "app")));
    await settle();
    expect(commands.fetchAll).toHaveBeenCalledExactlyOnceWith(1, expect.stringMatching(UUID));
    expect(runningWrite(1)?.label).toBe("Fetching app");
    expect(runningWrite(1)?.opId).toBe(commands.fetchAll.mock.calls[0][1]);
    expect(indicator()).toBeTruthy();
    await act(async () => run.resolve(null));
    await settle();
    await done;
    expect(runningWrite(1)).toBeNull();
  });
});
