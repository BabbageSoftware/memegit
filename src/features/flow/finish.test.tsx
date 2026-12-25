/**
 * Finishing a feature, release or hotfix: the finish dialog, the chain that runs its steps
 * under one hold of the write gate, where Finish is, and Push tag.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { FinishPlan_Serialize, Flow, Refs_Serialize, RepoId, Status } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, emit, resetBindings } from "../../test/bindings";
import { useProvideApp, useProvideWorkspace, type AppContext, type WorkspaceContext } from "../actions/context";
import { subscribeStatus } from "../changes/statusStore";
import { gatedWrite } from "../layout/gatedWrite";
import { resetViews } from "../layout/viewState";
import { runWrite, writeInFlight } from "../layout/writeGate";
import { Workspace } from "../layout/Workspace";
import { clearNotices, Notices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import { Palette } from "../palette/Palette";
import { closePalette, openPalette } from "../palette/store";
import type { Workbench } from "../refs/actions";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { Toolbar } from "../remotes/Toolbar";
import { resetStepsForTests } from "../steps/store";
import { askFinish, finishBlocked, forgetFinish, runFinish, stepLabel } from "./finish";
import { FlowFinishDialog } from "./FlowFinishDialog";
import { loadDialogs } from "../layout/lazyDialog";

const oid = (c: string) => c.repeat(40);
const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

const local = (name: string, over: Partial<Refs_Serialize["locals"][number]> = {}) => ({
  name,
  oid: oid("a"),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: false,
  worktree: null,
  ...over,
});

const FLOW: Flow = {
  production: "main",
  development: "develop",
  feature: "feature/",
  release: "release/",
  hotfix: "hotfix/",
  version_tag: "",
  state: "Ready",
};

/** Set up, on release/1.4.0, with a feature and a plain branch beside it. */
const READY: Refs_Serialize = {
  head: { Branch: "release/1.4.0" },
  locals: [
    local("develop", { oid: oid("b") }),
    local("feature/login", { oid: oid("d") }),
    local("main"),
    local("release/1.4.0", { oid: oid("e"), is_head: true }),
    local("topic", { oid: oid("9") }),
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [{ name: "v1", oid: oid("f") }],
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
  flow: FLOW,
};

const CLEAN: Status = { staged: [], unstaged: [], conflicted: [], in_progress: null };

const RELEASE: FinishPlan_Serialize = {
  kind: "Release",
  name: "1.4.0",
  branch: "release/1.4.0",
  production: "main",
  development: "develop",
  tag: "1.4.0",
  steps: [
    { Switch: { branch: "main" } },
    { Merge: { rev: "refs/heads/release/1.4.0", into: "main" } },
    { Tag: { name: "1.4.0", branch: "main", target: "refs/heads/main" } },
    { Switch: { branch: "develop" } },
    { Merge: { rev: "refs/heads/release/1.4.0", into: "develop" } },
    { Delete: { branch: "release/1.4.0" } },
  ],
  done: [],
  refusal: null,
  notes: [],
};

const FEATURE: FinishPlan_Serialize = {
  kind: "Feature",
  name: "login",
  branch: "feature/login",
  production: "main",
  development: "develop",
  tag: null,
  steps: [{ Switch: { branch: "develop" } }, { Merge: { rev: "refs/heads/feature/login", into: "develop" } }, { Delete: { branch: "feature/login" } }],
  done: [],
  refusal: null,
  notes: [],
};

let refsNow: Refs_Serialize = READY;
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

let release = () => {};
async function hold(label = "Pushing memegit") {
  const held = new Promise<void>((r) => (release = r));
  runWrite(1, label, () => held);
  await settle();
}

/** The messages of the notices raised, oldest first. */
const said = () => [...notifications()].reverse().map((n) => n.message);
const notice = (message: string) => notifications().find((n) => n.message === message);

/** Every command a finish step sends, in the order sent. */
function calls(): unknown[][] {
  const named = ["branchSwitch", "flowMerge", "tagCreate", "flowBranchDelete"] as const;
  return named
    .flatMap((n) => commands[n].mock.calls.map((args, i) => ({ n, args, order: commands[n].mock.invocationCallOrder[i] })))
    .sort((a, b) => a.order - b.order)
    .map(({ n, args }) => [n, ...args.slice(0, -1)]);
}

let stopStatus = () => {};

// The palette and the conflict editor are each their own chunk (`lazyDialog`), loaded in the
// app after the first frame: in before any test, so a first open shows them at once.
beforeAll(() => loadDialogs());

beforeEach(() => {
  resetBindings();
  vi.clearAllMocks();
  clearNotices();
  commands.fetchStatus.mockResolvedValue({ failing: false, last_fetched_ms: null });
  commands.status.mockResolvedValue(CLEAN);
  commands.flowMerge.mockResolvedValue("Done");
  commands.flowFinishPlan.mockResolvedValue(RELEASE);
  refsNow = READY;
});
afterEach(async () => {
  stopStatus();
  stopStatus = () => {};
  closePalette();
  cleanup();
  release();
  await settle();
  resetStepsForTests();
  resetViews();
  vi.restoreAllMocks();
});

const onClose = vi.fn();
/** The dialog as the workspace hosts it: gone once closed. */
function Host({ branch, refs }: { branch: string; refs: Refs_Serialize }) {
  const [open, setOpen] = useState(true);
  const close = () => {
    onClose();
    setOpen(false);
  };
  return open ? <FlowFinishDialog bench={bench} branch={branch} refs={refs} onClose={close} /> : null;
}
async function openDialog(plan: FinishPlan_Serialize | null = RELEASE, branch = plan?.branch ?? "release/1.4.0") {
  if (plan) commands.flowFinishPlan.mockResolvedValue(plan);
  const view = render(<Host branch={branch} refs={refsNow} />);
  await settle();
  return { dialog: screen.getByRole("dialog"), view };
}
const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
const messageField = (tag = "1.4.0") => screen.getByRole("textbox", { name: `Message for tag ${tag}` }) as HTMLInputElement;

describe("the finish dialog", () => {
  it("lists the steps left, numbered, with the tag's message field", async () => {
    const { dialog } = await openDialog();
    expect(commands.flowFinishPlan).toHaveBeenCalledWith(1, "release/1.4.0");
    expect(within(dialog).getByRole("heading").textContent).toBe("Finish release 1.4.0");
    const list = within(dialog).getByRole("list");
    expect(list.tagName).toBe("OL");
    const items = within(list).getAllByRole("listitem");
    expect(items.map((li) => li.querySelector("[data-step]")!.textContent)).toEqual([
      "Switch to main",
      "Merge release/1.4.0 into main",
      "Tag main as 1.4.0",
      "Switch to develop",
      "Merge release/1.4.0 into develop",
      "Delete release/1.4.0",
    ]);
    // The message belongs to the tag's row, and starts from the release's name.
    expect(within(items[2]).getByRole("textbox", { name: "Message for tag 1.4.0" })).toBe(messageField());
    expect(messageField().value).toBe("Release 1.4.0");
    expect(document.activeElement).toBe(messageField());
    expect(screen.getByText("Each is a step of its own and can be undone on its own. Every merge here makes a merge commit. Nothing is pushed.")).toBeTruthy();
    expect(screen.queryByText(/Already done/)).toBeNull();
    expect(button("Cancel")).toBeTruthy();
    expect(button("Finish release").disabled).toBe(false);
    cleanup();

    // A hotfix's message names the hotfix; a feature has no tag and no field.
    await openDialog({ ...RELEASE, kind: "Hotfix", name: "1.4.1", branch: "hotfix/1.4.1", tag: "v1.4.1", steps: [{ Tag: { name: "v1.4.1", branch: "main", target: "refs/heads/main" } }] });
    expect(screen.getByRole("heading").textContent).toBe("Finish hotfix 1.4.1");
    expect(messageField("v1.4.1").value).toBe("Hotfix 1.4.1");
    expect(button("Finish hotfix")).toBeTruthy();
    cleanup();

    await openDialog(FEATURE);
    expect(screen.getByRole("heading").textContent).toBe("Finish feature login");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Switch to develop", "Merge feature/login into develop", "Delete feature/login"]);
    expect(document.activeElement).toBe(button("Finish feature"));
  });

  it("says what is already done in one line", async () => {
    await openDialog({ ...RELEASE, steps: RELEASE.steps.slice(3), done: ["merged into main", "tag 1.4.0 exists"] });
    expect(screen.getByText("Already done: merged into main; tag 1.4.0 exists.")).toBeTruthy();
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
  });

  it("shows the notes and still finishes", async () => {
    const notes = ["main is 2 commits behind origin/main. Pull it first, or the release is merged into an old main.", "develop is 1 commit behind origin/develop. Pull it first, or the release is merged into an old develop."];
    await openDialog({ ...RELEASE, notes });
    for (const n of notes) expect(screen.getByText(n)).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(button("Finish release"));
    expect(onClose).toHaveBeenCalledOnce();
    await settle();
    expect(commands.flowBranchDelete).toHaveBeenCalledOnce();
  });

  it("shows the refusal and disables the button", async () => {
    const refusal = "main is checked out in the worktree at /r/other.";
    await openDialog({ ...RELEASE, refusal });
    expect(screen.getByRole("alert").textContent).toBe(refusal);
    expect(button("Finish release").disabled).toBe(true);
    fireEvent.submit(screen.getByRole("dialog"));
    await settle();
    expect(calls()).toEqual([]);
    cleanup();

    // What the interface knows itself is said too when the plan says nothing.
    commands.status.mockResolvedValue({ ...CLEAN, unstaged: [{ path: "a.txt", old_path: null, kind: "Modified" }] });
    await openDialog();
    expect(screen.getByRole("alert").textContent).toBe("Commit or stash your changes first.");
    expect(button("Finish release").disabled).toBe(true);
  });

  it("needs a tag message", async () => {
    await openDialog();
    fireEvent.change(messageField(), { target: { value: "  \n " } });
    expect(button("Finish release").disabled).toBe(true);
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toBe("A tag needs a message.");
    expect(messageField().getAttribute("aria-describedby")).toBe(alert.id);
    fireEvent.submit(screen.getByRole("dialog"));
    await settle();
    expect(calls()).toEqual([]);
    // A message is kept as written, a first line beginning with # included.
    fireEvent.change(messageField(), { target: { value: "# 1.4.0\n\nThe spring release." } });
    expect(button("Finish release").disabled).toBe(false);
    fireEvent.click(button("Finish release"));
    await settle();
    expect(commands.tagCreate).toHaveBeenCalledWith(1, "1.4.0", "refs/heads/main", "# 1.4.0\n\nThe spring release.", expect.any(String));
  });

  it("has only Cancel when the plan cannot be read", async () => {
    commands.flowFinishPlan.mockReturnValue(new Promise(() => {}));
    render(<FlowFinishDialog bench={bench} branch="release/1.4.0" refs={refsNow} onClose={onClose} />);
    expect(screen.getByRole("status").textContent).toBe("Working out what is left…");
    expect(screen.queryByRole("button", { name: "Finish release" })).toBeNull();
    cleanup();

    commands.flowFinishPlan.mockRejectedValue({ kind: "GitFailed", message: "There is no branch named “release/1.4.0”.", detail: null });
    await openDialog(null);
    expect(screen.getByRole("alert").textContent).toBe("There is no branch named “release/1.4.0”.");
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual(["Cancel"]);
    expect(screen.queryByRole("list")).toBeNull();
    fireEvent.click(button("Cancel"));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("asks for the plan again when the status changes, keeping the message", async () => {
    const dirty = { ...CLEAN, unstaged: [{ path: "a.txt", old_path: null, kind: "Modified" as const }] };
    commands.status.mockResolvedValue(dirty);
    await openDialog({ ...RELEASE, refusal: "Commit or stash your changes first." });
    expect(commands.flowFinishPlan).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("alert").textContent).toBe("Commit or stash your changes first.");
    fireEvent.change(messageField(), { target: { value: "Spring" } });
    // The change is discarded: the status reads clean, the references do not change.
    commands.status.mockResolvedValue({ ...CLEAN });
    commands.flowFinishPlan.mockResolvedValue(RELEASE);
    await emit("repoChanged", { id: 1, scopes: ["Worktree"] });
    await settle();
    expect(commands.flowFinishPlan).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(button("Finish release").disabled).toBe(false);
    expect(messageField().value).toBe("Spring");
  });

  it("asks for the plan again when the references change, keeping the message", async () => {
    const { view } = await openDialog();
    fireEvent.change(messageField(), { target: { value: "Spring" } });
    commands.flowFinishPlan.mockResolvedValue({ ...RELEASE, steps: RELEASE.steps.slice(3), done: ["merged into main", "tag 1.4.0 exists"] });
    refsNow = { ...READY, tags: [...READY.tags, { name: "1.4.0", oid: oid("a") }] };
    view.rerender(<Host branch="release/1.4.0" refs={refsNow} />);
    await settle();
    expect(commands.flowFinishPlan).toHaveBeenCalledTimes(2);
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    expect(screen.getByText("Already done: merged into main; tag 1.4.0 exists.")).toBeTruthy();
    // The tag step is back: what was typed is still there.
    commands.flowFinishPlan.mockResolvedValue(RELEASE);
    refsNow = { ...READY };
    view.rerender(<Host branch="release/1.4.0" refs={refsNow} />);
    await settle();
    expect(messageField().value).toBe("Spring");
  });
});

/** Two tabs as the app shows them: only the shown tab's workspace is mounted. */
const TABS = [
  { id: 1, name: "alpha", path: "/r/alpha", head: { Branch: "release/1.4.0" } },
  { id: 2, name: "beta", path: "/r/beta", head: { Branch: "main" } },
];
/** Shows another tab, as the tab bar does. */
let activate: (id: RepoId) => void = () => {};
function Tabs({ first, onActivate }: { first: RepoId; onActivate?: (id: RepoId) => void }) {
  const [active, setActive] = useState<RepoId>(first);
  activate = setActive;
  const app: AppContext = {
    tabs: TABS,
    activeId: active,
    recent: [],
    openRepo: vi.fn(),
    initRepo: vi.fn(),
    cloneRepo: vi.fn(),
    openSettings: vi.fn(),
    // With `onActivate`, showing a tab is only asked for: it has not happened yet.
    activateTab: onActivate ?? setActive,
    closeTab: vi.fn(),
    openRecent: vi.fn(),
  };
  useProvideApp(app);
  return (
    <>
      <Workspace key={active} repoId={active} name={TABS.find((t) => t.id === active)!.name} onError={vi.fn()} />
      <Notices />
    </>
  );
}

describe("running a finish", () => {
  async function finish(plan: FinishPlan_Serialize = RELEASE) {
    await openDialog(plan);
    fireEvent.click(button(`Finish ${plan.kind.toLowerCase()}`));
    await settle();
  }
  const STOP = "Finishing release 1.4.0 stopped at step 2 of 6: Merge release/1.4.0 into main. When that is sorted out, finish it again: it carries on from there.";

  it("runs the six steps in order with the plan's full reference names", async () => {
    await finish();
    expect(onClose).toHaveBeenCalledOnce();
    expect(calls()).toEqual([
      ["branchSwitch", 1, "main"],
      ["flowMerge", 1, "refs/heads/release/1.4.0", "main"],
      ["tagCreate", 1, "1.4.0", "refs/heads/main", "Release 1.4.0"],
      ["branchSwitch", 1, "develop"],
      ["flowMerge", 1, "refs/heads/release/1.4.0", "develop"],
      ["flowBranchDelete", 1, "release/1.4.0"],
    ]);
    // Each step its own write, with its own operation id; the gate is free at the end.
    const ids = [...commands.branchSwitch.mock.calls, ...commands.flowMerge.mock.calls].map((c) => c[c.length - 1]);
    expect(new Set(ids).size).toBe(4);
    expect(writeInFlight(1)).toBeNull();
  });

  it("says it finished and what is not pushed", async () => {
    await finish();
    const end = notice("Finished release 1.4.0. Not pushed: main, develop, tag 1.4.0.")!;
    expect([end.kind, end.action]).toEqual(["info", null]);
    clearNotices();

    await finish({ ...RELEASE, tag: "v1.4.0", steps: [{ Delete: { branch: "release/1.4.0" } }] });
    expect(said()).toContain("Finished release 1.4.0. Not pushed: main, develop, tag v1.4.0.");
    clearNotices();

    await finish(FEATURE);
    expect(said()).toEqual(["Finished feature login. Not pushed: develop."]);
  });

  it("stops at a merge that ends in conflicts and says where", async () => {
    commands.flowMerge.mockResolvedValue("Conflicts");
    render(<Notices />);
    await finish();
    expect(calls()).toEqual([
      ["branchSwitch", 1, "main"],
      ["flowMerge", 1, "refs/heads/release/1.4.0", "main"],
    ]);
    expect(said()).toEqual([STOP]);
    const stop = notice(STOP)!;
    expect(stop.leaves).toBe(false);
    expect(stop.action?.label).toBe("Finish release 1.4.0…");
    expect(screen.getByRole("button", { name: "Finish release 1.4.0…" })).toBeTruthy();
    expect(writeInFlight(1)).toBeNull();
  });

  it("stops at a step that fails", async () => {
    commands.tagCreate.mockRejectedValue({ kind: "GitFailed", message: "Git could not make tag 1.4.0.", detail: "fatal: bad", log_entry: 7 });
    await finish();
    expect(calls().map((c) => c[0])).toEqual(["branchSwitch", "flowMerge", "tagCreate"]);
    // Its own notice, then where the finish stopped.
    expect(said()).toEqual([
      "Git could not make tag 1.4.0.",
      "Finishing release 1.4.0 stopped at step 3 of 6: Tag main as 1.4.0. When that is sorted out, finish it again: it carries on from there.",
    ]);
    expect(writeInFlight(1)).toBeNull();
    clearNotices();

    // The delete refused by the core is a failed step like any other.
    commands.tagCreate.mockResolvedValue(null);
    commands.flowBranchDelete.mockRejectedValue({ kind: "GitFailed", message: "release/1.4.0 is not merged into develop yet.", detail: null });
    await finish({ ...RELEASE, steps: RELEASE.steps.slice(3) });
    expect(said()).toEqual([
      "release/1.4.0 is not merged into develop yet.",
      "Finishing release 1.4.0 stopped at step 3 of 3: Delete release/1.4.0. When that is sorted out, finish it again: it carries on from there.",
    ]);
  });

  it("stops when cancelled", async () => {
    commands.flowMerge.mockRejectedValue({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null });
    await finish();
    expect(calls().map((c) => c[0])).toEqual(["branchSwitch", "flowMerge"]);
    // A cancellation is not a failure: only where the finish stopped is said.
    expect(said()).toEqual([STOP]);
    expect(writeInFlight(1)).toBeNull();
  });

  it("a throw while a step is reported stops the chain at that step and names it", async () => {
    // The status read asked after the third step throws: not a step's failure, a throw.
    stopStatus = subscribeStatus(1, { status: () => {} });
    await settle();
    commands.status.mockImplementation(() => {
      if (commands.tagCreate.mock.calls.length === 1) throw new Error("status read went wrong");
      return Promise.resolve(CLEAN);
    });
    await finish();
    expect(calls().map((c) => c[0])).toEqual(["branchSwitch", "flowMerge", "tagCreate"]);
    expect(said()).toEqual([
      "status read went wrong",
      "Finishing release 1.4.0 stopped at step 3 of 6: Tag main as 1.4.0. When that is sorted out, finish it again: it carries on from there.",
    ]);
    expect(writeInFlight(1)).toBeNull();
  });

  it("no other write starts between two steps of a finish", async () => {
    const first = deferred<null>();
    const merge = deferred<"Done">();
    commands.branchSwitch.mockReturnValueOnce(first.promise);
    commands.flowMerge.mockReturnValueOnce(merge.promise);
    await finish();
    expect(writeInFlight(1)).toBe("Switching to main");
    const other = vi.fn(() => Promise.resolve(null));
    let refused: unknown;
    await act(async () => {
      refused = await gatedWrite(1, "Staging a.txt", other);
    });
    expect(refused).toBeNull();
    expect(other).not.toHaveBeenCalled();
    expect(said()).toEqual(["Switching to main is still running. Try again when it has finished."]);

    // The first step ends. Its status read, asked between the two steps, is where another
    // write would slip in if the gate were free there: it is refused too.
    stopStatus = subscribeStatus(1, { status: () => {} });
    await settle();
    let between: Promise<unknown> | null = null;
    commands.status.mockImplementation(() => {
      if (between === null && commands.flowMerge.mock.calls.length === 0) between = gatedWrite(1, "Staging a.txt", other);
      return Promise.resolve(CLEAN);
    });
    first.resolve(null);
    await settle();
    expect(between).not.toBeNull();
    expect(await between).toBeNull();
    expect(other).not.toHaveBeenCalled();
    // The next step holds on, under its own label.
    expect(writeInFlight(1)).toBe("Merging release/1.4.0");
    expect(await gatedWrite(1, "Staging a.txt", other)).toBeNull();
    expect(other).not.toHaveBeenCalled();

    merge.resolve("Done");
    await settle();
    expect(calls().map((c) => c[0])).toEqual(["branchSwitch", "flowMerge", "tagCreate", "branchSwitch", "flowMerge", "flowBranchDelete"]);
    expect(commands.tagCreate.mock.calls.length).toBe(1);
    // Released at the end: another write runs.
    expect(writeInFlight(1)).toBeNull();
    expect(await gatedWrite(1, "Staging a.txt", other)).toEqual({ ok: true, value: null });
  });

  it("does not start while another write runs", async () => {
    await hold("Pushing memegit");
    await act(() => runFinish(bench, RELEASE, "Release 1.4.0"));
    expect(calls()).toEqual([]);
    expect(said()).toEqual(["Pushing memegit is still running. Try again when it has finished."]);
    expect(writeInFlight(1)).toBe("Pushing memegit");
  });

  it("the stop notice's button opens the finish dialog again, also from another tab", async () => {
    commands.flowMerge.mockResolvedValue("Conflicts");
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    commands.refsList.mockImplementation(async (id: RepoId) => (id === 1 ? READY : { ...READY, flow: undefined, head: { Branch: "main" } }));

    // In the tab of the repository: the button opens the dialog there.
    render(<Tabs first={1} />);
    await settle();
    await act(() => runFinish(bench, RELEASE, "Release 1.4.0"));
    commands.flowFinishPlan.mockClear();
    commands.flowFinishPlan.mockResolvedValue({ ...RELEASE, steps: RELEASE.steps.slice(1) });
    fireEvent.click(screen.getByRole("button", { name: "Finish release 1.4.0…" }));
    await settle();
    expect(commands.flowFinishPlan).toHaveBeenCalledWith(1, "release/1.4.0");
    expect(screen.getByRole("dialog", { name: "Finish release 1.4.0" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Finish release 1.4.0…" })).toBeNull();
    cleanup();
    clearNotices();

    // From another tab: that repository's tab is shown and the dialog opens when it mounts.
    render(<Tabs first={2} />);
    await settle();
    commands.flowFinishPlan.mockClear();
    await act(() => runFinish(bench, RELEASE, "Release 1.4.0"));
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Finish release 1.4.0…" }));
    await settle();
    expect(commands.flowFinishPlan).toHaveBeenCalledWith(1, "release/1.4.0");
    expect(screen.getByRole("dialog", { name: "Finish release 1.4.0" })).toBeTruthy();
  });

  it("a request kept for a tab that closes before it is shown is dropped with it", async () => {
    commands.flowMerge.mockResolvedValue("Conflicts");
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    commands.refsList.mockImplementation(async (id: RepoId) => (id === 1 ? READY : { ...READY, flow: undefined, head: { Branch: "main" } }));
    const asked = vi.fn();
    /** Tab 2 shown; showing tab 1 is asked for and has not happened yet. */
    async function pressStopButton() {
      render(<Tabs first={2} onActivate={asked} />);
      await settle();
      await act(() => runFinish(bench, RELEASE, "Release 1.4.0"));
      fireEvent.click(screen.getByRole("button", { name: "Finish release 1.4.0…" }));
      await settle();
      expect(asked).toHaveBeenLastCalledWith(1);
      // Repository 1 has no workspace mounted: the request is kept, nothing opened.
      expect(screen.queryByRole("dialog")).toBeNull();
      commands.flowFinishPlan.mockClear();
      commands.refsList.mockClear();
    }

    // Kept: the workspace of repository 1, mounted later, opens it.
    await pressStopButton();
    act(() => activate(1));
    await settle();
    expect(commands.flowFinishPlan).toHaveBeenCalledWith(1, "release/1.4.0");
    expect(screen.getByRole("dialog", { name: "Finish release 1.4.0" })).toBeTruthy();
    cleanup();
    clearNotices();

    // The tab closes first (the app forgets it): a workspace of repository 1 mounted later opens nothing.
    await pressStopButton();
    forgetFinish(1);
    act(() => activate(1));
    await settle();
    // Its workspace is up and reading (so it would take a kept request).
    expect(commands.refsList).toHaveBeenCalledWith(1);
    expect(commands.flowFinishPlan).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("the dialog asks again on every references read, and is withdrawn when the branch is gone", async () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    // Every read is a new object, as the core's are.
    commands.refsList.mockImplementation(async () => ({ ...READY }));
    render(<Tabs first={1} />);
    await settle();
    act(() => askFinish(1, "release/1.4.0"));
    await settle();
    expect(screen.getByRole("dialog", { name: "Finish release 1.4.0" })).toBeTruthy();
    expect(commands.flowFinishPlan).toHaveBeenCalledTimes(1);
    // A read that still has the branch: the plan is asked for again.
    await emit("repoChanged", { id: 1, scopes: ["Refs"] });
    await settle();
    expect(commands.flowFinishPlan).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("dialog", { name: "Finish release 1.4.0" })).toBeTruthy();
    // Gone (finished or renamed elsewhere): the dialog goes.
    commands.refsList.mockResolvedValue({ ...READY, locals: READY.locals.filter((b) => b.name !== "release/1.4.0"), head: { Branch: "develop" } });
    await emit("repoChanged", { id: 1, scopes: ["Refs"] });
    await settle();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("runs only the steps the plan lists", async () => {
    await finish({ ...FEATURE, steps: [{ Switch: { branch: "develop" } }, { Delete: { branch: "feature/login" } }], done: ["merged into develop"] });
    expect(calls()).toEqual([
      ["branchSwitch", 1, "develop"],
      ["flowBranchDelete", 1, "feature/login"],
    ]);
  });
});

describe("stepLabel and finishBlocked", () => {
  it("names each step and each reason", () => {
    expect(RELEASE.steps.map(stepLabel)).toEqual([
      "Switch to main",
      "Merge release/1.4.0 into main",
      "Tag main as 1.4.0",
      "Switch to develop",
      "Merge release/1.4.0 into develop",
      "Delete release/1.4.0",
    ]);
    expect(finishBlocked(READY, CLEAN)).toBeNull();
    expect(finishBlocked(READY, null)).toBeNull();
    expect(finishBlocked({ ...READY, flow: { ...FLOW, state: { MissingBranch: "develop" } } }, CLEAN)).toBe("Git flow names a branch that does not exist: develop");
    expect(finishBlocked(READY, { ...CLEAN, in_progress: "Merge" })).toBe("A merge is in progress. Continue or abort it first.");
    expect(finishBlocked(READY, { ...CLEAN, in_progress: "CherryPick" })).toBe("A cherry-pick is in progress. Continue or abort it first.");
    expect(finishBlocked(READY, { ...CLEAN, staged: [{ path: "a", old_path: null, kind: "Added" }] })).toBe("Commit or stash your changes first.");
    // Untracked files go along: they are not a reason.
    expect(finishBlocked(READY, { ...CLEAN, unstaged: [{ path: "n", old_path: null, kind: "Untracked" }] })).toBeNull();
    // Conflicted files with no operation, as after a stash pop: the core's words.
    expect(finishBlocked(READY, { ...CLEAN, conflicted: ["a.txt"] })).toBe("Some files have unresolved conflicts. Resolve them first.");
    // An operation in progress is said first, as the core says it.
    expect(finishBlocked(READY, { ...CLEAN, conflicted: ["a.txt"], in_progress: "Merge" })).toBe("A merge is in progress. Continue or abort it first.");
  });
});

describe("where Finish is", () => {
  const items = () => screen.getAllByRole("menuitem") as HTMLButtonElement[];
  function menu(target: RefTarget) {
    render(<RefMenu bench={bench} target={target} x={0} y={0} onClose={() => {}} />);
    return items();
  }
  /** The menu as drawn around `label`: behind its own separator, right before the priority entries. */
  function expectFinishPlace(label: string, branch: string) {
    const drawn = [...screen.getByRole("menu").querySelectorAll("[role=menuitem], [role=separator]")].map((el) =>
      el.getAttribute("role") === "separator" ? "—" : el.textContent,
    );
    const at = drawn.indexOf(label);
    expect(drawn.slice(at - 1, at + 3)).toEqual(["—", label, "—", `Make ${branch} a priority branch`]);
  }
  const localTarget = (name: string, isHead = false): RefTarget => ({ kind: "Local", name, oid: oid("e"), isHead });
  async function followStatus(status: Status) {
    commands.status.mockResolvedValue(status);
    stopStatus();
    stopStatus = subscribeStatus(1, { status: () => {} });
    await settle();
  }

  it("is in a flow branch's menu in all three shapes, and in no other branch's", async () => {
    await followStatus(CLEAN);
    // The current branch's.
    let shown = menu(localTarget("release/1.4.0", true));
    const at = shown.findIndex((b) => b.textContent === "Finish release 1.4.0…");
    expect(at).toBeGreaterThan(0);
    expectFinishPlace("Finish release 1.4.0…", "release/1.4.0");
    expect(shown[at].disabled).toBe(false);
    fireEvent.click(shown[at]);
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "FlowFinish", branch: "release/1.4.0" });
    cleanup();

    // A plain one.
    shown = menu(localTarget("feature/login"));
    expect(shown.map((b) => b.textContent)).toContain("Finish feature login…");
    expectFinishPlace("Finish feature login…", "feature/login");
    cleanup();

    // One checked out in another worktree.
    refsNow = { ...READY, locals: READY.locals.map((b) => (b.name === "feature/login" ? { ...b, worktree: "/r/login" } : b)) };
    shown = menu(localTarget("feature/login"));
    expect(shown.map((b) => b.textContent)).toContain("Open its worktree");
    expectFinishPlace("Finish feature login…", "feature/login");
    cleanup();

    // Not a flow branch, or git flow not set up.
    refsNow = READY;
    for (const name of ["topic", "develop", "main"]) {
      expect(menu(localTarget(name)).some((b) => b.textContent!.startsWith("Finish"))).toBe(false);
      cleanup();
    }
    refsNow = { ...READY, flow: undefined };
    expect(menu(localTarget("feature/login")).some((b) => b.textContent!.startsWith("Finish"))).toBe(false);
  });

  it("is disabled with the reason while a merge is in progress, with changes, or when checked out elsewhere", async () => {
    const finishOf = () => items().find((b) => b.textContent === "Finish feature login…")!;
    await followStatus({ ...CLEAN, in_progress: "Merge" });
    menu(localTarget("feature/login"));
    expect([finishOf().disabled, finishOf().title]).toEqual([true, "A merge is in progress. Continue or abort it first."]);
    cleanup();

    await followStatus({ ...CLEAN, unstaged: [{ path: "a.txt", old_path: null, kind: "Modified" }] });
    menu(localTarget("feature/login"));
    expect([finishOf().disabled, finishOf().title]).toEqual([true, "Commit or stash your changes first."]);
    cleanup();

    refsNow = { ...READY, locals: READY.locals.map((b) => (b.name === "feature/login" ? { ...b, worktree: "/r/login" } : b)) };
    await followStatus(CLEAN);
    menu(localTarget("feature/login"));
    expect([finishOf().disabled, finishOf().title]).toEqual([true, "Checked out in the worktree at /r/login"]);
    cleanup();

    // A running write first.
    await hold();
    menu(localTarget("feature/login"));
    expect([finishOf().disabled, finishOf().title]).toEqual([true, "Wait for “Pushing memegit” to finish"]);
  });

  it("is in the toolbar menu when the current branch is a flow branch", async () => {
    await followStatus(CLEAN);
    render(<Toolbar bench={bench} refs={READY} name="memegit" head={READY.head} />);
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    const menuEl = screen.getByRole("menu", { name: "Git flow" });
    expect(within(menuEl).getAllByRole("menuitem").map((b) => b.textContent)).toEqual([
      "Start a feature…",
      "Start a release…",
      "Start a hotfix…",
      "Finish release 1.4.0…",
      "Git flow settings…",
    ]);
    fireEvent.click(within(menuEl).getByRole("menuitem", { name: "Finish release 1.4.0…" }));
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "FlowFinish", branch: "release/1.4.0" });
    cleanup();

    // On develop: no finish.
    refsNow = { ...READY, head: { Branch: "develop" } };
    render(<Toolbar bench={bench} refs={refsNow} name="memegit" head={refsNow.head} />);
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    expect(screen.getAllByRole("menuitem").some((b) => b.textContent!.startsWith("Finish"))).toBe(false);
  });

  function Harness({ ws }: { ws: WorkspaceContext }) {
    useProvideWorkspace(ws);
    return <Palette />;
  }
  const workspace = (): WorkspaceContext => ({
    bench,
    name: "memegit",
    status: () => CLEAN,
    selected: () => null,
    graph: () => null,
    showFileDiff: vi.fn(),
    focusCommitBox: vi.fn(),
    toggleAmend: vi.fn(),
    focusCommitSearch: vi.fn(),
    backToWorkingChanges: vi.fn(),
    cancelRunning: vi.fn(),
  });
  const combobox = () => screen.getByRole("combobox");
  const labelsShown = () => screen.queryAllByRole("option").map((o) => o.firstElementChild!.textContent);
  const live = () => document.querySelector("[aria-live=polite]")!.textContent;
  async function pick(query: string, label: string, stepTitle: string) {
    render(<Harness ws={workspace()} />);
    await settle();
    act(() => openPalette());
    fireEvent.change(combobox(), { target: { value: query } });
    expect(labelsShown()[0]).toBe(label);
    fireEvent.keyDown(combobox(), { key: "Enter" });
    expect(live()).toBe(stepTitle);
  }

  it("the palette's finish picker lists only flow branches", async () => {
    await followStatus(CLEAN);
    await pick("finish a branch", "Git flow: finish a branch…", "Finish: choose a branch");
    expect(labelsShown()).toEqual(["feature/login", "release/1.4.0"]);
    fireEvent.keyDown(combobox(), { key: "Enter" });
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "FlowFinish", branch: "feature/login" });
  });
});

describe("Push tag", () => {
  it("is in a tag's menu and pushes that tag", async () => {
    render(<RefMenu bench={bench} target={{ kind: "Tag", name: "v1", oid: oid("f") }} x={0} y={0} onClose={() => {}} />);
    const shown = screen.getAllByRole("menuitem").map((b) => b.textContent);
    expect(shown.slice(-2)).toEqual(["Check out v1", "Push tag v1"]);
    // Behind a separator of its own.
    const menuEl = screen.getByRole("menu");
    const children = [...menuEl.querySelectorAll("[role=menuitem], [role=separator]")];
    expect(children[children.length - 2].getAttribute("role")).toBe("separator");
    const push = deferred<null>();
    commands.pushTag.mockReturnValue(push.promise);
    fireEvent.click(screen.getByRole("menuitem", { name: "Push tag v1" }));
    await settle();
    expect(commands.pushTag).toHaveBeenCalledWith(1, "v1", expect.any(String));
    expect(writeInFlight(1)).toBe("Pushing tag v1");
    push.resolve(null);
    await settle();
    expect(writeInFlight(1)).toBeNull();
    cleanup();

    // A refused tag is said in Git's words, as any failed push.
    commands.pushTag.mockRejectedValue({ kind: "GitFailed", message: "The remote refused tag v1: already exists", detail: null, log_entry: 3 });
    render(<RefMenu bench={bench} target={{ kind: "Tag", name: "v1", oid: oid("f") }} x={0} y={0} onClose={() => {}} />);
    fireEvent.click(screen.getByRole("menuitem", { name: "Push tag v1" }));
    await settle();
    expect(said()).toEqual(["The remote refused tag v1: already exists"]);
  });

  it("has Push's reason when there is no remote", async () => {
    refsNow = { ...READY, remote_names: [], active_remote: null, remotes: [] };
    render(<RefMenu bench={bench} target={{ kind: "Tag", name: "v1", oid: oid("f") }} x={0} y={0} onClose={() => {}} />);
    const push = screen.getByRole("menuitem", { name: "Push tag v1" }) as HTMLButtonElement;
    expect([push.disabled, push.title]).toEqual([true, "Add a remote first: the plus beside REMOTE"]);
  });

  it("the palette's picker lists the tags", async () => {
    function Harness({ ws }: { ws: WorkspaceContext }) {
      useProvideWorkspace(ws);
      return <Palette />;
    }
    const ws: WorkspaceContext = {
      bench,
      name: "memegit",
      status: () => CLEAN,
      selected: () => null,
      graph: () => null,
      showFileDiff: vi.fn(),
      focusCommitBox: vi.fn(),
      toggleAmend: vi.fn(),
      focusCommitSearch: vi.fn(),
      backToWorkingChanges: vi.fn(),
      cancelRunning: vi.fn(),
    };
    refsNow = { ...READY, tags: [{ name: "v1", oid: oid("f") }, { name: "1.3.0", oid: oid("c") }] };
    render(<Harness ws={ws} />);
    await settle();
    act(() => openPalette());
    const combobox = screen.getByRole("combobox");
    fireEvent.change(combobox, { target: { value: "push a tag" } });
    const labels = () => screen.queryAllByRole("option").map((o) => o.firstElementChild!.textContent);
    expect(labels()[0]).toBe("Push a tag…");
    fireEvent.keyDown(combobox, { key: "Enter" });
    expect(document.querySelector("[aria-live=polite]")!.textContent).toBe("Push: choose a tag");
    expect(labels()).toEqual(["v1", "1.3.0"]);
    fireEvent.keyDown(combobox, { key: "Enter" });
    await settle();
    expect(commands.pushTag).toHaveBeenCalledWith(1, "v1", expect.any(String));
    cleanup();

    // No remote: disabled with Push's reason.
    refsNow = { ...READY, remote_names: [], active_remote: null, remotes: [] };
    render(<Harness ws={ws} />);
    await settle();
    act(() => openPalette());
    fireEvent.change(screen.getByRole("combobox"), { target: { value: "push a tag" } });
    const option = screen.queryAllByRole("option").find((o) => o.firstElementChild!.textContent === "Push a tag…")!;
    expect(option.getAttribute("aria-disabled")).toBe("true");
  });
});
