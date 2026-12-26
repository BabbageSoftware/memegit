/**
 * The Create pull request dialog, its three pickers, the entries that open it (the palette
 * and the reference menus), and what follows a create.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, onTestFinished, test, vi } from "vitest";
import type { Label_Serialize, PickList, PrEntry_Serialize, PrOutcome, PrPrepare_Serialize, Refs_Serialize } from "../../ipc/bindings";

type Pending<T> = { resolve: (v: T) => void; reject: (e: unknown) => void };
const pending = vi.hoisted(() => ({
  people: [] as Pending<PickList<string>>[],
  labels: [] as Pending<PickList<Label_Serialize>>[],
  creates: [] as Pending<PrOutcome>[],
}));
const commands = vi.hoisted(() => ({
  prEntry: vi.fn((_id: number): Promise<PrEntry_Serialize> => Promise.resolve("SignIn")),
  prPeople: vi.fn((_id: number) => new Promise<PickList<string>>((resolve, reject) => pending.people.push({ resolve, reject }))),
  prLabels: vi.fn((_id: number) => new Promise<PickList<Label_Serialize>>((resolve, reject) => pending.labels.push({ resolve, reject }))),
  prCreate: vi.fn((_id: number, _input: unknown, _op: string) => new Promise<PrOutcome>((resolve, reject) => pending.creates.push({ resolve, reject }))),
  prOpen: vi.fn((_id: number, _n: number) => Promise.resolve(null)),
  prRefresh: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ account: "Ready", branch: "main", remote: "origin", open: [] })),
  // The pull requests' list, asked for when the dialog opens with none held: no fork by default.
  prList: vi.fn((_id: number, _filter: string): Promise<unknown> => Promise.resolve("NotGithub")),
  githubStatus: vi.fn(() =>
    Promise.resolve({ set_up: true, connected: true, login: "me", key_fingerprint: null, notice: null, can_list: true }),
  ),
  opCancel: vi.fn((_op: string) => Promise.resolve(null)),
  status: vi.fn(() => new Promise(() => {})),
  stepsList: vi.fn(() => new Promise(() => {})),
  undoPlan: vi.fn(() => new Promise(() => {})),
  undoCover: vi.fn(() => new Promise(() => {})),
  forecast: vi.fn(() => Promise.resolve("Unknown")),
}));
type Listener = (e: { payload: unknown }) => void;
const changed = vi.hoisted(() => ({ list: [] as Listener[] }));
const sendings = vi.hoisted(() => ({ list: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  const repoChanged = {
    listen: (cb: Listener) => {
      changed.list.push(cb);
      return Promise.resolve(() => {
        changed.list = changed.list.filter((l) => l !== cb);
      });
    },
  };
  const prCreateSending = {
    listen: (cb: Listener) => {
      sendings.list.push(cb);
      return Promise.resolve(() => {
        sendings.list = sendings.list.filter((l) => l !== cb);
      });
    },
  };
  return {
    commands,
    events: { stepsChanged: quiet, repoChanged, repoGone: quiet, opProgress: quiet, clonePasswordIgnored: quiet, fetchStatusChanged: quiet, prCreateSending },
  };
});

import { useProvideApp } from "../actions/context";
import { paletteActions } from "../actions/paletteActions";
import { refMenuEntries } from "../actions/refActions";
import type { Action, Entry, PaletteEntry } from "../actions/types";
import { runWrite } from "../layout/writeGate";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import type { Workbench } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";
import { CreatePullDialog } from "./CreatePullDialog";
import * as text from "./pullText";
import { dropPulls, followPulls, heldPulls, pullsKey, refreshAllPulls, resetPullsForTests } from "./store";
import { INTO_REPOSITORY } from "./CreatePullDialog";
import { followHome, heldList, resetListsForTests } from "./listStore";
import { knownAccount, resetAccountForTests } from "../github/account";
import { closeConnect, connectAsk } from "../github/connect";
import { setOsForTests } from "../../platform";

const oid = (c: string) => c.repeat(40);

/** `main` (current, upstream origin/main), `develop` (same name on origin), `feat` (upstream origin/trunk), `lone` (on no remote). */
function refsOf(over: Partial<Refs_Serialize> = {}): Refs_Serialize {
  return {
    head: { Branch: "main" },
    locals: [
      { name: "develop", oid: oid("d"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
      { name: "feat", oid: oid("f"), upstream: "origin/trunk", upstream_configured: true, upstream_remote: "origin", upstream_branch: "trunk", ahead: 0, behind: 0, is_head: false, worktree: null },
      { name: "lone", oid: oid("e"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
      { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null },
    ],
    remotes: [
      { name: "origin/develop", oid: oid("d") },
      { name: "origin/main", oid: oid("a") },
      { name: "origin/trunk", oid: oid("f") },
      { name: "fork/develop", oid: oid("d") },
    ],
    tags: [],
    stashes: [],
    remote_names: ["fork", "origin"],
    active_remote: "origin",
    remote_addresses: [
      { name: "fork", address: "git@github.com:me/r.git", separate_push: false, holds_secret: false },
      { name: "origin", address: "git@github.com:o/r.git", separate_push: false, holds_secret: false },
    ],
    unborn_upstream: null,
    worktrees: [],
    ...over,
  } as Refs_Serialize;
}

let refsNow: Refs_Serialize = refsOf();
const openDialog = vi.fn();
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog,
};

function prepareOf(over: Partial<PrPrepare_Serialize> = {}): PrPrepare_Serialize {
  return {
    branch: "main",
    remote: "origin",
    remote_branch: "main",
    standing: "Same",
    targets: ["develop", "release", "trunk"],
    preset: "develop",
    title: "Fix the invite radius default",
    ...over,
  };
}

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

function renderDialog(over: Partial<PrPrepare_Serialize> = {}, target: string | null = null) {
  const onClose = vi.fn();
  render(<CreatePullDialog bench={bench} prepare={prepareOf(over)} target={target} onClose={onClose} />);
  return { onClose };
}

const dialog = () => screen.getByRole("dialog", { name: text.DIALOG_TITLE });
const button = (name: string | RegExp) => within(dialog()).getByRole("button", { name });
const mainButton = () => within(dialog()).getAllByRole("button").find((b) => [text.CREATE, text.PUSH_AND_CREATE, text.PUSHING, text.CREATING].includes(b.textContent ?? ""))!;
const picker = (label: string) => screen.getByRole("group", { name: label });
const chips = (label: string) => within(picker(label)).queryAllByRole("listitem").map((li) => li.querySelector(".truncate")?.textContent);

async function answerLists(people: string[] = ["octocat", "hubot", "me"], labels: Label_Serialize[] = [{ name: "bug", colour: "d73a4a" }, { name: "plain", colour: null }], capped = false) {
  await act(async () => {
    pending.people.at(-1)?.resolve({ entries: people, capped });
    pending.labels.at(-1)?.resolve({ entries: labels, capped });
  });
}

function emitRefsChanged() {
  for (const l of [...changed.list]) l({ payload: { id: 1, scopes: ["Refs"] } });
}

/** The core says create `opId` of repository `id` has ended its push and begins its requests. */
function emitSending(opId: string, id = 1) {
  for (const l of [...sendings.list]) l({ payload: { id, op_id: opId } });
}

beforeEach(() => {
  vi.clearAllMocks();
  pending.people = [];
  pending.labels = [];
  pending.creates = [];
  changed.list = [];
  sendings.list = [];
  refsNow = refsOf();
  resetPullsForTests();
  resetListsForTests();
  commands.prRefresh.mockImplementation(() => Promise.resolve({ account: "Ready", branch: "main", remote: "origin", open: [] }));
});
afterEach(async () => {
  // A create still running ends, so its push frees the repository's write gate.
  for (const c of pending.creates) c.reject({ kind: "Cancelled", message: "Cancelled.", detail: null });
  cleanup();
  await settle();
  clearNotices();
  resetPullsForTests();
  closeConnect();
});

// ---- The entries ----

const prOf = (entries: (Entry | PaletteEntry)[]) =>
  entries.filter((e): e is Action => e !== "separator" && e.kind === "run").filter((e) => e.id === "github.createPullRequest");
const local = (name: string, isHead = false): RefTarget => ({ kind: "Local", name, oid: oid("a"), isHead });
const remote = (name: string): RefTarget => ({ kind: "Remote", name, oid: oid("d") });

test("the current branch's menu offers Create pull request…, and building it asks the core nothing", () => {
  const [entry] = prOf(refMenuEntries(bench, local("main", true), null));
  expect(entry.label).toBe(text.CREATE_ENTRY);
  expect(entry.disabled).toBeNull();
  expect(commands.prEntry).not.toHaveBeenCalled();
  expect(commands.githubStatus).not.toHaveBeenCalled();
});

test("another branch's menu names CURRENT into THIS, THIS being its name on the current branch's remote (here also the active one)", () => {
  expect(prOf(refMenuEntries(bench, local("develop"), null))[0].label).toBe(text.createFromInto("main", "develop"));
  // Its upstream on the active remote is origin/trunk.
  expect(prOf(refMenuEntries(bench, local("feat"), null))[0].label).toBe(text.createFromInto("main", "trunk"));
  // No counterpart on the active remote: not offered.
  expect(prOf(refMenuEntries(bench, local("lone"), null))).toEqual([]);
  // A remote branch of the active remote, without the remote's name.
  expect(prOf(refMenuEntries(bench, remote("origin/develop"), null))[0].label).toBe(text.createFromInto("main", "develop"));
  // Another remote's branch, and the head's own remote branch: not offered.
  expect(prOf(refMenuEntries(bench, remote("fork/develop"), null))).toEqual([]);
  expect(prOf(refMenuEntries(bench, remote("origin/main"), null))).toEqual([]);
  expect(commands.prEntry).not.toHaveBeenCalled();
});

/** `main`'s upstream on `fork` (GitHub `me/r`), the active remote `origin`: the two differ. */
function refsUpstreamOnFork(): Refs_Serialize {
  const r = refsOf();
  return {
    ...r,
    locals: r.locals.map((b) => (b.name === "main" ? { ...b, upstream: "fork/main", upstream_remote: "fork", upstream_branch: "main" } : b)),
    remotes: [...r.remotes, { name: "fork/main", oid: oid("a") }, { name: "fork/topic", oid: oid("b") }],
  };
}

test("CURRENT into THIS: THIS is a branch of the current branch's upstream's remote, not the active remote's, when they differ", () => {
  refsNow = refsUpstreamOnFork();
  // A branch of the upstream's remote (fork): offered.
  expect(prOf(refMenuEntries(bench, remote("fork/topic"), null))[0].label).toBe(text.createFromInto("main", "topic"));
  expect(prOf(refMenuEntries(bench, remote("fork/develop"), null))[0].label).toBe(text.createFromInto("main", "develop"));
  // A local branch whose counterpart is on fork: offered, named as on fork.
  expect(prOf(refMenuEntries(bench, local("develop"), null))[0].label).toBe(text.createFromInto("main", "develop"));
  // The active remote's branches, and a local whose counterpart is only there: not offered.
  expect(prOf(refMenuEntries(bench, remote("origin/develop"), null))).toEqual([]);
  expect(prOf(refMenuEntries(bench, remote("origin/trunk"), null))).toEqual([]);
  expect(prOf(refMenuEntries(bench, local("feat"), null))).toEqual([]);
  // The branch main pushes to on fork: not offered.
  expect(prOf(refMenuEntries(bench, remote("fork/main"), null))).toEqual([]);
});

test("from that entry the dialog's Into opens with THIS chosen, never empty", async () => {
  refsNow = refsUpstreamOnFork();
  // The core reads the same remote: fork's branches are the targets.
  const prepare = prepareOf({ remote: "fork", remote_branch: "main", targets: ["develop", "topic"], preset: "develop" });
  commands.prEntry.mockResolvedValue({ Ready: prepare });
  prOf(refMenuEntries(bench, remote("fork/topic"), null))[0].run();
  await settle();
  expect(openDialog).toHaveBeenCalledWith({ kind: "CreatePull", prepare, target: "topic" });
  const { target } = openDialog.mock.calls.at(-1)![0];
  expect(prepare.targets).toContain(target);
  render(<CreatePullDialog bench={bench} prepare={prepare} target={target} onClose={() => {}} />);
  await settle();
  expect(chips(text.INTO)).toEqual(["topic"]);
});

test("disabled with the design's reasons: no branch, no GitHub remote, a write running", async () => {
  refsNow = refsOf({ head: { Detached: oid("a") } });
  expect(prOf(paletteActions(null, workspace()))[0].disabled).toBe(text.CHECK_OUT_FIRST);
  refsNow = refsOf({ head: { Unborn: "main" } });
  expect(prOf(paletteActions(null, workspace()))[0].disabled).toBe(text.CHECK_OUT_FIRST);
  refsNow = refsOf({ remote_addresses: [{ name: "origin", address: "git@gitlab.com:o/r.git", separate_push: false, holds_secret: false }] });
  expect(prOf(refMenuEntries(bench, local("main", true), null))[0].disabled).toBe(text.NOT_GITHUB);
  // The branch's remote is its upstream's, the active remote only without one.
  refsNow = refsOf({ active_remote: null });
  expect(prOf(refMenuEntries(bench, local("main", true), null))[0].disabled).toBeNull();
  refsNow = refsOf({ head: { Branch: "develop" }, active_remote: null });
  expect(prOf(refMenuEntries(bench, local("develop", true), null))[0].disabled).toBe(text.NOT_GITHUB);
  refsNow = refsOf({
    remote_addresses: [
      { name: "fork", address: "git@github.com:me/r.git", separate_push: false, holds_secret: false },
      { name: "origin", address: "git@gitlab.com:o/r.git", separate_push: false, holds_secret: false },
    ],
    active_remote: "fork",
  });
  // main's upstream is on origin, not on GitHub, though the active remote is.
  expect(prOf(refMenuEntries(bench, local("main", true), null))[0].disabled).toBe(text.NOT_GITHUB);
  refsNow = refsOf();
  let release = () => {};
  runWrite(1, "Merging feat", () => new Promise<void>((r) => (release = r)));
  expect(prOf(paletteActions(null, workspace()))[0].disabled).toBe("Wait for “Merging feat” to finish");
  release();
  await settle();
});

function workspace() {
  return {
    bench,
    name: "r",
    status: () => null,
    selected: () => null,
    graph: () => null,
    showFileDiff: () => {},
    focusCommitBox: () => {},
    toggleAmend: () => {},
    focusCommitSearch: () => {},
    backToWorkingChanges: () => {},
    cancelRunning: () => {},
  };
}

test("the palette lists github.createPullRequest; choosing it asks prEntry and opens the dialog with what it gave", async () => {
  const prepare = prepareOf();
  commands.prEntry.mockResolvedValueOnce({ Ready: prepare });
  const [entry] = prOf(paletteActions(null, workspace()));
  expect(entry.label).toBe(text.CREATE_ENTRY);
  expect(commands.prEntry).not.toHaveBeenCalled();
  entry.run();
  await settle();
  expect(commands.prEntry).toHaveBeenCalledWith(1);
  expect(openDialog).toHaveBeenCalledWith({ kind: "CreatePull", prepare, target: null });
});

test("another branch's entry opens the dialog with that branch as the target", async () => {
  const prepare = prepareOf();
  commands.prEntry.mockResolvedValueOnce({ Ready: prepare });
  prOf(refMenuEntries(bench, local("feat"), null))[0].run();
  await settle();
  expect(openDialog).toHaveBeenCalledWith({ kind: "CreatePull", prepare, target: "trunk" });
});

test("signed out: the entry opens the sign-in dialog, and from then on reads Sign in to GitHub…", async () => {
  commands.prEntry.mockResolvedValueOnce("SignIn");
  prOf(refMenuEntries(bench, local("main", true), null))[0].run();
  await settle();
  expect(connectAsk()).not.toBeNull();
  expect(openDialog).not.toHaveBeenCalled();
  const [entry] = prOf(refMenuEntries(bench, local("main", true), null));
  expect(entry.label).toBe(text.SIGN_IN_ENTRY);
  // Not a write, and not about the branch: offered even on a detached HEAD.
  refsNow = refsOf({ head: { Detached: oid("a") } });
  expect(prOf(refMenuEntries(bench, local("main", true), null))[0].disabled).toBeNull();
});

test("without the permission: the entry runs Connect again, and reads Connect GitHub again…", async () => {
  commands.prEntry.mockResolvedValueOnce("ConnectAgain");
  prOf(paletteActions(null, workspace()))[0].run();
  await settle();
  expect(connectAsk()).not.toBeNull();
  expect(openDialog).not.toHaveBeenCalled();
  expect(prOf(paletteActions(null, workspace()))[0].label).toBe(text.CONNECT_AGAIN_ENTRY);
});

test("the entry reads how the last refresh said the account stands, and building it asks nothing", async () => {
  const labels = () => [
    prOf(refMenuEntries(bench, local("main", true), null))[0].label,
    prOf(paletteActions(null, workspace()))[0].label,
    prOf(refMenuEntries(bench, local("develop"), null))[0].label,
  ];
  // Before the first answer.
  expect(labels()).toEqual([text.CREATE_ENTRY, text.CREATE_ENTRY, text.createFromInto("main", "develop")]);
  for (const [account, words] of [
    ["SignIn", text.SIGN_IN_ENTRY],
    ["ConnectAgain", text.CONNECT_AGAIN_ENTRY],
    ["Ready", null],
  ] as const) {
    resetPullsForTests();
    commands.prRefresh.mockImplementation(() => Promise.resolve({ account, open: [] }));
    followPulls(1, pullsKey(refsNow));
    await settle();
    const calls = commands.prRefresh.mock.calls.length;
    expect(labels()).toEqual(words === null ? [text.CREATE_ENTRY, text.CREATE_ENTRY, text.createFromInto("main", "develop")] : [words, words, words]);
    // Building the menus and the palette made no call.
    expect(commands.prRefresh).toHaveBeenCalledTimes(calls);
  }
  expect(commands.prEntry).not.toHaveBeenCalled();
  // The one call besides the refreshes: the Ready answer reads the account the profile
  // button knows nothing of yet (a call to the core); building asked nothing.
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
});

test("signing in, then the refresh that follows, changes the words without the entry being chosen", async () => {
  commands.prRefresh.mockImplementation(() => Promise.resolve({ account: "SignIn", open: [] }));
  followPulls(1, pullsKey(refsNow));
  await settle();
  expect(prOf(paletteActions(null, workspace()))[0].label).toBe(text.SIGN_IN_ENTRY);
  // An account signs in (from Settings or the workspace's dialog): every repository is asked again.
  let answer: (v: unknown) => void = () => {};
  commands.prRefresh.mockImplementation(() => new Promise((r) => (answer = r)));
  refreshAllPulls();
  // The stale words go at once.
  expect(prOf(paletteActions(null, workspace()))[0].label).toBe(text.CREATE_ENTRY);
  await settle();
  await act(async () => answer({ account: "ConnectAgain", open: [] }));
  expect(prOf(paletteActions(null, workspace()))[0].label).toBe(text.CONNECT_AGAIN_ENTRY);
  expect(commands.prEntry).not.toHaveBeenCalled();
});

test("an answer asked for before the account changed does not bring the old words back", async () => {
  let answer: (v: unknown) => void = () => {};
  commands.prRefresh.mockImplementation(() => new Promise((r) => (answer = r)));
  followPulls(1, pullsKey(refsNow));
  await settle();
  const old = answer;
  refreshAllPulls();
  await act(async () => old({ account: "SignIn", open: [] }));
  expect(prOf(paletteActions(null, workspace()))[0].label).toBe(text.CREATE_ENTRY);
  // The one asked for once that ended says how it stands now.
  await settle();
  await act(async () => answer({ account: "Ready", open: [] }));
  expect(prOf(paletteActions(null, workspace()))[0].label).toBe(text.CREATE_ENTRY);
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
});

test("the core's own refusal when the entry is chosen is said, and no dialog opens", async () => {
  commands.prEntry.mockResolvedValueOnce({ Disabled: "NotGithub" });
  prOf(paletteActions(null, workspace()))[0].run();
  await settle();
  expect(openDialog).not.toHaveBeenCalled();
  expect(notifications()[0].message).toBe(text.NOT_GITHUB);
});

// ---- The dialog ----

test("the dialog's status read tells the profile button's account store; an empty answer tells it nothing", async () => {
  resetAccountForTests();
  renderDialog();
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: "me" });
  cleanup();
  resetAccountForTests();
  commands.githubStatus.mockResolvedValueOnce(null as never);
  renderDialog();
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(2);
  expect(knownAccount()).toBeNull();
  expect(dialog()).toBeTruthy();
});

test("the fields open with what the core read, and the lists are asked for at once", async () => {
  renderDialog();
  expect(dialog()).toBeTruthy();
  expect(screen.getByText(text.FROM)).toBeTruthy();
  expect(screen.getByText("main")).toBeTruthy();
  expect(screen.queryByText(/^as /)).toBeNull();
  expect(chips(text.INTO)).toEqual(["develop"]);
  expect((screen.getByLabelText(text.TITLE) as HTMLInputElement).value).toBe("Fix the invite radius default");
  expect((screen.getByLabelText(text.DESCRIPTION) as HTMLTextAreaElement).value).toBe("");
  expect((screen.getByLabelText(text.DRAFT) as HTMLInputElement).checked).toBe(false);
  expect(commands.prPeople).toHaveBeenCalledTimes(1);
  expect(commands.prLabels).toHaveBeenCalledTimes(1);
  expect(within(picker(text.REVIEWERS)).getByText(text.LOADING)).toBeTruthy();
  expect(within(picker(text.LABELS)).getByText(text.LOADING)).toBeTruthy();
  // The first field has the focus.
  expect(document.activeElement).toBe(within(picker(text.INTO)).getByRole("combobox"));
  await settle();
});

test("as NAME on REMOTE only when the branch on the remote has another name", () => {
  renderDialog({ remote_branch: "trunk" });
  expect(screen.getByText(text.asOn("trunk", "origin"))).toBeTruthy();
});

test("the target the menu gave wins over the preset; none listed, none chosen", () => {
  renderDialog({}, "trunk");
  expect(chips(text.INTO)).toEqual(["trunk"]);
  cleanup();
  renderDialog({ preset: null });
  expect(chips(text.INTO)).toEqual([]);
  expect((mainButton() as HTMLButtonElement).disabled).toBe(true);
});

test("the four states of the line and the button", () => {
  renderDialog({ standing: "NotOnRemote" });
  expect(screen.getByText(text.notOnRemote("origin"))).toBeTruthy();
  expect(mainButton().textContent).toBe(text.PUSH_AND_CREATE);
  cleanup();
  renderDialog({ standing: { Ahead: 1 } });
  expect(screen.getByText(text.aheadOf(1, "origin", "main"))).toBeTruthy();
  expect(mainButton().textContent).toBe(text.PUSH_AND_CREATE);
  cleanup();
  renderDialog({ standing: { Ahead: 2 }, remote_branch: "trunk" });
  expect(screen.getByText("This branch is 2 commits ahead of origin/trunk. They are pushed first.")).toBeTruthy();
  cleanup();
  renderDialog({ standing: "BehindOrDiverged" });
  expect(screen.getByText(text.diverged("origin", "main"))).toBeTruthy();
  expect((mainButton() as HTMLButtonElement).disabled).toBe(true);
  cleanup();
  // Not compared: only the line says so; nothing is pushed and the button works.
  renderDialog({ standing: "NotCompared" });
  expect(
    screen.getByText("Could not compare the branch with the branch it pushes to, so nothing is pushed first. Push the branch yourself if it has new commits."),
  ).toBeTruthy();
  expect(mainButton().textContent).toBe(text.CREATE);
  expect((mainButton() as HTMLButtonElement).disabled).toBe(false);
  cleanup();
  renderDialog({ standing: "Same" });
  expect(screen.queryByText(/pushed first|diverged/)).toBeNull();
  expect(mainButton().textContent).toBe(text.CREATE);
  expect((mainButton() as HTMLButtonElement).disabled).toBe(false);
});

test("a blank title disables the button", async () => {
  renderDialog();
  const title = screen.getByLabelText(text.TITLE) as HTMLInputElement;
  fireEvent.change(title, { target: { value: "   " } });
  expect((mainButton() as HTMLButtonElement).disabled).toBe(true);
  await settle();
});

/** How many characters (code points, as the core counts) `s` has. */
const chars = (s: string) => [...s].length;
/** Whether `s` holds half of a surrogate pair. */
const broken = (s: string) => /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(s);

test("the title counts characters: 256 outside the basic plane are kept and sent whole, a 257th cannot be typed or pasted", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  const title = screen.getByLabelText(text.TITLE) as HTMLInputElement;
  const emoji = "😀".repeat(256);
  // Pasted, one more than allowed: cut at a character, never inside a pair.
  fireEvent.change(title, { target: { value: "a" + emoji } });
  expect(chars(title.value)).toBe(256);
  expect(broken(title.value)).toBe(false);
  expect(title.value).toBe("a" + "😀".repeat(255));
  fireEvent.change(title, { target: { value: emoji } });
  expect(title.value).toBe(emoji);
  // Typed at the end: nothing more goes in.
  await user.type(title, "🎉b");
  expect(title.value).toBe(emoji);
  fireEvent.click(mainButton());
  await settle();
  expect((commands.prCreate.mock.calls[0][1] as { title: string }).title).toBe(emoji);
});

test("the description counts characters: 65,536 outside the basic plane are kept and sent whole, more are cut at a character", async () => {
  renderDialog();
  await settle();
  const body = screen.getByLabelText(text.DESCRIPTION) as HTMLTextAreaElement;
  const most = "𝄞".repeat(65_536);
  fireEvent.change(body, { target: { value: "x" + most } });
  expect(chars(body.value)).toBe(65_536);
  expect(broken(body.value)).toBe(false);
  fireEvent.change(body, { target: { value: most } });
  expect(body.value).toBe(most);
  fireEvent.change(body, { target: { value: most + "𝄞" } });
  expect(body.value).toBe(most);
  fireEvent.click(mainButton());
  await settle();
  expect((commands.prCreate.mock.calls[0][1] as { body: string }).body).toBe(most);
});

test("Reviewers: filter, choose, chips removed by their button or Backspace; the account's own login is not offered", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await answerLists();
  const input = within(picker(text.REVIEWERS)).getByRole("combobox");
  await user.click(input);
  const options = () => within(picker(text.REVIEWERS)).queryAllByRole("option").map((o) => o.textContent);
  expect(options()).toEqual(["octocat", "hubot"]);
  // Assignees may be the account itself.
  await user.click(within(picker(text.ASSIGNEES)).getByRole("combobox"));
  expect(within(picker(text.ASSIGNEES)).queryAllByRole("option").map((o) => o.textContent)).toEqual(["octocat", "hubot", "me"]);
  await user.click(input);
  await user.type(input, "hu");
  expect(options()).toEqual(["hubot"]);
  await user.keyboard("{Enter}");
  expect(chips(text.REVIEWERS)).toEqual(["hubot"]);
  await user.clear(input);
  await user.keyboard("{ArrowDown}{ArrowUp}{Enter}");
  expect(chips(text.REVIEWERS)).toEqual(["hubot", "octocat"]);
  await user.click(within(picker(text.REVIEWERS)).getByRole("button", { name: "Remove hubot" }));
  expect(chips(text.REVIEWERS)).toEqual(["octocat"]);
  await user.click(input);
  await user.keyboard("{Backspace}");
  expect(chips(text.REVIEWERS)).toEqual([]);
});

test("at most 15 reviewers: a 16th cannot be added", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  const people = Array.from({ length: 20 }, (_, i) => `p${String(i).padStart(2, "0")}`);
  await answerLists(people);
  const input = within(picker(text.REVIEWERS)).getByRole("combobox");
  await user.click(input);
  for (let i = 0; i < 16; i++) {
    await user.click(within(picker(text.REVIEWERS)).getByRole("option", { name: people[i] }));
  }
  expect(chips(text.REVIEWERS)).toHaveLength(15);
  expect(within(picker(text.REVIEWERS)).getByRole("option", { name: people[15] }).getAttribute("aria-disabled")).toBe("true");
});

test("at most 10 assignees and 20 labels", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  const people = Array.from({ length: 12 }, (_, i) => `p${String(i).padStart(2, "0")}`);
  const many = Array.from({ length: 22 }, (_, i) => ({ name: `l${String(i).padStart(2, "0")}`, colour: null }));
  await answerLists(people, many);
  await user.click(within(picker(text.ASSIGNEES)).getByRole("combobox"));
  for (const p of people) await user.click(within(picker(text.ASSIGNEES)).getByRole("option", { name: p }));
  expect(chips(text.ASSIGNEES)).toHaveLength(10);
  await user.click(within(picker(text.LABELS)).getByRole("combobox"));
  for (const l of many) await user.click(within(picker(text.LABELS)).getByRole("option", { name: l.name }));
  expect(chips(text.LABELS)).toHaveLength(20);
});

test("a label's colour dot only with a colour; the cap line past 1,000", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await answerLists(["octocat"], [{ name: "bug", colour: "d73a4a" }, { name: "plain", colour: null }], true);
  await user.click(within(picker(text.LABELS)).getByRole("combobox"));
  const bug = within(picker(text.LABELS)).getByRole("option", { name: "bug" });
  const plain = within(picker(text.LABELS)).getByRole("option", { name: "plain" });
  expect((bug.querySelector("[data-dot]") as HTMLElement).style.backgroundColor).toBe("rgb(215, 58, 74)");
  expect(plain.querySelector("[data-dot]")).toBeNull();
  expect(within(picker(text.LABELS)).getByText(text.SHOWING_FIRST)).toBeTruthy();
});

test("a list that failed says so, Try again asks again, and the button stays enabled", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await act(async () => {
    pending.people[0].reject({ kind: "Io", message: text.UNREACHABLE, detail: null });
    pending.labels[0].reject({ kind: "Io", message: text.UNREACHABLE, detail: null });
  });
  expect(within(picker(text.REVIEWERS)).getByText(text.COULD_NOT_LOAD_REVIEWERS)).toBeTruthy();
  expect(within(picker(text.ASSIGNEES)).getByText(text.COULD_NOT_LOAD_ASSIGNEES)).toBeTruthy();
  expect(within(picker(text.LABELS)).getByText(text.COULD_NOT_LOAD_LABELS)).toBeTruthy();
  expect((mainButton() as HTMLButtonElement).disabled).toBe(false);
  await user.click(within(picker(text.LABELS)).getByRole("button", { name: text.TRY_AGAIN }));
  expect(commands.prLabels).toHaveBeenCalledTimes(2);
  expect(within(picker(text.LABELS)).getByText(text.LOADING)).toBeTruthy();
  await user.click(within(picker(text.REVIEWERS)).getByRole("button", { name: text.TRY_AGAIN }));
  expect(commands.prPeople).toHaveBeenCalledTimes(2);
});

async function choose(user: ReturnType<typeof userEvent.setup>, label: string, name: string) {
  await user.click(within(picker(label)).getByRole("combobox"));
  await user.click(within(picker(label)).getByRole("option", { name }));
}

test("pressing the button twice sends one create, with what the dialog shows", async () => {
  const user = userEvent.setup();
  renderDialog({ standing: { Ahead: 2 } });
  await settle();
  await answerLists();
  await choose(user, text.REVIEWERS, "octocat");
  await choose(user, text.ASSIGNEES, "me");
  await choose(user, text.LABELS, "bug");
  await user.type(screen.getByLabelText(text.DESCRIPTION), "Body");
  await user.click(screen.getByLabelText(text.DRAFT));
  fireEvent.click(mainButton());
  fireEvent.click(mainButton());
  await settle();
  expect(commands.prCreate).toHaveBeenCalledTimes(1);
  const [id, input, opId] = commands.prCreate.mock.calls[0];
  expect(id).toBe(1);
  expect(input).toEqual({
    branch: "main",
    remote: "origin",
    remote_branch: "main",
    target: "develop",
    title: "Fix the invite radius default",
    body: "Body",
    draft: true,
    reviewers: ["octocat"],
    assignees: ["me"],
    labels: ["bug"],
    push: true,
  });
  expect(typeof opId).toBe("string");
});

test("while it runs: fields disabled, Pushing… with Cancel that cancels the push, then Creating… with Cancel disabled", async () => {
  renderDialog({ standing: "NotOnRemote" });
  await settle();
  fireEvent.click(mainButton());
  await settle();
  expect(mainButton().textContent).toBe(text.PUSHING);
  expect((mainButton() as HTMLButtonElement).disabled).toBe(true);
  expect((screen.getByLabelText(text.TITLE) as HTMLInputElement).disabled).toBe(true);
  expect((screen.getByLabelText(text.DESCRIPTION) as HTMLTextAreaElement).disabled).toBe(true);
  expect((screen.getByLabelText(text.DRAFT) as HTMLInputElement).disabled).toBe(true);
  expect((within(picker(text.REVIEWERS)).getByRole("combobox") as HTMLInputElement).disabled).toBe(true);
  const cancel = button(text.CANCEL) as HTMLButtonElement;
  expect(cancel.disabled).toBe(false);
  fireEvent.click(cancel);
  expect(commands.opCancel).toHaveBeenCalledWith(commands.prCreate.mock.calls[0][2]);
  // The push ended: the core says this create begins its requests.
  await act(async () => emitSending(commands.prCreate.mock.calls[0][2]));
  expect(mainButton().textContent).toBe(text.CREATING);
  expect((button(text.CANCEL) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => pending.creates[0].resolve({ Created: { number: 12, follow_up: "Done" } }));
});

test("Pushing… lasts until the core says this create's requests begin: not a references change, not another create's", async () => {
  renderDialog({ standing: "NotOnRemote" });
  await settle();
  fireEvent.click(mainButton());
  await settle();
  const opId = commands.prCreate.mock.calls[0][2];
  const gate = () => prOf(paletteActions(null, workspace()))[0].disabled;
  const pushing = () => {
    expect(mainButton().textContent).toBe(text.PUSHING);
    expect((button(text.CANCEL) as HTMLButtonElement).disabled).toBe(false);
    // The push holds the repository's write gate.
    expect(gate()).toBe("Wait for “Pushing main” to finish");
  };
  pushing();
  // An automatic fetch ends while the push runs.
  await act(async () => emitRefsChanged());
  pushing();
  // Another create's, and this create's id for another repository.
  await act(async () => emitSending("another-op"));
  await act(async () => emitSending(opId, 2));
  pushing();
  await act(async () => emitSending(opId));
  expect(mainButton().textContent).toBe(text.CREATING);
  expect((button(text.CANCEL) as HTMLButtonElement).disabled).toBe(true);
  await settle();
  // No write waits on GitHub.
  expect(gate()).toBeNull();
  await act(async () => pending.creates[0].resolve({ Created: { number: 12, follow_up: "Done" } }));
});

test("with nothing to push it reads Creating… at once, Cancel disabled", async () => {
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  expect(mainButton().textContent).toBe(text.CREATING);
  expect((button(text.CANCEL) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => pending.creates[0].resolve({ Created: { number: 12, follow_up: "Done" } }));
});

test("a cancelled push leaves the dialog as it was, with nothing said", async () => {
  renderDialog({ standing: "NotOnRemote" });
  await settle();
  fireEvent.click(mainButton());
  await settle();
  await act(async () => pending.creates[0].reject({ kind: "Cancelled", message: "Cancelled.", detail: null }));
  expect(mainButton().textContent).toBe(text.PUSH_AND_CREATE);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(notifications()).toEqual([]);
});

test("Created: the dialog closes, the notice offers Open on GitHub, the chip is set at once and asked again", async () => {
  followPulls(1, pullsKey(refsNow));
  await settle();
  const { onClose } = renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  // The refresh after the create stays unanswered: what was set at once is what is held.
  commands.prRefresh.mockClear();
  commands.prRefresh.mockImplementation(() => new Promise(() => {}));
  await act(async () => pending.creates[0].resolve({ Created: { number: 12, follow_up: "Done" } }));
  expect(onClose).toHaveBeenCalled();
  const [n] = notifications();
  expect(n.message).toBe(text.created(12));
  expect(n.action?.label).toBe(text.OPEN_ON_GITHUB);
  n.action?.run(() => {});
  expect(commands.prOpen).toHaveBeenCalledWith(1, 12);
  expect(heldPulls(1).pulls).toEqual([{ number: 12, draft: false, base: "develop" }]);
  await settle();
  expect(commands.prRefresh).toHaveBeenCalledWith(1);
});

test("a branch switched while it ran: no chip is set for the new branch", async () => {
  followPulls(1, pullsKey(refsNow));
  await settle();
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  followPulls(1, pullsKey(refsOf({ head: { Branch: "develop" } })));
  await act(async () => pending.creates[0].resolve({ Created: { number: 12, follow_up: "Done" } }));
  expect(heldPulls(1).pulls).toEqual([]);
});

test.each([
  ["AssigneesLabels", text.createdButAssigneesAndLabels(7)],
  ["Reviewers", text.createdButReviewers(7)],
  ["Both", text.createdButAll(7)],
] as const)("Created with follow-up %s: its sentence, with Open on GitHub", async (follow_up, sentence) => {
  const { onClose } = renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  await act(async () => pending.creates[0].resolve({ Created: { number: 7, follow_up } }));
  expect(onClose).toHaveBeenCalled();
  expect(notifications()[0].message).toBe(sentence);
  expect(notifications()[0].action?.label).toBe(text.OPEN_ON_GITHUB);
});

test("OpenUnread: its sentence, with Open on GitHub", async () => {
  const { onClose } = renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  await act(async () => pending.creates[0].resolve({ OpenUnread: { number: 9 } }));
  expect(onClose).toHaveBeenCalled();
  expect(notifications()[0].message).toBe(text.openButUnreadable(9));
  expect(notifications()[0].action?.label).toBe(text.OPEN_ON_GITHUB);
});

test("a failure keeps the dialog open with its sentence and every field as it was", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  await answerLists();
  await choose(user, text.LABELS, "bug");
  await user.type(screen.getByLabelText(text.DESCRIPTION), "Body");
  fireEvent.click(mainButton());
  await settle();
  await act(async () => pending.creates[0].reject({ kind: "Io", message: text.noCommits("main", "develop"), detail: null }));
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toBe(text.noCommits("main", "develop"));
  expect((screen.getByLabelText(text.DESCRIPTION) as HTMLTextAreaElement).value).toBe("Body");
  expect(chips(text.LABELS)).toEqual(["bug"]);
  expect(chips(text.INTO)).toEqual(["develop"]);
  expect(mainButton().textContent).toBe(text.CREATE);
  expect((mainButton() as HTMLButtonElement).disabled).toBe(false);
  expect(notifications()).toEqual([]);
});

test("a refusal that comes after the dialog closed (its tab closed) is told in a notice, once, under its repository (B165)", async () => {
  // The tab's name, read when Send is pressed: the tab and its name are gone by the answer.
  const app = { tabs: [{ id: 1, name: "my\u202Eapp", path: "/work/app", head: null }], activeId: 1, recent: [], openRepo() {}, initRepo() {}, cloneRepo() {}, openSettings() {}, activateTab() {}, closeTab() {}, openRecent() {} };
  function WithApp() {
    useProvideApp(app);
    return <CreatePullDialog bench={bench} prepare={prepareOf()} target={null} onClose={() => {}} />;
  }
  render(<WithApp />);
  await settle();
  fireEvent.click(mainButton());
  await settle();
  cleanup();
  await act(async () => pending.creates[0].reject({ kind: "Io", message: text.noCommits("main", "develop"), detail: null }));
  await settle();
  expect(notifications().map((n) => n.message)).toEqual([`Creating the pull request in my[U+202E]app was refused. ${text.noCommits("main", "develop")}`]);
  expect(notifications()[0].repoId).toBe(1);
  // With no tab name known: the core's sentence alone, still under the repository.
  clearNotices();
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  cleanup();
  await act(async () => pending.creates[1].reject({ kind: "Io", message: text.noCommits("main", "develop"), detail: null }));
  await settle();
  expect(notifications().map((n) => [n.message, n.repoId])).toEqual([[text.noCommits("main", "develop"), 1]]);
  // A cancelled create says nothing; a sign-in failure is told once, by the run's own notice.
  clearNotices();
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  cleanup();
  await act(async () => pending.creates[2].reject({ kind: "SignInFailed", message: "Sign in to GitHub again.", detail: null }));
  await settle();
  expect(notifications().map((n) => n.message)).toEqual(["Sign in to GitHub again."]);
});

test.each(["PullAlreadyOpen", "PullRefused"] as const)("refused as %s: the chip is asked for again, told by the error's kind", async (kind) => {
  followPulls(1, pullsKey(refsNow));
  await settle();
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  commands.prRefresh.mockClear();
  // The core's sentence names the branch as it is, an invisible character included.
  const message = "A pull request from ma\u200Bin into develop is already open.";
  await act(async () => pending.creates[0].reject({ kind, message, detail: null }));
  await settle();
  expect(screen.getByRole("alert").textContent).toBe("A pull request from ma[U+200B]in into develop is already open.");
  expect(commands.prRefresh).toHaveBeenCalledWith(1);
});

test("another refusal does not ask for the chip; the error line shows the core's text through visibleText", async () => {
  followPulls(1, pullsKey(refsNow));
  await settle();
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  commands.prRefresh.mockClear();
  await act(async () => pending.creates[0].reject({ kind: "Io", message: "x\u202Ey has no commits that develop lacks.", detail: null }));
  await settle();
  expect(screen.getByRole("alert").textContent).toBe("x[U+202E]y has no commits that develop lacks.");
  expect(commands.prRefresh).not.toHaveBeenCalled();
});

test("a create refused as signed out after the account was able asks every repository again", async () => {
  followPulls(1, pullsKey(refsNow));
  followPulls(2, pullsKey(refsNow));
  await settle();
  renderDialog();
  await settle();
  fireEvent.click(mainButton());
  await settle();
  commands.prRefresh.mockClear();
  await act(async () => pending.creates[0].reject({ kind: "Io", message: text.SIGN_IN_AGAIN, detail: null }));
  await settle();
  expect(commands.prRefresh.mock.calls.map(([id]) => id).sort()).toEqual([1, 2]);
});

test("a label's name is in no notification", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await answerLists(["octocat"], [{ name: "secret-label 🔥", colour: "00ff00" }]);
  await choose(user, text.LABELS, "secret-label 🔥");
  fireEvent.click(mainButton());
  await settle();
  await act(async () => pending.creates[0].resolve({ Created: { number: 3, follow_up: "AssigneesLabels" } }));
  for (const n of notifications()) {
    expect(n.message).not.toContain("secret-label");
    expect(n.detail ?? "").not.toContain("secret-label");
  }
});

test("Escape closes while idle, not while creating; Cmd+Enter presses the button", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  await user.keyboard("{Meta>}{Enter}{/Meta}");
  await settle();
  expect(commands.prCreate).toHaveBeenCalledTimes(1);
  await user.keyboard("{Escape}");
  expect(onClose).not.toHaveBeenCalled();
  await act(async () => pending.creates[0].reject({ kind: "Io", message: text.UNREACHABLE, detail: null }));
  await user.keyboard("{Escape}");
  expect(onClose).toHaveBeenCalled();
});

test("Escape with a picker's list open closes the list only; a second Escape closes the dialog", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  await answerLists();
  await user.type(screen.getByLabelText(text.DESCRIPTION), "Body");
  for (const label of [text.INTO, text.REVIEWERS, text.ASSIGNEES, text.LABELS]) {
    const field = within(picker(label)).getByRole("combobox");
    await user.click(field);
    await user.type(field, "o");
    expect(within(picker(label)).queryByRole("listbox")).not.toBeNull();
    await user.keyboard("{Escape}");
    expect(within(picker(label)).queryByRole("listbox")).toBeNull();
    expect(field.getAttribute("aria-expanded")).toBe("false");
    expect(onClose).not.toHaveBeenCalled();
    expect(dialog()).toBeTruthy();
    expect((field as HTMLInputElement).value).toBe("o");
  }
  expect((screen.getByLabelText(text.DESCRIPTION) as HTMLTextAreaElement).value).toBe("Body");
  await user.keyboard("{Escape}");
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("Escape is the focused picker's even when an earlier picker's list was left shown", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  await answerLists();
  const into = within(picker(text.INTO)).getByRole("combobox");
  await user.type(into, "m");
  expect(into.getAttribute("aria-expanded")).toBe("true");
  // As WebKit may: the focus leaves Into with no blur heard, so its list stays shown.
  const deaf = (e: Event) => e.stopImmediatePropagation();
  window.addEventListener("focusout", deaf, true);
  onTestFinished(() => window.removeEventListener("focusout", deaf, true));
  const reviewers = within(picker(text.REVIEWERS)).getByRole("combobox");
  act(() => reviewers.focus());
  window.removeEventListener("focusout", deaf, true);
  expect(into.getAttribute("aria-expanded")).toBe("true");
  await user.type(reviewers, "o");
  expect(reviewers.getAttribute("aria-expanded")).toBe("true");
  await user.keyboard("{Escape}");
  expect(reviewers.getAttribute("aria-expanded")).toBe("false");
  expect(onClose).not.toHaveBeenCalled();
});

test("focus stays inside: Tab from the last control comes back to the first", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  const first = within(picker(text.INTO)).getByRole("combobox");
  expect(document.activeElement).toBe(first);
  for (let i = 0; i < 30; i++) {
    await user.tab();
    expect(dialog().contains(document.activeElement)).toBe(true);
  }
});

// ---- Keys, lists and what is kept ----

test("a freshly opened dialog closes on one Escape: the first field's list does not open on focus", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  const into = within(picker(text.INTO)).getByRole("combobox");
  expect(document.activeElement).toBe(into);
  expect(into.getAttribute("aria-expanded")).toBe("false");
  expect(within(picker(text.INTO)).queryByRole("listbox")).toBeNull();
  await user.keyboard("{Escape}");
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a picker's list opens on a click, on typing or on Down; Tab through the pickers opens none", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await answerLists();
  const into = within(picker(text.INTO)).getByRole("combobox");
  const listed = () => into.getAttribute("aria-expanded") === "true";
  await user.keyboard("{ArrowDown}");
  expect(listed()).toBe(true);
  await user.keyboard("{Escape}");
  expect(listed()).toBe(false);
  await user.type(into, "d");
  expect(listed()).toBe(true);
  await user.keyboard("{Escape}");
  await user.click(screen.getByLabelText(text.TITLE));
  await user.click(into);
  expect(listed()).toBe(true);
  await user.click(screen.getByLabelText(text.TITLE));
  for (let i = 0; i < 8; i++) {
    await user.tab();
    expect(dialog().querySelector('[role=combobox][aria-expanded="true"]')).toBeNull();
  }
});

test("Enter and Up act only on a list that is shown", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  const into = within(picker(text.INTO)).getByRole("combobox");
  // Enter on a closed list leaves Into's choice as it is.
  await user.keyboard("{Enter}");
  expect(chips(text.INTO)).toEqual(["develop"]);
  // Down opens and marks the second; Escape closes; Up is not taken while closed.
  await user.keyboard("{ArrowDown}");
  expect(into.getAttribute("aria-activedescendant")).toMatch(/-1$/);
  await user.keyboard("{Escape}{ArrowUp}{ArrowDown}");
  expect(into.getAttribute("aria-activedescendant")).toMatch(/-2$/);
});

test("a picker disabled while its list is open lists nothing, and Escape is the dialog's again after a refusal", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  const into = within(picker(text.INTO)).getByRole("combobox");
  await user.keyboard("{ArrowDown}");
  expect(into.getAttribute("aria-expanded")).toBe("true");
  await user.keyboard("{Meta>}{Enter}{/Meta}");
  await settle();
  expect(into.getAttribute("aria-expanded")).toBe("false");
  expect(within(picker(text.INTO)).queryByRole("listbox")).toBeNull();
  await act(async () => pending.creates[0].reject({ kind: "Io", message: text.UNREACHABLE, detail: null }));
  await user.keyboard("{Escape}");
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a list shown but not focused does not take the dialog's Escape", async () => {
  const user = userEvent.setup();
  const { onClose } = renderDialog();
  await settle();
  const into = within(picker(text.INTO)).getByRole("combobox");
  await user.keyboard("{ArrowDown}");
  expect(into.getAttribute("aria-expanded")).toBe("true");
  // The focus moves away without a blur reaching the picker (a field disabled under it).
  act(() => (screen.getByLabelText(text.TITLE) as HTMLInputElement).focus());
  into.setAttribute("aria-expanded", "true");
  await user.keyboard("{Escape}");
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a failed read of the account's status is dropped silently, and nobody is left out of Reviewers", async () => {
  commands.githubStatus.mockRejectedValueOnce({ kind: "Io", message: "x", detail: null });
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await answerLists();
  expect(notifications()).toEqual([]);
  await user.click(within(picker(text.REVIEWERS)).getByRole("combobox"));
  expect(within(picker(text.REVIEWERS)).getAllByRole("option").map((o) => o.textContent)).toEqual(["octocat", "hubot", "me"]);
});

test("a failed list read learns how the account stands", async () => {
  followPulls(1, pullsKey(refsNow));
  await settle();
  renderDialog();
  await settle();
  commands.prRefresh.mockClear();
  await act(async () => pending.people[0].reject({ kind: "Io", message: text.SIGN_IN_AGAIN, detail: null }));
  await settle();
  expect(commands.prRefresh).toHaveBeenCalledWith(1);
});

test("the lists are kept for the repository: a second open shows them at once and asks again in the background", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await answerLists(["octocat"], [{ name: "bug", colour: null }]);
  cleanup();
  renderDialog();
  await settle();
  expect(commands.prPeople).toHaveBeenCalledTimes(2);
  expect(commands.prLabels).toHaveBeenCalledTimes(2);
  expect(within(picker(text.REVIEWERS)).queryByText(text.LOADING)).toBeNull();
  await user.click(within(picker(text.LABELS)).getByRole("combobox"));
  expect(within(picker(text.LABELS)).getAllByRole("option").map((o) => o.textContent)).toEqual(["bug"]);
  // The new answer replaces it.
  await answerLists(["octocat", "hubot"], [{ name: "bug", colour: null }, { name: "docs", colour: null }]);
  expect(within(picker(text.LABELS)).getAllByRole("option").map((o) => o.textContent)).toEqual(["bug", "docs"]);
  // A failed re-ask keeps the old list, silently.
  cleanup();
  renderDialog();
  await settle();
  await act(async () => {
    pending.people.at(-1)?.reject({ kind: "Io", message: text.UNREACHABLE, detail: null });
    pending.labels.at(-1)?.reject({ kind: "Io", message: text.UNREACHABLE, detail: null });
  });
  expect(within(picker(text.LABELS)).queryByText(text.COULD_NOT_LOAD_LABELS)).toBeNull();
  await user.click(within(picker(text.LABELS)).getByRole("combobox"));
  expect(within(picker(text.LABELS)).getAllByRole("option").map((o) => o.textContent)).toEqual(["bug", "docs"]);
  expect(notifications()).toEqual([]);
});

test("the kept lists go when the repository's tab closes and when the account changes", async () => {
  for (const drop of [() => dropPulls(1), () => refreshAllPulls()]) {
    renderDialog();
    await settle();
    await answerLists();
    cleanup();
    act(drop);
    renderDialog();
    await settle();
    expect(within(picker(text.REVIEWERS)).getByText(text.LOADING)).toBeTruthy();
    expect(within(picker(text.LABELS)).getByText(text.LOADING)).toBeTruthy();
    await answerLists();
    cleanup();
  }
});

// ---- Into repository (design Part 4) ----

/** The pull requests' list of a fork `me/r` whose parent is `o/r` (default branch `main`), or of no fork. */
function forkList(parent: { owner: string; name: string; base: string | null } | null) {
  return { Listed: { repo_key: "me/r", items: [], more: false, methods: ["Merge", "Squash", "Rebase"], parent } };
}

test("not a fork: no Into repository, and the list was asked once when the dialog opened", async () => {
  commands.prList.mockResolvedValue(forkList(null));
  renderDialog();
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(1);
  expect(commands.prList).toHaveBeenCalledWith(1, "Mine");
  expect(screen.queryByLabelText(INTO_REPOSITORY)).toBeNull();
  expect(chips(text.INTO)).toEqual(["develop"]);
});

test("a fork: Into repository offers the parent (the default, Into its default branch) and the fork itself", async () => {
  commands.prList.mockResolvedValue(forkList({ owner: "o", name: "r", base: "main" }));
  renderDialog();
  await settle();
  const choice = screen.getByLabelText(INTO_REPOSITORY) as HTMLSelectElement;
  expect([...choice.options].map((o) => o.textContent)).toEqual(["o/r", "me/r"]);
  expect(choice.value).toBe("parent");
  expect(chips(text.INTO)).toEqual(["main"]);
  fireEvent.click(mainButton());
  await settle();
  expect(commands.prCreate).toHaveBeenCalledTimes(1);
  expect(commands.prCreate.mock.calls[0][1]).toMatchObject({ target: "main", into_parent: true });
  // Created: the pull requests' list is asked again.
  commands.prList.mockClear();
  await act(async () => pending.creates[0].resolve({ Created: { number: 5, follow_up: "Done" } }));
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(1);
});

test("a fork, the fork chosen: Into is the fork's branches and nothing says into the parent", async () => {
  commands.prList.mockResolvedValue(forkList({ owner: "o", name: "r", base: "main" }));
  renderDialog();
  await settle();
  fireEvent.change(screen.getByLabelText(INTO_REPOSITORY), { target: { value: "fork" } });
  expect(chips(text.INTO)).toEqual(["develop"]);
  fireEvent.click(mainButton());
  await settle();
  const input = commands.prCreate.mock.calls[0][1] as Record<string, unknown>;
  expect(input.target).toBe("develop");
  expect("into_parent" in input).toBe(false);
});

test("a parent whose default branch is not known: nothing can be created into it", async () => {
  commands.prList.mockResolvedValue(forkList({ owner: "o", name: "r", base: null }));
  renderDialog();
  await settle();
  expect(mainButton()).toHaveProperty("disabled", true);
});

test("a list already held is used as it is: no request when the dialog opens", async () => {
  commands.prList.mockResolvedValue(forkList({ owner: "o", name: "r", base: "main" }));
  renderDialog();
  await settle();
  cleanup();
  commands.prList.mockClear();
  expect(heldList(1).shown.kind).toBe("listed");
  renderDialog();
  await settle();
  expect(commands.prList).not.toHaveBeenCalled();
  expect(screen.getByLabelText(INTO_REPOSITORY)).toBeTruthy();
});

test("a parent that arrives after the person changed the form shows Into repository with the fork kept chosen", async () => {
  let answer!: (v: unknown) => void;
  commands.prList.mockReturnValue(new Promise((r) => (answer = r)));
  renderDialog();
  await settle();
  expect(screen.queryByLabelText(INTO_REPOSITORY)).toBeNull();
  fireEvent.change(screen.getByLabelText(text.TITLE), { target: { value: "Mine, into my fork" } });
  await act(async () => answer(forkList({ owner: "o", name: "r", base: "main" })));
  await settle();
  const choice = screen.getByLabelText(INTO_REPOSITORY) as HTMLSelectElement;
  expect(choice.value).toBe("fork");
  expect(chips(text.INTO)).toEqual(["develop"]);
  fireEvent.click(mainButton());
  await settle();
  const input = commands.prCreate.mock.calls[0][1] as Record<string, unknown>;
  expect(input.target).toBe("develop");
  expect("into_parent" in input).toBe(false);
});

test("a parent that arrives before anything was changed is the default, as when it is there from the start", async () => {
  let answer!: (v: unknown) => void;
  commands.prList.mockReturnValue(new Promise((r) => (answer = r)));
  renderDialog();
  await settle();
  await act(async () => answer(forkList({ owner: "o", name: "r", base: "main" })));
  await settle();
  expect((screen.getByLabelText(INTO_REPOSITORY) as HTMLSelectElement).value).toBe("parent");
  expect(chips(text.INTO)).toEqual(["main"]);
});

test("the list going unknown while the dialog is open does not move the pull request back to the fork", async () => {
  commands.prList.mockResolvedValue(forkList({ owner: "o", name: "r", base: "main" }));
  followHome(1, "origin https://github.com/me/r.git");
  renderDialog();
  await settle();
  expect((screen.getByLabelText(INTO_REPOSITORY) as HTMLSelectElement).value).toBe("parent");
  // The home changed elsewhere: what was shown goes, and the new answer has not come.
  commands.prList.mockReturnValue(new Promise(() => {}));
  act(() => followHome(1, "origin https://github.com/me/other.git"));
  await settle();
  expect(heldList(1).shown.kind).toBe("unknown");
  expect((screen.getByLabelText(INTO_REPOSITORY) as HTMLSelectElement).value).toBe("parent");
  fireEvent.click(mainButton());
  await settle();
  expect(commands.prCreate.mock.calls[0][1]).toMatchObject({ target: "main", into_parent: true });
});

test("on Windows and Linux Ctrl+Enter presses the button and the system key with Enter does not; on macOS Ctrl+Enter does not", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await user.keyboard("{Control>}{Enter}{/Control}");
  await settle();
  expect(commands.prCreate).not.toHaveBeenCalled();
  cleanup();
  for (const which of ["windows", "linux"] as const) {
    setOsForTests(which);
    try {
      commands.prCreate.mockClear();
      renderDialog();
      await settle();
      await user.keyboard("{Meta>}{Enter}{/Meta}");
      await settle();
      expect(commands.prCreate).not.toHaveBeenCalled();
      await user.keyboard("{Control>}{Enter}{/Control}");
      await settle();
      expect(commands.prCreate).toHaveBeenCalledTimes(1);
      await act(async () => pending.creates[pending.creates.length - 1].reject({ kind: "Io", message: text.UNREACHABLE, detail: null }));
      cleanup();
    } finally {
      setOsForTests("macos");
    }
  }
});

test("on Windows and Linux Ctrl+Alt+Enter (AltGr+Enter) does not send; on macOS ⌘⌃↩ still sends", async () => {
  const user = userEvent.setup();
  renderDialog();
  await settle();
  await user.keyboard("{Meta>}{Control>}{Enter}{/Control}{/Meta}");
  await settle();
  expect(commands.prCreate).toHaveBeenCalledTimes(1);
  await act(async () => pending.creates[pending.creates.length - 1].reject({ kind: "Io", message: text.UNREACHABLE, detail: null }));
  cleanup();
  for (const which of ["windows", "linux"] as const) {
    setOsForTests(which);
    commands.prCreate.mockClear();
    renderDialog();
    await settle();
    await user.keyboard("{Control>}{Alt>}{Enter}{/Alt}{/Control}");
    // Windows reports AltGr as Ctrl+Alt (above); the AltGraph key itself sets neither.
    await user.keyboard("{AltGraph>}{Enter}{/AltGraph}");
    await settle();
    expect(commands.prCreate).not.toHaveBeenCalled();
    cleanup();
  }
});
