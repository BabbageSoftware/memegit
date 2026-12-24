import { expect, test } from "vitest";
import type { BranchInfo_Serialize, Refs_Serialize } from "../../ipc/bindings";
import { branchRemotes } from "./branchRemotes";

function branch(name: string, upstream: string | null = null, upstreamRemote: string | null = null): BranchInfo_Serialize {
  return {
    name,
    oid: "a".repeat(40),
    upstream,
    upstream_configured: upstream !== null,
    upstream_remote: upstreamRemote ?? (upstream === null ? null : upstream.split("/")[0]),
    upstream_branch: null,
    ahead: 0,
    behind: 0,
    is_head: false,
    worktree: null,
  };
}

function refs(over: Partial<Refs_Serialize>): Refs_Serialize {
  return {
    head: { Branch: "main" },
    locals: [],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    unborn_upstream: null,
    worktrees: [],
    remote_addresses: [],
    ...over,
  };
}

const remote = (name: string) => ({ name, oid: "b".repeat(40) });
const address = (name: string, a: string | null) => ({ name, address: a, separate_push: false, holds_secret: false });
const names = (m: Map<string, readonly { remote: string }[]>, branchName: string) => m.get(branchName)?.map((p) => p.remote);

test("a branch is on the remote its upstream is a branch of, under another name too", () => {
  const m = branchRemotes(
    refs({ locals: [branch("feature", "origin/feat")], remotes: [remote("origin/feat")], remote_names: ["origin"], active_remote: "origin" }),
  );
  expect(names(m, "feature")).toEqual(["origin"]);
});

test("a branch with no upstream is on each remote that has a branch of its name", () => {
  const m = branchRemotes(
    refs({
      locals: [branch("fix")],
      remotes: [remote("origin/other"), remote("upstream/fix")],
      remote_names: ["origin", "upstream"],
      active_remote: "origin",
    }),
  );
  expect(names(m, "fix")).toEqual(["upstream"]);
});

test("a branch on several remotes lists each once, the active remote first, then the panel's order", () => {
  const m = branchRemotes(
    refs({
      locals: [branch("main", "upstream/main")],
      remotes: [remote("a/main"), remote("origin/main"), remote("upstream/main"), remote("zed/other")],
      remote_names: ["a", "origin", "upstream", "zed"],
      active_remote: "origin",
    }),
  );
  expect(names(m, "main")).toEqual(["origin", "a", "upstream"]);
});

test("a branch on no remote is not listed", () => {
  const m = branchRemotes(
    refs({
      locals: [branch("wip"), branch("local-up", "main", "."), branch("gone", "old/gone", "old")],
      // `old` was removed; a local upstream is not a remote.
      remotes: [remote("origin/main"), remote("old/gone")],
      remote_names: ["origin"],
      active_remote: "origin",
    }),
  );
  expect(m.has("wip")).toBe(false);
  expect(m.has("local-up")).toBe(false);
  expect(m.has("gone")).toBe(false);
  expect(m.size).toBe(0);
});

test("a remote's name that is the start of another's is not confused with it", () => {
  const m = branchRemotes(
    refs({ locals: [branch("x")], remotes: [remote("up/stream/x")], remote_names: ["up", "up/stream"], active_remote: null }),
  );
  expect(names(m, "x")).toEqual(["up/stream"]);
});

test("each place carries its remote's server, read from its address", () => {
  const m = branchRemotes(
    refs({
      locals: [branch("main", "origin/main")],
      remotes: [remote("origin/main"), remote("mirror/main"), remote("disk/main")],
      remote_names: ["disk", "mirror", "origin"],
      active_remote: "origin",
      remote_addresses: [address("disk", "/srv/app.git"), address("mirror", "https://git.example.com/app.git"), address("origin", "git@github.com:o/app.git")],
    }),
  );
  expect(m.get("main")).toEqual([
    { remote: "origin", server: { kind: "github", host: "github.com" } },
    { remote: "disk", server: { kind: "other", host: null } },
    { remote: "mirror", server: { kind: "other", host: "git.example.com" } },
  ]);
});

test("no references, or no addresses, still answer", () => {
  expect(branchRemotes(null).size).toBe(0);
  const m = branchRemotes(refs({ locals: [branch("main")], remotes: [remote("origin/main")], remote_names: ["origin"], remote_addresses: undefined }));
  expect(m.get("main")).toEqual([{ remote: "origin", server: { kind: "other", host: null } }]);
});
