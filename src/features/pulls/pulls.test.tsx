/**
 * The pull request chips after the branch's name, the store that keeps them true, and
 * every sentence of the pull requests design in `pullText.ts`.
 */
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, onTestFinished, test, vi } from "vitest";
import type { OpenPull_Serialize, PrRefresh_Serialize, Refs_Serialize } from "../../ipc/bindings";

type Answer = { resolve: (p: PrRefresh_Serialize) => void; reject: (e: unknown) => void };
const answers = vi.hoisted(() => ({ list: [] as Answer[] }));
const commands = vi.hoisted(() => ({
  prRefresh: vi.fn(
    (_id: number) =>
      new Promise<PrRefresh_Serialize>((resolve, reject) => {
        answers.list.push({ resolve, reject });
      }),
  ),
  prOpen: vi.fn((_id: number, _n: number): Promise<null> => Promise.resolve(null)),
  fetch: vi.fn((_id: number, _op: string) => Promise.resolve(null)),
  pull: vi.fn((_id: number, _op: string) => Promise.resolve(null)),
  push: vi.fn((_id: number, _b: string | null, _f: unknown, _op: string) => Promise.resolve(null)),
  status: vi.fn(() => new Promise(() => {})),
  stepsList: vi.fn(() => new Promise(() => {})),
  refsList: vi.fn(() => new Promise(() => {})),
  opCancel: vi.fn(() => new Promise(() => {})),
  fetchStatus: vi.fn(() => new Promise(() => {})),
  windowVisible: vi.fn(() => Promise.resolve(null)),
  githubConnectStart: vi.fn(() => Promise.resolve(7)),
  githubConnectStatus: vi.fn(() => Promise.resolve("Connected")),
  githubConnectCancel: vi.fn(() => Promise.resolve(null)),
  githubStatus: vi.fn(() => Promise.resolve(github(true))),
  githubDisconnect: vi.fn(() => Promise.resolve(github(false))),
  githubGenerateKey: vi.fn((): Promise<unknown> => Promise.reject({ kind: "Io", message: "Sign in to GitHub again.", detail: null })),
}));
/** The GitHub section's status, connected or not. */
const github = vi.hoisted(() => (connected: boolean) => ({
  set_up: true,
  connected,
  login: connected ? "octocat" : null,
  key_fingerprint: null,
  notice: null,
  can_list: connected,
}));
type Listener = (e: { payload: unknown }) => void;
const fetched = vi.hoisted(() => ({ list: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  const fetchStatusChanged = {
    listen: (cb: Listener) => {
      fetched.list.push(cb);
      return Promise.resolve(() => {});
    },
  };
  return {
    commands,
    events: {
      stepsChanged: quiet,
      repoChanged: quiet,
      repoGone: quiet,
      opProgress: quiet,
      clonePasswordIgnored: quiet,
      fetchStatusChanged,
      autoFetchFailed: quiet,
    },
  };
});

import { ConnectDialog } from "../github/ConnectDialog";
import { GithubSection } from "../github/GithubSection";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import type { Workbench } from "../refs/actions";
import { resetAutoFetchForTests, startAutoFetch } from "../remotes/autoFetch";
import { fetchRepo, pullRepo, pushRepo, resetOpsForTests } from "../remotes/ops";
import { Toolbar } from "../remotes/Toolbar";
import { PullChips } from "./PullChips";
import { keepList, keptList, listsAge, type KeptList } from "./lists";
import * as text from "./pullText";
import { accountStanding, dropPulls, pullsKey, refreshAllPulls, refreshPulls, resetPullsForTests, setPulls } from "./store";

type Shape = { branch?: string | null; remote?: string | null; address?: string; tags?: string[]; ahead?: number; upstream?: string };

function refsOf({ branch = "main", remote = "origin", address = "git@github.com:o/r.git", tags = [], ahead = 0, upstream }: Shape = {}): Refs_Serialize {
  return {
    head: branch === null ? { Detached: "b".repeat(40) } : { Branch: branch },
    locals:
      branch === null
        ? []
        : [{ name: branch, oid: "a".repeat(40), upstream: upstream ?? `origin/${branch}`, upstream_configured: true, upstream_remote: "origin", upstream_branch: branch, ahead, behind: 0, is_head: true, worktree: null }],
    remotes: [],
    tags: tags.map((name) => ({ name, oid: "c".repeat(40) })),
    stashes: [],
    remote_names: remote === null ? [] : [remote, "upstream"].sort(),
    active_remote: remote,
    unborn_upstream: null,
    worktrees: [],
    remote_addresses:
      remote === null
        ? []
        : [
            { name: remote, address, separate_push: false, holds_secret: false },
            { name: "upstream", address: "https://github.com/x/y", separate_push: false, holds_secret: false },
          ],
  };
}

const pr = (number: number, draft = false, base: string | null = null): OpenPull_Serialize => ({ number, draft, base });

/** Lets promises settle. */
const flush = () => act(async () => {});

/**
 * Answers the oldest request still waiting, or the `at`th: for the branch and remote of
 * `shape` (`main` on `origin` by default), as `over` says otherwise.
 */
async function answer(pulls: OpenPull_Serialize[], at = 0, shape: Shape = {}, over: Partial<PrRefresh_Serialize> = {}) {
  const [a] = answers.list.splice(at, 1);
  if (!a) throw new Error("no request is waiting");
  const branch = shape.branch === undefined ? "main" : shape.branch;
  const remote = shape.remote === undefined ? "origin" : shape.remote;
  await act(async () => a.resolve({ account: "Ready", branch, remote, open: pulls, ...over }));
}

async function fail() {
  const a = answers.list.shift();
  if (!a) throw new Error("no request is waiting");
  await act(async () => a.reject({ kind: "Internal", message: "Could not reach GitHub.", detail: null }));
}

async function show(refs: Refs_Serialize | null) {
  const r = render(<PullChips repoId={1} refs={refs} />);
  await flush();
  return r;
}

const chipNames = () => screen.queryAllByRole("button").map((b) => b.textContent);

beforeEach(() => {
  answers.list = [];
  fetched.list = [];
  vi.clearAllMocks();
});

afterEach(() => {
  cleanup();
  resetPullsForTests();
  resetOpsForTests();
  resetAutoFetchForTests();
  clearNotices();
});

// ---- The words ----

test("pullText holds every sentence of the design, verbatim", () => {
  // Entries and reasons.
  expect(text.CREATE_ENTRY).toBe("Create pull request…");
  expect(text.createFromInto("main", "develop")).toBe("Create pull request from main into develop…");
  expect(text.SIGN_IN_ENTRY).toBe("Sign in to GitHub to create pull requests…");
  expect(text.CONNECT_AGAIN_ENTRY).toBe("Connect GitHub again to create pull requests…");
  expect(text.CHECK_OUT_FIRST).toBe("Check out a branch first.");
  expect(text.NOT_GITHUB).toBe("This branch's remote is not a GitHub repository.");
  // The dialog.
  expect(text.DIALOG_TITLE).toBe("Create pull request");
  expect([text.FROM, text.INTO, text.TITLE, text.DESCRIPTION, text.REVIEWERS, text.ASSIGNEES, text.LABELS, text.DRAFT]).toEqual([
    "From",
    "Into",
    "Title",
    "Description",
    "Reviewers",
    "Assignees",
    "Labels",
    "Draft",
  ]);
  expect([text.ADD_REVIEWERS, text.ADD_ASSIGNEES, text.ADD_LABELS]).toEqual(["Add reviewers…", "Add assignees…", "Add labels…"]);
  expect(text.asOn("feature", "origin")).toBe("as feature on origin");
  expect(text.LOADING).toBe("Loading…");
  expect([text.COULD_NOT_LOAD_REVIEWERS, text.COULD_NOT_LOAD_ASSIGNEES, text.COULD_NOT_LOAD_LABELS]).toEqual([
    "Could not load the reviewers.",
    "Could not load the assignees.",
    "Could not load the labels.",
  ]);
  expect(text.TRY_AGAIN).toBe("Try again");
  expect(text.SHOWING_FIRST).toBe("Showing the first 1,000.");
  expect(text.notOnRemote("origin")).toBe("This branch is not on origin yet. It is pushed first.");
  expect(text.aheadOf(2, "origin", "main")).toBe("This branch is 2 commits ahead of origin/main. They are pushed first.");
  expect(text.aheadOf(1, "origin", "main")).toBe("This branch is 1 commit ahead of origin/main. It is pushed first.");
  expect(text.diverged("origin", "main")).toBe("This branch and origin/main have diverged. Pull or push it yourself first.");
  expect([text.CANCEL, text.CREATE, text.PUSH_AND_CREATE, text.PUSHING, text.CREATING]).toEqual([
    "Cancel",
    "Create pull request",
    "Push and create pull request",
    "Pushing…",
    "Creating…",
  ]);
  // After.
  expect(text.created(12)).toBe("Pull request #12 created.");
  expect(text.createdButAssigneesAndLabels(12)).toBe("Pull request #12 was created, but its assignees and labels could not be set.");
  expect(text.createdButReviewers(12)).toBe("Pull request #12 was created, but its reviewers could not be requested.");
  expect(text.createdButAll(12)).toBe("Pull request #12 was created, but its reviewers, assignees and labels could not be set.");
  expect(text.openButUnreadable(12)).toBe("Pull request #12 is open, but GitHub's answer could not be read. Check it on GitHub.");
  expect(text.OPEN_ON_GITHUB).toBe("Open on GitHub");
  expect(text.CHANGED).toBe("The branch or the remote changed. Open the dialog again.");
  // Failures (Part 4).
  expect(text.alreadyOpen("main", "develop")).toBe("A pull request from main into develop is already open.");
  expect(text.noCommits("main", "develop")).toBe("main has no commits that develop lacks.");
  expect(text.NO_DRAFTS).toBe("This repository does not take draft pull requests. Untick Draft and try again.");
  expect(text.targetNotOnGithub("develop")).toBe("develop is not a branch on GitHub. Fetch, then choose again.");
  expect(text.branchNotOnGithub("main")).toBe("main is not on GitHub. Push it, then try again.");
  expect(text.REFUSED).toBe("GitHub refused the pull request.");
  expect(text.SIGN_IN_AGAIN).toBe("Sign in to GitHub again.");
  expect(text.NOT_ALLOWED).toBe("GitHub did not allow this. The repository's organization may need to approve GitPerseus, or your account may not have access.");
  expect(text.RATE_LIMITED).toBe("GitHub's request limit is reached. Try again later.");
  expect(text.UNREACHABLE).toBe("Could not reach GitHub. Try again.");
  // The chip and the log.
  expect(text.chip(12, false)).toBe("#12");
  expect(text.chip(12, true)).toBe("#12 draft");
  expect(text.more(2)).toBe("+2");
  expect(text.openTip(12)).toBe("Open pull request #12 on GitHub");
  expect(text.into("develop")).toBe("into develop");
  expect(text.logLine("main", "develop")).toBe("Create pull request main into develop");
  expect(text.logOutput(12)).toBe("#12");
});

test("a name from the repository is put in a sentence on one line", () => {
  expect(text.into("a\nb")).toBe("into a[U+000A]b");
  expect(text.alreadyOpen("x\u202Ey", "z")).toBe("A pull request from x[U+202E]y into z is already open.");
});

// ---- The chip ----

test("chips go lowest number first, a draft says so, and past three a +N that is not a button", async () => {
  await show(refsOf());
  await answer([pr(30), pr(15, true), pr(12), pr(20)]);
  expect(chipNames()).toEqual(["#12", "#15 draft", "#20"]);
  const more = screen.getByText("+1");
  expect(more.closest("button")).toBeNull();
  expect(more.closest("[tabindex]")).toBeNull();
  expect(screen.getByText("1 more pull request")).toBeTruthy();
});

test("a chip's name is Open pull request #N on GitHub; its tip adds the base on a second line when known", async () => {
  await show(refsOf());
  await answer([pr(12, false, "develop"), pr(13)]);
  const chip = screen.getByRole("button", { name: "Open pull request #12 on GitHub" });
  expect(chip.getAttribute("title")).toBe("Open pull request #12 on GitHub\ninto develop");
  expect(screen.getByRole("button", { name: "Open pull request #13 on GitHub" }).getAttribute("title")).toBe("Open pull request #13 on GitHub");
});

test("click, Enter and Space each open the pull request once", async () => {
  const user = userEvent.setup();
  await show(refsOf());
  await answer([pr(12)]);
  const chip = screen.getByRole("button", { name: "Open pull request #12 on GitHub" });
  await user.click(chip);
  expect(commands.prOpen).toHaveBeenCalledTimes(1);
  expect(commands.prOpen).toHaveBeenLastCalledWith(1, 12);
  commands.prOpen.mockClear();
  chip.focus();
  await user.keyboard("{Enter}");
  expect(commands.prOpen).toHaveBeenCalledTimes(1);
  expect(commands.prOpen).toHaveBeenLastCalledWith(1, 12);
  commands.prOpen.mockClear();
  await user.keyboard(" ");
  expect(commands.prOpen).toHaveBeenCalledTimes(1);
  expect(commands.prOpen).toHaveBeenLastCalledWith(1, 12);
});

test("a refused open is reported as a failed action", async () => {
  commands.prOpen.mockImplementationOnce(() => Promise.reject({ kind: "NotFound", message: "That pull request is not open here.", detail: null }));
  await show(refsOf());
  await answer([pr(12)]);
  await act(async () => screen.getByRole("button", { name: "Open pull request #12 on GitHub" }).click());
  expect(notifications().map((n) => n.message)).toEqual(["That pull request is not open here."]);
});

test("the chips stand straight after the branch's name in the top bar", async () => {
  const refs = refsOf();
  const bench: Workbench = { repoId: 1, refs: () => refs, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: () => {} };
  render(<Toolbar bench={bench} refs={refs} name="perseus" head={refs.head} />);
  await flush();
  await answer([pr(12)]);
  const name = screen.getByText("main");
  const chip = screen.getByRole("button", { name: "Open pull request #12 on GitHub" });
  expect(name.nextElementSibling?.contains(chip)).toBe(true);
});

// ---- When GitHub is asked ----

test("the tab first shown asks once; shown again with the same branch, it does not ask", async () => {
  const r = await show(refsOf());
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
  expect(commands.prRefresh).toHaveBeenLastCalledWith(1);
  await answer([pr(12)]);
  r.unmount();
  await show(refsOf());
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
  expect(chipNames()).toEqual(["#12"]);
});

test("references not read yet ask nothing", async () => {
  await show(null);
  expect(commands.prRefresh).not.toHaveBeenCalled();
});

test("a new branch, a new active remote and a new address each ask once; an unrelated change asks nothing", async () => {
  const r = await show(refsOf());
  await answer([pr(12)]);
  const step = async (shape: Shape, calls: number) => {
    r.rerender(<PullChips repoId={1} refs={refsOf(shape)} />);
    await flush();
    expect(commands.prRefresh).toHaveBeenCalledTimes(calls);
    if (answers.list.length > 0) await answer([], 0, shape);
  };
  await step({ tags: ["v1"], ahead: 3 }, 1);
  await step({ branch: "feature" }, 2);
  await step({ branch: "feature", remote: "upstream", address: "https://github.com/x/y" }, 3);
  await step({ branch: "feature", remote: "upstream", address: "https://github.com/x/z" }, 4);
  await step({ branch: "feature", remote: "upstream", address: "https://github.com/x/z", tags: ["v2"] }, 4);
});

test("a fetch, a pull and a push each ask once when they end", async () => {
  await show(refsOf());
  await answer([]);
  await act(async () => void (await fetchRepo(1, "perseus")));
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  await answer([]);
  await act(async () => void (await pullRepo(1, "perseus")));
  expect(commands.prRefresh).toHaveBeenCalledTimes(3);
  await answer([]);
  await act(async () => void (await pushRepo(1, "perseus", null, null, null)));
  expect(commands.prRefresh).toHaveBeenCalledTimes(4);
});

test("a fetch by hand that tells its new status asks once, not twice", async () => {
  startAutoFetch(() => {});
  await show(refsOf());
  await answer([]);
  // Answered at once, so a second request would not be held back by the first.
  const waiting = commands.prRefresh.getMockImplementation()!;
  commands.prRefresh.mockImplementation(() => Promise.resolve({ account: "Ready", branch: "main", remote: "origin", open: [] }));
  onTestFinished(() => void commands.prRefresh.mockImplementation(waiting));
  commands.fetch.mockImplementationOnce(async () => {
    // The core tells the fetch's status before the command answers.
    for (const l of fetched.list) l({ payload: { id: 1, status: { failing: false, last_fetched_ms: 5 } } });
    // Long enough for a request started by that status to have ended.
    await new Promise((r) => setTimeout(r, 0));
    return null;
  });
  await act(async () => void (await fetchRepo(1, "perseus")));
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
});

test("an automatic fetch of the repository asks once when it ends; another repository's asks nothing here", async () => {
  startAutoFetch(() => {});
  await show(refsOf());
  await answer([]);
  await act(async () => {
    for (const l of fetched.list) l({ payload: { id: 2, status: { failing: false, last_fetched_ms: 5 } } });
  });
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
  await act(async () => {
    for (const l of fetched.list) l({ payload: { id: 1, status: { failing: false, last_fetched_ms: 5 } } });
  });
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
});

test("an account signing in asks once", async () => {
  await show(refsOf());
  await answer([]);
  render(<ConnectDialog onConnected={() => {}} onClose={() => {}} />);
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
});

test("a pull request created shows at once through setPulls", async () => {
  await show(refsOf());
  await answer([]);
  act(() => setPulls(1, [pr(40)]));
  expect(chipNames()).toEqual(["#40"]);
});

test("a detached HEAD clears the chips and asks nothing", async () => {
  const r = await show(refsOf());
  await answer([pr(12)]);
  r.rerender(<PullChips repoId={1} refs={refsOf({ branch: null })} />);
  await flush();
  expect(chipNames()).toEqual([]);
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
});

test("with no active remote there is no key, and nothing is asked", async () => {
  expect(pullsKey(refsOf({ remote: null }))).toBeNull();
  await show(refsOf({ remote: null }));
  expect(commands.prRefresh).not.toHaveBeenCalled();
  expect(chipNames()).toEqual([]);
});

test("disconnecting the account clears the chips at once", async () => {
  await show(refsOf());
  await answer([pr(12)]);
  expect(chipNames()).toEqual(["#12"]);
  render(<GithubSection top />);
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
  await act(async () => screen.getByRole("button", { name: "Disconnect" }).click());
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  // The core answers empty once no account is signed in.
  await answer([]);
  expect(screen.queryByRole("list", { name: "Pull requests" })).toBeNull();
});

test("a sign-out with no repository holding a key leaves the account known as signed out (B164)", async () => {
  render(<GithubSection top />);
  await flush();
  await act(async () => screen.getByRole("button", { name: "Disconnect" }).click());
  await flush();
  // Nothing was asked of GitHub, and the entry reads the signed-out state at once.
  expect(commands.prRefresh).not.toHaveBeenCalled();
  expect(accountStanding()).toBe("SignIn");
});

test("a sign-in seen dropped after a failed GitHub action asks again", async () => {
  await show(refsOf());
  await answer([pr(12)]);
  expect(chipNames()).toEqual(["#12"]);
  render(<GithubSection top />);
  await flush();
  // The failure's re-read finds the sign-in gone.
  commands.githubStatus.mockResolvedValueOnce(github(false));
  await act(async () => screen.getByRole("button", { name: "Generate an SSH key and add it to GitHub" }).click());
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  await answer([]);
  expect(screen.queryByRole("list", { name: "Pull requests" })).toBeNull();
});

// ---- Requests in flight ----

test("two refreshes while one is in flight make one request", async () => {
  await show(refsOf());
  act(() => {
    refreshPulls(1);
    refreshPulls(1);
  });
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
});

test("refreshes asked for while one is in flight for the same key run once more when it ends, only once", async () => {
  await show(refsOf());
  act(() => {
    refreshPulls(1);
    refreshPulls(1);
    refreshPulls(1);
  });
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
  // A push that ends while the request runs is not lost.
  await act(async () => void (await pushRepo(1, "perseus", null, null, null)));
  expect(commands.prRefresh).toHaveBeenCalledTimes(1);
  await answer([pr(12)]);
  expect(chipNames()).toEqual(["#12"]);
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  await answer([pr(12), pr(13)]);
  expect(chipNames()).toEqual(["#12", "#13"]);
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
});

for (const [what, shape] of [
  ["the branch", { branch: "feature" }],
  ["the active remote", { remote: "upstream", address: "https://github.com/x/y" }],
  ["the active remote's address", { address: "git@github.com:o/other.git" }],
] as [string, Shape][]) {
  test(`after ${what} changed, the new key is asked at once and the old key's late answer is dropped`, async () => {
    const r = await show(refsOf());
    r.rerender(<PullChips repoId={1} refs={refsOf(shape)} />);
    await flush();
    // Not held back by the request in flight for the old key.
    expect(commands.prRefresh).toHaveBeenCalledTimes(2);
    await answer([pr(14)], 1, shape);
    expect(chipNames()).toEqual(["#14"]);
    await answer([pr(12)]);
    expect(chipNames()).toEqual(["#14"]);
    expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  });

  test(`after ${what} changed, an old key's answer that comes first is dropped too`, async () => {
    const r = await show(refsOf());
    r.rerender(<PullChips repoId={1} refs={refsOf(shape)} />);
    await flush();
    await answer([pr(12)]);
    expect(chipNames()).toEqual([]);
    await answer([pr(14)], 0, shape);
    expect(chipNames()).toEqual(["#14"]);
    expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  });
}

test("a failed refresh keeps the chips of the same branch and shows no notification", async () => {
  await show(refsOf());
  await answer([pr(12)]);
  act(() => refreshPulls(1));
  await flush();
  await fail();
  expect(chipNames()).toEqual(["#12"]);
  expect(notifications()).toEqual([]);
});

test("a repository dropped while a request is in flight shows nothing of its answer", async () => {
  await show(refsOf());
  act(() => dropPulls(1));
  await answer([pr(12)]);
  expect(chipNames()).toEqual([]);
});

test("the dialog's kept lists go when the address of the remote the branch pushes to changes; not for another branch", async () => {
  const people: KeptList<string> = { entries: ["octocat"], capped: false };
  const r = await show(refsOf());
  keepList(1, "people", people, listsAge());
  r.rerender(<PullChips repoId={1} refs={refsOf({ branch: "develop" })} />);
  await flush();
  expect(keptList(1, "people")).toBe(people);
  // Detached a moment, then on another GitHub repository.
  r.rerender(<PullChips repoId={1} refs={refsOf({ branch: null })} />);
  await flush();
  expect(keptList(1, "people")).toBe(people);
  r.rerender(<PullChips repoId={1} refs={refsOf({ address: "git@github.com:o/other.git" })} />);
  await flush();
  expect(keptList(1, "people")).toBeUndefined();
});

test("an answer for another branch or remote than the key's is dropped", async () => {
  await show(refsOf());
  // HEAD moved in a terminal and the references are not read again yet.
  await answer([pr(21)], 0, { branch: "develop" });
  expect(chipNames()).toEqual([]);
  act(() => refreshPulls(1));
  await flush();
  await answer([pr(22)], 0, { remote: "upstream" });
  expect(chipNames()).toEqual([]);
  act(() => refreshPulls(1));
  await flush();
  await answer([pr(12)]);
  expect(chipNames()).toEqual(["#12"]);
});

test("the key holds the branch's upstream: a new upstream asks once", async () => {
  expect(pullsKey(refsOf({ upstream: "origin/trunk" }))).not.toBe(pullsKey(refsOf()));
  const r = await show(refsOf());
  await answer([pr(12)]);
  r.rerender(<PullChips repoId={1} refs={refsOf({ upstream: "origin/trunk" })} />);
  await flush();
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  // The old head's chips go at once.
  expect(chipNames()).toEqual([]);
});

test("an answer that finds the account gone after it was able asks every repository again", async () => {
  await show(refsOf());
  render(<PullChips repoId={2} refs={refsOf()} />);
  await flush();
  await answer([pr(12)]);
  await answer([pr(30)]);
  expect(commands.prRefresh).toHaveBeenCalledTimes(2);
  // A 401 met by repository 1's next refresh drops the sign-in in the core.
  act(() => refreshPulls(1));
  await flush();
  await answer([], 0, {}, { account: "SignIn" });
  await flush();
  expect(commands.prRefresh.mock.calls.map(([id]) => id).slice(3)).toEqual(expect.arrayContaining([1, 2]));
  expect(accountStanding()).toBe("SignIn");
  // The core answers empty for both now.
  await answer([], 0, {}, { account: "SignIn" });
  await answer([], 0, {}, { account: "SignIn" });
  expect(chipNames()).toEqual([]);
});

test.each([
  ["able, the able answer first", "Ready", false],
  ["able, the lost answer first", "Ready", true],
  ["not known, the able answer first", null, false],
  ["not known, the lost answer first", null, true],
] as const)("of two repositories asked together, the one that finds the account lost is heard (%s)", async (_, before, lostFirst) => {
  await show(refsOf());
  render(<PullChips repoId={2} refs={refsOf()} />);
  await flush();
  await answer([pr(12)]);
  await answer([pr(30)]);
  expect(accountStanding()).toBe("Ready");
  // Both asked at once: a fetch's end, or the account changed (not known until an answer).
  if (before === "Ready") {
    act(() => {
      refreshPulls(1);
      refreshPulls(2);
    });
  } else act(() => refreshAllPulls());
  await flush();
  expect(accountStanding()).toBe(before);
  const asked = commands.prRefresh.mock.calls.length;
  // Repository 2's request met the 401; repository 1's was answered before it.
  const [one, two] = answers.list;
  const able = () => act(async () => one?.resolve({ account: "Ready", branch: "main", remote: "origin", open: [pr(12)] }));
  const lost = () => act(async () => two?.resolve({ account: "SignIn", branch: "main", remote: "origin", open: [] }));
  answers.list = [];
  if (lostFirst) {
    await lost();
    await able();
  } else {
    await able();
    await lost();
  }
  await flush();
  expect(accountStanding()).toBe("SignIn");
  // Every repository is asked again, when the account was able before (its chips go). Lost
  // first while not known: the one still on its way is asked once more when it ends, so the
  // chips its answer brought from before the loss do not stay.
  const again = commands.prRefresh.mock.calls.slice(asked).map(([id]) => id);
  expect(again).toEqual(expect.arrayContaining(before === null && lostFirst ? [1] : [1, 2]));
});

test("an answer without the account's standing leaves it as it was", async () => {
  await show(refsOf());
  await answer([]);
  expect(accountStanding()).toBe("Ready");
  act(() => refreshPulls(1));
  await flush();
  await answer([], 0, { branch: null, remote: null }, { account: null });
  expect(accountStanding()).toBe("Ready");
});

test("the chips are a list named Pull requests", async () => {
  await show(refsOf());
  await answer([pr(12)]);
  const list = screen.getByRole("list", { name: "Pull requests" });
  expect(within(list).getAllByRole("listitem")).toHaveLength(1);
});
