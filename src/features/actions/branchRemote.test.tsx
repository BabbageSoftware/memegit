/**
 * `Pull NAME` and `Push NAME` on every local branch:
 * where the menu offers them, what their tips and commands say (the toolbar's own
 * description with the branch given), why they are disabled, and what they run.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  ...(await import("../../test/steps")).stepsStandIns(),
  undoPlan: vi.fn(),
  undoRun: vi.fn(),
  status: vi.fn(() => Promise.resolve({ staged: [], unstaged: [], conflicted: [], in_progress: null })),
  pull: vi.fn(),
  pullBranch: vi.fn(),
  pushBranch: vi.fn(),
  pushTarget: vi.fn(),
  refsList: vi.fn(),
  opCancel: vi.fn(),
  forecast: vi.fn(() => Promise.resolve("Unknown")),
  // The core's own templates (`preview.rs`), as it gives them.
  previewTemplates: vi.fn(() =>
    Promise.resolve(
      (
        [
          ["Fetch", "fetch --prune --progress -- <remote>"],
          ["PullBranchFetch", "fetch --progress --write-fetch-head -- <remote> <refspec>"],
          ["Push", "push --progress --porcelain --no-follow-tags -- <remote> <refspec>"],
          ["PushSetUpstream", "push --progress --porcelain --no-follow-tags --set-upstream -- <remote> <refspec>"],
        ] as const
      ).map(([key, rest]) => ({ key, template: `${GIT} ${rest}` })),
    ),
  ),
}));
const GIT = vi.hoisted(() => "git -c protocol.ext.allow=never -c protocol.fd.allow=never");
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: quiet, repoChanged: quiet, repoGone: quiet, opProgress: quiet, clonePasswordIgnored: quiet } };
});

import { passArming } from "../../test/clock";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { resetConfirmsForTests } from "../confirm/confirm";
import { clearNotices, Notices } from "../oplog/Notice";
import { loadPreviews, resetPreviewsForTests } from "../palette/previews";
import type { Workbench } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";
import { resetOpsForTests } from "../remotes/ops";
import { pushWithForceOffer } from "../remotes/push";
import { refMenuEntries } from "./refActions";
import type { Action } from "./types";

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const oid = (c: string) => c.repeat(40);
const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

const branch = (name: string, over: object = {}) => ({
  name,
  oid: oid("b"),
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

const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    branch("main", { oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", upstream_kind: { Remote: { remote: "origin", branch: "main" } }, is_head: true }),
    // Tracks origin/main under another name.
    branch("mine", { upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", upstream_kind: { Remote: { remote: "origin", branch: "main" } } }),
    // Tracks a branch on another remote.
    branch("side", { upstream: "fork/side", upstream_configured: true, upstream_remote: "fork", upstream_branch: "side", upstream_kind: { Remote: { remote: "fork", branch: "side" } } }),
    // No upstream.
    branch("feat", { oid: oid("c") }),
  ],
  remotes: [
    { name: "origin/main", oid: oid("a") },
    { name: "origin/feat", oid: oid("d") },
  ],
  tags: [{ name: "v1", oid: oid("a") }],
  stashes: [{ index: 0, message: "WIP", oid: oid("e") }],
  remote_names: ["fork", "origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};

/** Where a push of `feat`, which has no upstream, goes. */
const FEAT_TO = { remote: "origin", name: "feat", set_upstream: true };

let current: Refs_Serialize = REFS;
const bench: Workbench = {
  repoId: 1,
  refs: () => current,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: () => {},
};

const local = (name: string): RefTarget => {
  const b = current.locals.find((l) => l.name === name)!;
  return { kind: "Local", name, oid: b.oid, isHead: b.is_head };
};
const entry = (target: RefTarget, id: string, busy: string | null = null) =>
  refMenuEntries(bench, target, busy).find((e): e is Action => e !== "separator" && e.id === id);
const ids = (target: RefTarget) => refMenuEntries(bench, target, null).map((e) => (e === "separator" ? "-" : e.id));

beforeEach(async () => {
  vi.clearAllMocks();
  current = REFS;
  resetPreviewsForTests();
  loadPreviews(() => {});
  await settle();
});

afterEach(() => {
  cleanup();
  clearNotices();
  resetConfirmsForTests();
  resetOpsForTests();
});

test("every local branch, current or not, has Pull NAME and Push NAME; no other reference has", () => {
  const priority = ["-", "branch.priority.add", "branch.priority"];
  // The current branch's menu also offers Create pull request… after its pushes.
  // Then Set upstream… and, when one is set, Remove upstream (remotes design).
  expect(ids(local("main"))).toEqual(["ref.pull", "ref.push", "branch.setUpstream", "branch.unsetUpstream", "github.createPullRequest", "-", "ref.branch", "ref.rename", ...priority]);
  expect(ids(local("feat"))).toEqual([
    "ref.switch",
    "ref.merge",
    "ref.rebase",
    "ref.rebaseInteractive",
    "ref.resetTo",
    "-",
    "ref.pull",
    "ref.push",
    "branch.setUpstream",
    "github.createPullRequest",
    "-",
    "ref.branch",
    "ref.newWorktree",
    "ref.rename",
    "ref.delete",
    ...priority,
  ]);
  // feat has no upstream on a remote: Push opens its dialog, and says so.
  expect([entry(local("feat"), "ref.pull")?.label, entry(local("feat"), "ref.push")?.label]).toEqual(["Pull feat", "Push feat…"]);
  const others: RefTarget[] = [
    { kind: "Remote", name: "origin/feat", oid: oid("d") },
    { kind: "Tag", name: "v1", oid: oid("a") },
    { kind: "Stash", index: 0, oid: oid("e"), message: "WIP" },
    { kind: "RemoteRepo", name: "origin" },
    { kind: "Worktree", path: "/r/a-feat", name: "a-feat", branch: "feat", isMain: false, isCurrent: false, locked: false, missing: false },
  ];
  for (const t of others) {
    expect(ids(t)).not.toContain("ref.pull");
    expect(ids(t)).not.toContain("ref.push");
  }
});

test("tips and commands name the remote and the branch each entry uses, by the toolbar's rule", () => {
  const tipAndCommand = (name: string, id: string) => {
    const a = entry(local(name), id)!;
    return [a.title, a.preview, a.command];
  };
  const fetch = (r: string, b: string) => `${GIT} fetch --progress --write-fetch-head -- ${r} refs/heads/${b}`;
  const push = (r: string, from: string, to: string) => `${GIT} push --progress --porcelain --no-follow-tags -- ${r} refs/heads/${from}:refs/heads/${to}`;

  // Changed on purpose (remotes design): each entry follows the branch's own upstream.
  // The current branch: what the toolbar's Pull and Push do, in the toolbar's words.
  expect(tipAndCommand("main", "ref.pull")).toEqual(["Pull origin/main into main (fast-forward if possible)", "Fetch", `${GIT} fetch --prune --progress -- origin`]);
  expect(tipAndCommand("main", "ref.push")).toEqual(["Push main to origin/main", "Push", push("origin", "main", "main")]);
  // Upstream under another name: Pull follows it; Push asks where (changed on purpose, push
  // where: a push never goes unasked to a branch with another name) and sets the upstream.
  expect(tipAndCommand("mine", "ref.pull")).toEqual(["Pull origin/main into mine (fast-forward only)", "PullBranchFetch", fetch("origin", "main")]);
  expect(tipAndCommand("mine", "ref.push")).toEqual(["Push mine… (choose where)", "PushSetUpstream", null]);
  // Upstream on another remote than the active one: that remote.
  expect(tipAndCommand("side", "ref.pull")).toEqual(["Pull fork/side into side (fast-forward only)", "PullBranchFetch", fetch("fork", "side")]);
  expect(tipAndCommand("side", "ref.push")).toEqual(["Push side to fork/side", "Push", push("fork", "side", "side")]);
  // No upstream: Pull is disabled; Push asks where.
  expect(entry(local("feat"), "ref.pull")!.disabled).toBe("feat has no upstream. Set one from its menu.");
  expect(tipAndCommand("feat", "ref.push")).toEqual(["Push feat… (choose where)", "PushSetUpstream", null]);
});

test("with no remote they are disabled, saying to add one; while a write runs, with the usual reason", () => {
  current = { ...REFS, remote_names: [], active_remote: null };
  for (const id of ["ref.pull", "ref.push"]) {
    expect(entry(local("feat"), id)?.disabled).toBe("Add a remote first: the plus beside REMOTE");
    expect(entry(local("main"), id)?.disabled).toBe("Add a remote first: the plus beside REMOTE");
  }
  current = REFS;
  for (const id of ["ref.pull", "ref.push"]) {
    expect(entry(local("mine"), id)?.disabled).toBeNull();
    expect(entry(local("mine"), id, "Wait for “Merging x” to finish")?.disabled).toBe("Wait for “Merging x” to finish");
  }
});

test("Pull NAME runs the core's pull of that branch; Push NAME pushes that branch", async () => {
  commands.pullBranch.mockResolvedValue("Done");
  commands.pushBranch.mockResolvedValue(null);
  entry(local("mine"), "ref.pull")!.run();
  await settle();
  expect(commands.pullBranch).toHaveBeenCalledExactlyOnceWith(1, "mine", null, expect.stringMatching(UUID));
  // The current branch too: the core pulls it as the toolbar's Pull does.
  entry(local("main"), "ref.pull")!.run();
  await settle();
  expect(commands.pullBranch).toHaveBeenLastCalledWith(1, "main", null, expect.stringMatching(UUID));
  expect(commands.pull).not.toHaveBeenCalled();
  entry(local("side"), "ref.push")!.run();
  await settle();
  // To its upstream (changed on purpose, remotes design: a branch with none asks where first).
  expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, "side", null, null, expect.stringMatching(UUID));
});

test("a rejected Push NAME offers force for that branch, confirmed and sent to where it was confirmed", async () => {
  render(
    <>
      <Notices />
      <ConfirmDialog />
    </>,
  );
  commands.pushBranch.mockRejectedValueOnce({ kind: "PushRejected", message: "The push was refused: origin/feat has commits that this branch does not have.", detail: null });
  // As the Push dialog sends it, for a branch with no upstream.
  void pushWithForceOffer(bench, "feat", "feat", FEAT_TO);
  await settle();
  const notice = screen.getAllByRole("alert").find((n) => n.textContent?.includes("refused"))!;
  expect(notice.textContent).toContain("Pushing feat was refused.");

  const target = { source: "feat", source_oid: oid("c"), remote: "origin", branch: "feat", tracking: "origin/feat", tracking_oid: oid("d"), sets_upstream: true };
  commands.refsList.mockResolvedValueOnce(REFS);
  commands.pushTarget.mockResolvedValueOnce(target);
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(commands.pushTarget).toHaveBeenCalledExactlyOnceWith(1, "feat", FEAT_TO);
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("Force push feat to origin/feat?");

  commands.pushBranch.mockResolvedValueOnce(null);
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Force push" }));
  await settle();
  // The last question, then the forced push.
  const last = screen.getByRole("alertdialog");
  expect(last.textContent).toContain("Replace origin/feat for good?");
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  passArming();
  fireEvent.click(within(last).getByRole("button", { name: "Yes, force push" }));
  await settle();
  expect(commands.pushBranch).toHaveBeenCalledTimes(2);
  expect(commands.pushBranch).toHaveBeenLastCalledWith(
    1,
    "feat",
    FEAT_TO,
    { lease: oid("d"), remote: "origin", branch: "feat", source: "feat", source_oid: oid("c") },
    expect.stringMatching(UUID),
  );
});

test("the force offer for a branch is not asked when that branch moved since the push target was read", async () => {
  render(
    <>
      <Notices />
      <ConfirmDialog />
    </>,
  );
  commands.pushBranch.mockRejectedValueOnce({ kind: "PushRejected", message: "The push was refused.", detail: null });
  // As the Push dialog sends it, for a branch with no upstream.
  void pushWithForceOffer(bench, "feat", "feat", FEAT_TO);
  await settle();
  const notice = screen.getAllByRole("alert").find((n) => n.textContent?.includes("refused"))!;
  // HEAD moving does not matter to a branch that is not checked out; the branch moving does.
  const moved: Refs_Serialize = { ...REFS, head: { Branch: "mine" }, locals: REFS.locals.map((b) => (b.name === "feat" ? { ...b, oid: oid("f") } : b)) };
  commands.refsList.mockResolvedValueOnce(moved);
  commands.pushTarget.mockResolvedValueOnce({ source: "feat", source_oid: oid("c"), remote: "origin", branch: "feat", tracking: "origin/feat", tracking_oid: oid("d"), sets_upstream: true });
  fireEvent.click(within(notice).getByRole("button", { name: "Force push…" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
});
