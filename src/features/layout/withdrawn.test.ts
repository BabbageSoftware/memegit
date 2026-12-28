/**
 * `withdrawn`: what a references read leaves open of the workspace's menu and dialog.
 */
import { expect, test } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";
import type { DialogRequest } from "../refs/actions";
import { withdrawn, type OpenMenu } from "./WorkspaceDialogs";

const A = "a".repeat(40);
const B = "b".repeat(40);
const local = (name: string) => ({ name, oid: A, upstream: null, upstream_remote: null, upstream_branch: null, upstream_configured: false, worktree: null, ahead: 0, behind: 0, is_head: name === "main" }) as unknown as Refs_Serialize["locals"][number];
const refs = (over: Partial<Refs_Serialize> = {}): Refs_Serialize =>
  ({
    head: { Branch: "main" },
    locals: [local("main"), local("feat")],
    remotes: [{ name: "origin/main", oid: A }],
    tags: [{ name: "v1", oid: A }],
    stashes: [{ oid: A, message: "wip" }],
    remote_names: ["origin"],
    active_remote: "origin",
    worktrees: [{ path: "/w/x" }],
    ...over,
  }) as unknown as Refs_Serialize;

test("nothing open: nothing to withdraw", () => {
  expect(withdrawn(null, null, refs())).toEqual({ menu: null, dialog: null });
});

test("a menu and a dialog whose subjects are still there stay, the same objects", () => {
  const menu: OpenMenu = { kind: "Ref", target: { kind: "Local", name: "feat", oid: A, isHead: false }, x: 1, y: 2 };
  const dialog: DialogRequest = { kind: "RenameBranch", name: "feat", oid: A };
  const out = withdrawn(menu, dialog, refs());
  expect(out.menu).toBe(menu);
  expect(out.dialog).toBe(dialog);
});

test("a reference's menu goes with its reference, for each kind", () => {
  const gone = refs({ locals: [local("main")], remotes: [], tags: [], stashes: [], remote_names: [], worktrees: [] });
  const targets = [
    { kind: "Local", name: "feat", oid: A, isHead: false },
    { kind: "Remote", name: "origin/main", oid: A },
    { kind: "RemoteRepo", name: "origin" },
    { kind: "Tag", name: "v1", oid: A },
    { kind: "Stash", index: 0, oid: A, message: "wip" },
    { kind: "Worktree", path: "/w/x", name: "x", branch: null },
  ];
  for (const target of targets) {
    const menu = { kind: "Ref", target, x: 0, y: 0 } as OpenMenu;
    expect(withdrawn(menu, null, refs()).menu).toBe(menu);
    expect(withdrawn(menu, null, gone).menu).toBeNull();
  }
  // A stash whose entry at that index is another stash now.
  const stash = { kind: "Ref", target: { kind: "Stash", index: 0, oid: A, message: "wip" }, x: 0, y: 0 } as OpenMenu;
  expect(withdrawn(stash, null, refs({ stashes: [{ oid: B, message: "other" }] } as never)).menu).toBeNull();
});

test("a drop menu goes with its dragged reference or the branch it was dropped on", () => {
  const dragged = { kind: "Drop", source: { kind: "Ref", target: { kind: "Local", name: "feat", oid: A, isHead: false } }, at: { kind: "Working" }, x: 0, y: 0 } as OpenMenu;
  const onto = { kind: "Drop", source: { kind: "Commit", commit: { oid: A } }, at: { kind: "Branch", name: "feat", current: false }, x: 0, y: 0 } as OpenMenu;
  const ontoRemote = { kind: "Drop", source: { kind: "Commit", commit: { oid: A } }, at: { kind: "RemoteBranch", name: "origin/main" }, x: 0, y: 0 } as OpenMenu;
  const without = refs({ locals: [local("main")], remotes: [] });
  for (const m of [dragged, onto, ontoRemote]) {
    expect(withdrawn(m, null, refs()).menu).toBe(m);
    expect(withdrawn(m, null, without).menu).toBeNull();
  }
});

test("menus without a reference subject stay", () => {
  const commit = { kind: "Commit", commit: { oid: A }, x: 0, y: 0 } as OpenMenu;
  const heading: OpenMenu = { kind: "RemoteHeading", x: 0, y: 0 };
  const empty = refs({ locals: [], remotes: [], tags: [], stashes: [], remote_names: [], worktrees: [] });
  expect(withdrawn(commit, null, empty).menu).toBe(commit);
  expect(withdrawn(heading, null, empty).menu).toBe(heading);
});

test("each dialog goes when its subject is gone, and stays while it is there", () => {
  const cases: [DialogRequest, Partial<Refs_Serialize>][] = [
    [{ kind: "RenameBranch", name: "feat", oid: A }, { locals: [local("main")] }],
    [{ kind: "RemoveWorktree", path: "/w/x", from: "Worktree" }, { worktrees: [] }],
    [{ kind: "RenameRemote", name: "origin" }, { remote_names: [] }],
    [{ kind: "RemoteAddress", name: "origin" }, { remote_names: [] }],
    [{ kind: "RemoveRemote", name: "origin" }, { remote_names: [] }],
    [{ kind: "ForkGithub", remote: "origin" } as DialogRequest, { remote_names: [] }],
    [{ kind: "Push", local: "feat", branch: null, label: "feat" } as unknown as DialogRequest, { locals: [local("main")] }],
    [{ kind: "SetUpstream", branch: "feat" } as DialogRequest, { locals: [local("main")] }],
    [{ kind: "DeleteRemoteBranch", remote: "origin", name: "main", oid: A } as DialogRequest, { remotes: [{ name: "origin/main", oid: B }] } as never],
    [{ kind: "FlowFinish", branch: "feat" }, { locals: [local("main")] }],
  ];
  for (const [dialog, gone] of cases) {
    expect(withdrawn(null, dialog, refs()).dialog).toBe(dialog);
    expect(withdrawn(null, dialog, refs(gone)).dialog).toBeNull();
  }
});

test("the reset dialog stays while HEAD is on its branch at the commit it was at, and goes when either changes", () => {
  const reset: DialogRequest = { kind: "ResetTo", oid: B, name: "origin/main", branch: "main", at: A };
  expect(withdrawn(null, reset, refs()).dialog).toBe(reset);
  // Another branch, the branch moved, HEAD detached: each withdraws it.
  expect(withdrawn(null, reset, refs({ head: { Branch: "feat" } })).dialog).toBeNull();
  expect(withdrawn(null, reset, refs({ locals: [{ ...local("main"), oid: B }, local("feat")] })).dialog).toBeNull();
  expect(withdrawn(null, reset, refs({ head: { Detached: A } } as never)).dialog).toBeNull();
});

test("a push of the unborn branch stays though no branch is listed", () => {
  const push = { kind: "Push", local: "trunk", branch: null, label: "trunk" } as unknown as DialogRequest;
  expect(withdrawn(null, push, refs({ head: { Unborn: "trunk" }, locals: [] } as never)).dialog).toBe(push);
});

test("dialogs without a reference subject stay", () => {
  const empty = refs({ locals: [], remotes: [], tags: [], stashes: [], remote_names: [], worktrees: [] });
  for (const dialog of [{ kind: "Stash" }, { kind: "AddRemote" }, { kind: "PriorityBranches" }, { kind: "FlowSetup" }] as DialogRequest[]) {
    expect(withdrawn(null, dialog, empty).dialog).toBe(dialog);
  }
});
