/**
 * The `PULL REQUESTS` section of the left panel: when it is shown, its
 * lines (part of the panel's one list), when its list is asked for and which answers are
 * taken, its menus, its merge dialog and what they run.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PrList_Serialize, PullItem_Serialize, Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, emit, resetBindings } from "../../test/bindings";
import { passArming } from "../../test/clock";
import { resetAutoFetchForTests, startAutoFetch } from "../remotes/autoFetch";
import { resetOpsForTests } from "../remotes/ops";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import type { Workbench } from "../refs/actions";
import { RefsPanel } from "../refs/RefsPanel";
import { heldList, resetListsForTests } from "./listStore";
import { CHANGES_REQUESTED, CHECKS_FAILED, DRAFT_REASON, NO_METHOD } from "./MergePullDialog";
import { CONNECT_LINE, MORE_LINE } from "./PullsSection";
import { closeConnect, connectAsk } from "../github/connect";
import { dropPulls, refreshAllPulls, resetPullsForTests } from "./store";

const ID = 2;
const oid = (c: string) => c.repeat(40);

/** `main` (current, upstream origin/main); `origin` on `address`. */
function refsOf(address = "git@github.com:o/r.git"): Refs_Serialize {
  return {
    head: { Branch: "main" },
    locals: [{ name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null }],
    remotes: [{ name: "origin/main", oid: oid("a") }],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    remote_addresses: [{ name: "origin", address, separate_push: false, holds_secret: false }],
    unborn_upstream: null,
    worktrees: [],
  } as Refs_Serialize;
}

function item(number: number, over: Partial<PullItem_Serialize> = {}): PullItem_Serialize {
  return {
    number,
    title: `Title of ${number}`,
    author: "dino",
    draft: false,
    state: "Ready",
    head: "feature/x",
    head_in_fork: false,
    head_oid: oid("b"),
    base: "main",
    blocked_by: null,
    ...over,
  };
}

function listed(items: PullItem_Serialize[], over: { more?: boolean; methods?: ("Merge" | "Squash" | "Rebase")[] } = {}): PrList_Serialize {
  return { Listed: { repo_key: "o/r", items, more: over.more ?? false, methods: over.methods ?? ["Merge", "Squash", "Rebase"], parent: null } };
}

const USUAL = listed([
  item(128, { title: "Fix the radius of chips" }),
  item(131, { title: "Nest remote branches", author: "ana", draft: true, state: "Waiting", head_oid: oid("c") }),
  item(119, { title: "Faster first paint", state: "Blocked", blocked_by: "Checks" }),
]);

const openDialog = vi.fn();
const bench: Workbench = { repoId: ID, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog };
const host = { bench, name: "repo" };

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

type Deferred = { resolve: (v: PrList_Serialize) => void; reject: (e: unknown) => void };
/** Makes `prList` hold each answer until resolved, in the order asked. */
function holdAnswers(): Deferred[] {
  const asked: Deferred[] = [];
  commands.prList.mockImplementation(() => new Promise((resolve, reject) => asked.push({ resolve, reject })));
  return asked;
}

function renderPanel(opts: { pulls?: boolean; onJump?: (oid: string) => void } = {}) {
  return render(<RefsPanel repoId={ID} onJump={opts.onJump ?? (() => {})} onAddRemote={() => {}} pulls={opts.pulls === false ? undefined : host} />);
}

const section = () => screen.getByRole("group", { name: /^Pull requests/ });
const line = (n: number) => within(section()).getByRole("button", { name: new RegExp(`^(ready|waiting|blocked) #${n} `) });
/** The section's heading: its fold button. */
const heading = () => screen.getAllByRole("button", { name: /^Pull requests/ }).find((b) => b.hasAttribute("aria-expanded"))!;
const prCalls = () =>
  Object.entries(commands)
    .filter(([name, fn]) => name.startsWith("pr") && fn.mock.calls.length > 0)
    .map(([name]) => name);

let clipboard: string[] = [];

beforeEach(() => {
  resetBindings();
  resetListsForTests();
  resetPullsForTests();
  resetOpsForTests();
  openDialog.mockClear();
  commands.refsList.mockResolvedValue(refsOf());
  commands.prList.mockResolvedValue(USUAL);
  clipboard = [];
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: (t: string) => (clipboard.push(t), Promise.resolve()) } });
});

afterEach(async () => {
  cleanup();
  await settle();
  clearNotices();
  resetAutoFetchForTests();
  vi.useRealTimers();
  closeConnect();
});

test("shown only for a repository on GitHub, and only where the panel is given what it acts with", async () => {
  commands.refsList.mockResolvedValue(refsOf("https://example.com/o/r.git"));
  renderPanel();
  await settle();
  expect(screen.queryByRole("group", { name: /^Pull requests/ })).toBeNull();
  cleanup();
  commands.refsList.mockResolvedValue(refsOf());
  renderPanel({ pulls: false });
  await settle();
  expect(screen.queryByRole("group", { name: /^Pull requests/ })).toBeNull();
  expect(commands.prList).not.toHaveBeenCalled();
});

test("the list follows the upstream's remote, not the active one", async () => {
  const refs = refsOf("https://example.com/o/r.git");
  refs.remote_names = ["origin", "up"];
  refs.remote_addresses = [...refs.remote_addresses!, { name: "up", address: "https://github.com/team/app.git", separate_push: false, holds_secret: false }];
  refs.remotes = [...refs.remotes, { name: "up/main", oid: oid("a") }];
  refs.locals = [{ ...refs.locals[0], upstream: "up/main", upstream_remote: "up" }];
  commands.refsList.mockResolvedValue(refs);
  renderPanel();
  await settle();
  expect(section()).toBeTruthy();
});

test("the core saying it is not on GitHub hides the section", async () => {
  commands.prList.mockResolvedValue("NotGithub");
  renderPanel();
  await settle();
  expect(screen.queryByRole("group", { name: /^Pull requests/ })).toBeNull();
});

test.each(["SignIn", "ConnectAgain"] as const)("%s: the one line that opens the Connect dialog", async (answer) => {
  commands.prList.mockResolvedValue(answer);
  renderPanel();
  await settle();
  const lines = within(section()).getAllByRole("button").filter((b) => !b.getAttribute("aria-expanded") && !b.getAttribute("aria-haspopup") && b.title !== "Create pull request…");
  expect(lines.map((b) => b.textContent)).toEqual([CONNECT_LINE]);
  fireEvent.click(lines[0]);
  // The one Connect dialog outside Settings: the profile button's and the notices'.
  expect(connectAsk()).not.toBeNull();
  expect(openDialog).not.toHaveBeenCalled();
});

test("a line: its state mark's spoken name, #N, the title on one line cut with an ellipsis, the author, draft; the tip HEAD into BASE", async () => {
  commands.prList.mockResolvedValue(
    listed([item(128, { title: "Fix the radius of chips" }), item(131, { title: "Nest\u202Eremote\nbranches", author: "ana", draft: true, state: "Waiting", base: null }), item(119, { state: "Blocked", blocked_by: "Review", author: null })]),
  );
  renderPanel();
  await settle();
  expect(heading().textContent).toContain("3");
  const a = line(128);
  expect(a.textContent).toBe("ready #128 Fix the radius of chips dino");
  expect(a.title).toBe("Fix the radius of chips\nfeature/x into main");
  const title = within(a).getByText("Fix the radius of chips");
  expect(title.className).toContain("truncate");
  const b = line(131);
  expect(b.textContent).toBe("waiting #131 Nest[U+202E]remote[U+000A]branches ana draft");
  expect(b.title).toBe("Nest[U+202E]remote[U+000A]branches\nfeature/x");
  expect(line(119).textContent).toBe("blocked #119 Title of 119");
  // The three marks are three shapes, not one shape in three colours.
  const shapes = [a, b, line(119)].map((l) => l.querySelector("svg")!.innerHTML);
  expect(new Set(shapes).size).toBe(3);
});

test("Mine is the default; All asks again; the filter is kept for the repository", async () => {
  renderPanel();
  await settle();
  expect(commands.prList.mock.calls).toEqual([[ID, "Mine"]]);
  const chooser = within(section()).getByRole("button", { name: "Pull requests shown: Mine" });
  expect(chooser.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(chooser);
  expect(chooser.getAttribute("aria-expanded")).toBe("true");
  // The one shown is marked.
  expect(screen.getAllByRole("menuitemradio").map((m) => [m.textContent, m.getAttribute("aria-checked")])).toEqual([
    ["Mine", "true"],
    ["All", "false"],
  ]);
  fireEvent.click(screen.getByRole("menuitemradio", { name: "All" }));
  await settle();
  expect(commands.prList.mock.calls).toEqual([[ID, "Mine"], [ID, "All"]]);
  cleanup();
  renderPanel();
  await settle();
  expect(within(section()).getByRole("button", { name: "Pull requests shown: All" })).toBeTruthy();
  // Shown again from memory: not asked again.
  expect(commands.prList).toHaveBeenCalledTimes(2);
});

test("a heading's name is one row: cut with an ellipsis, the whole name on the pointer", async () => {
  renderPanel();
  await settle();
  const ONE_ROW = ["overflow-hidden", "text-ellipsis", "whitespace-nowrap"];
  const name = within(heading()).getByText("Pull requests");
  expect(name.className.split(" ")).toEqual(expect.arrayContaining(ONE_ROW));
  expect(name.title).toBe("Pull requests");
  const local = screen.getAllByRole("button", { name: /^Local/ }).find((b) => b.hasAttribute("aria-expanded"))!;
  const localName = within(local).getByText("Local");
  expect(localName.className.split(" ")).toEqual(expect.arrayContaining(ONE_ROW));
  expect(localName.title).toBe("Local");
});

test("the filter chooser gives way in a narrow heading while its menu is closed, and stays while it is open", async () => {
  const NARROW = ["@max-[288px]:hidden", "@max-[288px]:group-hover:flex", "@max-[288px]:group-focus-within:flex"];
  renderPanel();
  await settle();
  const chooser = within(section()).getByRole("button", { name: "Pull requests shown: Mine" });
  const wrapper = () => chooser.parentElement!.className.split(" ");
  // The heading row is the size container and the group the hover and focus read.
  const row = heading().parentElement!.className.split(" ");
  expect(row).toEqual(expect.arrayContaining(["@container", "group"]));
  expect(wrapper()).toEqual(expect.arrayContaining(NARROW));
  fireEvent.click(chooser);
  expect(chooser.getAttribute("aria-expanded")).toBe("true");
  for (const c of NARROW) expect(wrapper()).not.toContain(c);
});

test("More on GitHub… is the last line when there are more, and opens the repository's list", async () => {
  commands.prList.mockResolvedValue(listed([item(1)], { more: true }));
  renderPanel();
  await settle();
  const more = within(section()).getByRole("button", { name: MORE_LINE });
  fireEvent.click(more);
  expect(commands.prOpenList).toHaveBeenCalledWith(ID);
  commands.prList.mockResolvedValue(listed([item(1)]));
  fireEvent.click(heading());
  fireEvent.click(heading());
  expect(within(section()).getByRole("button", { name: MORE_LINE })).toBeTruthy();
});

test("asked when first shown, after fetch, pull, push, auto fetch and sign-in, and from Refresh; never on a timer, never again for folding", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    startAutoFetch(() => {});
    renderPanel();
    await settle();
    expect(commands.prList).toHaveBeenCalledTimes(1);
    // Folding and opening the section asks nothing; time passing asks nothing.
    fireEvent.click(heading());
    fireEvent.click(heading());
    await act(async () => void vi.advanceTimersByTime(60 * 60 * 1000));
    expect(commands.prList).toHaveBeenCalledTimes(1);
    // An automatic fetch ended.
    await emit("fetchStatusChanged", { id: ID, status: { failing: false, last_fetched_ms: 1 } });
    await settle();
    expect(commands.prList).toHaveBeenCalledTimes(2);
    // A sign-in.
    act(() => refreshAllPulls());
    await settle();
    expect(commands.prList).toHaveBeenCalledTimes(3);
    // Refresh on the heading's menu.
    fireEvent.contextMenu(heading());
    fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
    await settle();
    expect(commands.prList).toHaveBeenCalledTimes(4);
  } finally {
    vi.useRealTimers();
  }
});

test("a fetch, pull or push run by the person asks again when it ends", async () => {
  const { fetchRepo, pullRepo, pushRepo } = await import("../remotes/ops");
  renderPanel();
  await settle();
  for (const [i, run] of [() => fetchRepo(ID, "repo"), () => pullRepo(ID, "repo"), () => pushRepo(ID, "repo", null, null, null)].entries()) {
    await act(async () => void (await run()));
    await settle();
    expect(commands.prList).toHaveBeenCalledTimes(2 + i);
  }
});

test("the status that echoes a fetch the person ran asks nothing more; an automatic fetch's still asks (B248)", async () => {
  const { fetchRepo } = await import("../remotes/ops");
  startAutoFetch(() => {});
  renderPanel();
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(1);
  await act(async () => void (await fetchRepo(ID, "repo")));
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(2);
  // The core's status for that fetch, arriving after its end: one request in all, not two.
  await emit("fetchStatusChanged", { id: ID, status: { failing: false, last_fetched_ms: 2 }, by_hand: true });
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(2);
  await emit("fetchStatusChanged", { id: ID, status: { failing: false, last_fetched_ms: 3 } });
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(3);
});

test("nothing is asked before the section is ever shown, nor for another repository's signals", async () => {
  commands.refsList.mockResolvedValue(refsOf("https://example.com/o/r.git"));
  startAutoFetch(() => {});
  renderPanel();
  await settle();
  await emit("fetchStatusChanged", { id: ID, status: { failing: false } });
  act(() => refreshAllPulls());
  await settle();
  expect(commands.prList).not.toHaveBeenCalled();
});

test("an older answer never replaces a newer one (both orders)", async () => {
  const asked = holdAnswers();
  renderPanel();
  await settle();
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  await settle();
  expect(asked).toHaveLength(2);
  // The newer first, then the older.
  await act(async () => asked[1].resolve(listed([item(2)])));
  await act(async () => asked[0].resolve(listed([item(1)])));
  expect(within(section()).queryByRole("button", { name: /^ready #1 / })).toBeNull();
  expect(line(2)).toBeTruthy();
  // The older first, then the newer.
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  await settle();
  await act(async () => asked[2].resolve(listed([item(3)])));
  expect(line(2)).toBeTruthy();
  await act(async () => asked[3].resolve(listed([item(4)])));
  expect(line(4)).toBeTruthy();
});

test("an answer for the other filter, or for a remote no longer the list's, is dropped; Dropped keeps what is shown", async () => {
  const asked = holdAnswers();
  renderPanel();
  await settle();
  await act(async () => asked[0].resolve(listed([item(1)])));
  // Mine asked again, then All chosen before it answers.
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  fireEvent.click(within(section()).getByRole("button", { name: "Pull requests shown: Mine" }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "All" }));
  await settle();
  await act(async () => asked[1].resolve(listed([item(9)])));
  expect(heldList(ID).shown.kind).toBe("unknown");
  await act(async () => asked[2].resolve("Dropped"));
  expect(heldList(ID).shown.kind).toBe("unknown");
  // The remote's address changes while a request runs: its answer is not taken, the list is asked again.
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  await settle();
  commands.refsList.mockResolvedValue(refsOf("git@github.com:o/other.git"));
  cleanup();
  renderPanel();
  await settle();
  await act(async () => asked[3].resolve(listed([item(7)])));
  expect(heldList(ID).shown.kind).toBe("unknown");
  expect(asked).toHaveLength(5);
  await act(async () => asked[4].resolve(listed([item(8)])));
  expect(line(8)).toBeTruthy();
});

test("a failed request keeps the list shown and is reported with the core's sentence", async () => {
  renderPanel();
  await settle();
  commands.prList.mockRejectedValue({ kind: "Io", message: "Could not reach GitHub. Try again.", detail: null });
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  await settle();
  expect(line(128)).toBeTruthy();
  expect(notifications().map((n) => n.message)).toEqual(["Could not reach GitHub. Try again."]);
});

test("a failure is reported for the first show and a filter change; refreshes nobody asked for fail quietly", async () => {
  const failing = { kind: "Io", message: "Could not reach GitHub. Try again.", detail: null };
  const { fetchRepo } = await import("../remotes/ops");
  startAutoFetch(() => {});
  commands.prList.mockRejectedValue(failing);
  renderPanel();
  await settle();
  // The first show was asked for by showing the section.
  expect(notifications().map((n) => n.message)).toEqual([failing.message]);
  clearNotices();
  // After the person's fetch (whose own failure is its own notice), an automatic fetch,
  // a sign-in: no notice of the list's.
  await act(async () => void (await fetchRepo(ID, "repo")));
  await emit("fetchStatusChanged", { id: ID, status: { failing: true, last_fetched_ms: 1 } });
  act(() => refreshAllPulls());
  await settle();
  expect(commands.prList.mock.calls.length).toBeGreaterThanOrEqual(4);
  expect(notifications()).toEqual([]);
  // A filter change was asked for.
  fireEvent.click(within(section()).getByRole("button", { name: /Mine/ }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "All" }));
  await settle();
  expect(notifications().map((n) => n.message)).toEqual([failing.message]);
});

test("a click selects the head commit through the panel's jump; a double-click checks it out", async () => {
  const onJump = vi.fn();
  renderPanel({ onJump });
  await settle();
  fireEvent.click(line(131));
  expect(onJump).toHaveBeenCalledWith(oid("c"));
  fireEvent.doubleClick(line(128));
  await settle();
  expect(commands.prCheckout).toHaveBeenCalledTimes(1);
  expect(commands.prCheckout.mock.calls[0].slice(0, 2)).toEqual([ID, 128]);
});

test("the menu: Check out, Open on GitHub, Merge…, Copy number; building it calls nothing", async () => {
  renderPanel();
  await settle();
  const before = prCalls();
  const open = () => fireEvent.click(within(section()).getByRole("button", { name: "Actions for #128" }));
  open();
  expect(screen.getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Check out", "Open on GitHub", "Merge…", "Copy number"]);
  fireEvent.contextMenu(heading());
  fireEvent.click(within(section()).getByRole("button", { name: "Pull requests shown: Mine" }));
  expect(prCalls()).toEqual(before);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  open();
  fireEvent.click(screen.getByRole("menuitem", { name: "Check out" }));
  await settle();
  expect(commands.prCheckout.mock.calls[0].slice(0, 2)).toEqual([ID, 128]);
  open();
  fireEvent.click(screen.getByRole("menuitem", { name: "Open on GitHub" }));
  expect(commands.prOpen).toHaveBeenCalledWith(ID, 128);
  open();
  fireEvent.click(screen.getByRole("menuitem", { name: "Copy number" }));
  await settle();
  expect(clipboard).toEqual(["#128"]);
});

/** Opens #N's merge dialog from its menu (the dialog is loaded when first opened). */
async function openMerge(n: number) {
  fireEvent.click(within(section()).getByRole("button", { name: `Actions for #${n}` }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Merge…" }));
  return screen.findByRole("dialog", { name: new RegExp(`^Merge #${n}`) });
}

test("Merge…: the design's sentence, the title, only allowed methods with the first chosen, Merge #N; a notice with Fetch after", async () => {
  commands.prList.mockResolvedValue(listed([item(128, { title: "Fix the radius of chips" })], { methods: ["Squash", "Rebase"] }));
  renderPanel();
  await settle();
  const dialog = await openMerge(128);
  expect(within(dialog).getByRole("heading").textContent).toBe("Merge #128 into main on GitHub?");
  expect(within(dialog).getByText("Fix the radius of chips")).toBeTruthy();
  const radios = within(dialog).getAllByRole("radio") as HTMLInputElement[];
  expect(radios.map((r) => r.labels![0].textContent)).toEqual(["Squash and merge", "Rebase and merge"]);
  expect(radios.map((r) => r.checked)).toEqual([true, false]);
  // Like every dialog that cannot be undone, it opens on Cancel.
  expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Cancel" }));
  fireEvent.click(radios[1]);
  commands.prList.mockClear();
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Merge #128" }));
  await settle();
  expect(commands.prMerge).toHaveBeenCalledTimes(1);
  expect(commands.prMerge.mock.calls[0].slice(0, 4)).toEqual([ID, 128, "Rebase", oid("b")]);
  expect(screen.queryByRole("dialog")).toBeNull();
  // Asked again after the merge.
  expect(commands.prList).toHaveBeenCalledTimes(1);
  const [n] = notifications();
  expect(n.message).toBe("Merged #128 into main on GitHub.");
  expect(n.message).not.toContain("radius");
  expect(n.action?.label).toBe("Fetch");
  await act(async () => n.action!.run(() => {}));
  await settle();
  expect(commands.fetchAll).toHaveBeenCalledTimes(1);
  expect(commands.fetchAll.mock.calls[0][0]).toBe(ID);
});

test("Enter never merges, a press before the dialog is armed sends nothing, Escape cancels", async () => {
  renderPanel();
  await settle();
  let dialog = await openMerge(128);
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  dialog = await openMerge(128);
  // From Cancel, where the focus starts, and from the chosen method.
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  const radio = within(dialog).getAllByRole("radio")[0];
  radio.focus();
  fireEvent.keyDown(radio, { key: "Enter" });
  // A press that lands as the dialog opens (a held key, a double click) does not count.
  fireEvent.click(within(dialog).getByRole("button", { name: "Merge #128" }));
  await settle();
  expect(commands.prMerge).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog")).toBeTruthy();
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Merge #128" }));
  await settle();
  expect(commands.prMerge).toHaveBeenCalledTimes(1);
});

test.each([
  ["a draft", item(5, { draft: true }), DRAFT_REASON],
  ["one whose checks failed", item(5, { state: "Blocked", blocked_by: "Checks" }), CHECKS_FAILED],
  ["one with changes requested", item(5, { state: "Blocked", blocked_by: "Review" }), CHANGES_REQUESTED],
  ["a blocked draft (the draft wins)", item(5, { draft: true, state: "Blocked", blocked_by: "Checks" }), DRAFT_REASON],
])("Merge…: %s has the button disabled with exactly its reason, and Enter sends nothing", async (_what, it, reason) => {
  commands.prList.mockResolvedValue(listed([it]));
  renderPanel();
  await settle();
  const dialog = await openMerge(5);
  const button = within(dialog).getByRole("button", { name: "Merge #5" }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect(within(dialog).getByText(reason)).toBeTruthy();
  // Said with the button.
  expect(document.getElementById(button.getAttribute("aria-describedby")!)!.textContent).toBe(reason);
  for (const other of [DRAFT_REASON, CHECKS_FAILED, CHANGES_REQUESTED].filter((r) => r !== reason)) expect(dialog.textContent).not.toContain(other);
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await settle();
  expect(commands.prMerge).not.toHaveBeenCalled();
});

test("Merge…: with no merge method allowed, the button is disabled and says why", async () => {
  commands.prList.mockResolvedValue(listed([item(5)], { methods: [] }));
  renderPanel();
  await settle();
  const dialog = await openMerge(5);
  const button = within(dialog).getByRole("button", { name: "Merge #5" }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect(within(dialog).getByText(NO_METHOD)).toBeTruthy();
  expect(NO_METHOD).toBe("The repository on GitHub allows no merge method.");
  expect(document.getElementById(button.getAttribute("aria-describedby")!)!.textContent).toBe(NO_METHOD);
});

test.each([
  "#128 changed on GitHub. Refresh and look again.",
  "GitHub did not allow this merge.",
])("Merge refused: %s, as the core says it; no Fetch notice; the list asked again", async (sentence) => {
  renderPanel();
  await settle();
  await openMerge(128);
  commands.prMerge.mockRejectedValue({ kind: sentence.startsWith("#") ? "PullChanged" : "Io", message: sentence, detail: null });
  commands.prList.mockClear();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Merge #128" }));
  await settle();
  expect(notifications().map((n) => [n.message, n.action])).toEqual([[sentence, null]]);
  expect(commands.prList).toHaveBeenCalledTimes(1);
});

test("the + on the heading opens the create pull request entry", async () => {
  commands.prEntry.mockResolvedValue("SignIn");
  renderPanel();
  await settle();
  fireEvent.click(within(section()).getByRole("button", { name: "Create pull request…" }));
  await settle();
  expect(commands.prEntry).toHaveBeenCalledWith(ID);
});

test("100 pull requests are lines of the panel's one list: one height each, only those in view in the document", async () => {
  commands.prList.mockResolvedValue(listed(Array.from({ length: 100 }, (_, i) => item(1000 - i))));
  const { container } = renderPanel();
  await settle();
  const nav = screen.getByRole("navigation", { name: "References" });
  const list = nav.firstElementChild as HTMLElement;
  // LOCAL (heading, main), REMOTE (heading, origin, main), PULL REQUESTS (heading, 100), TAGS, STASHES, WORKTREES headings.
  expect(list.style.height).toBe(`${(2 + 3 + 101 + 3) * 26}px`);
  const shown = within(section()).getAllByRole("button", { name: /^ready #\d+ / });
  expect(shown.length).toBeGreaterThan(10);
  expect(shown.length).toBeLessThan(90);
  // The fifth pull request's line sits right after the heading, the lines before and REMOTE's.
  const fifth = line(996).closest("[style]") as HTMLElement;
  expect(fifth.style.top).toBe(`${(5 + 1 + 4) * 26}px`);
  // TAGS, STASHES and WORKTREES come after the hundred lines: out of view, not in the document.
  expect([...container.querySelectorAll("nav [role=group]")].map((g) => g.getAttribute("aria-label"))).toEqual(["Local (1)", "Remote (1)", "Pull requests (100)"]);
});

test("a title never reaches a notification or a live region", async () => {
  commands.prList.mockResolvedValue(listed([item(128, { title: "Secret plan" })]));
  renderPanel();
  await settle();
  await openMerge(128);
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Merge #128" }));
  await settle();
  expect(commands.prMerge).toHaveBeenCalledTimes(1);
  for (const n of notifications()) expect(n.message).not.toContain("Secret plan");
  for (const live of document.querySelectorAll("[aria-live]")) expect(live.textContent).not.toContain("Secret plan");
});

// ---- Review Focus 5: answers that arrive too late ----

test("an answer that arrives after the account changed is dropped; the one asked since is shown", async () => {
  const asked = holdAnswers();
  renderPanel();
  await settle();
  // Signed in as another account while the first request runs.
  act(() => refreshAllPulls());
  await settle();
  expect(asked).toHaveLength(2);
  await act(async () => asked[0].resolve(listed([item(1)])));
  expect(heldList(ID).shown.kind).toBe("unknown");
  await act(async () => asked[1].resolve("SignIn"));
  expect(within(section()).getByRole("button", { name: CONNECT_LINE })).toBeTruthy();
});

test("an answer that arrives after the tab closed is dropped, and its failure is not reported", async () => {
  const asked = holdAnswers();
  renderPanel();
  await settle();
  fireEvent.contextMenu(heading());
  fireEvent.click(screen.getByRole("menuitem", { name: "Refresh" }));
  await settle();
  cleanup();
  act(() => dropPulls(ID));
  await act(async () => asked[0].resolve(listed([item(1)])));
  await act(async () => asked[1].reject({ kind: "Io", message: "Could not reach GitHub. Try again.", detail: null }));
  expect(heldList(ID).shown.kind).toBe("unknown");
  expect(notifications()).toEqual([]);
});

test("an answer for another repository never shows in this one's section", async () => {
  const asked = holdAnswers();
  const view = renderPanel();
  await settle();
  // The panel now shows repository 3; repository 2's answer comes after.
  view.rerender(<RefsPanel repoId={3} onJump={() => {}} onAddRemote={() => {}} pulls={{ ...host, bench: { ...bench, repoId: 3 } }} />);
  await settle();
  expect(asked).toHaveLength(2);
  expect(commands.prList.mock.calls).toEqual([[ID, "Mine"], [3, "Mine"]]);
  await act(async () => asked[1].resolve(listed([item(3)])));
  await act(async () => asked[0].resolve(listed([item(2)])));
  expect(line(3)).toBeTruthy();
  expect(within(section()).queryByRole("button", { name: /^ready #2 / })).toBeNull();
  expect(heldList(ID).shown.kind).toBe("listed");
});

test("Fetch (every remote) asks once when it ends, however many remotes it fetched", async () => {
  const { fetchRepo } = await import("../remotes/ops");
  startAutoFetch(() => {});
  renderPanel();
  await settle();
  let finish = () => {};
  commands.fetchAll.mockImplementation(() => new Promise((r) => (finish = () => r(null))));
  let ran: Promise<unknown> = Promise.resolve();
  act(() => void (ran = fetchRepo(ID, "repo")));
  await settle();
  // The core's status of the run, told before it ends: not a second refresh.
  await emit("fetchStatusChanged", { id: ID, status: { failing: false, last_fetched_ms: 1 } });
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(1);
  await act(async () => {
    finish();
    await ran;
  });
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(2);
});
