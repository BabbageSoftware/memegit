/**
 * Tests of each local branch's counterparts on the remotes (`branchRemotes.ts`): which branch
 * counts on each remote, its commit id and its server.
 */
import { expect, test } from "vitest";
import type { BranchInfo_Serialize, Refs_Serialize } from "../../ipc/bindings";
import { counterparts } from "./branchRemotes";

const A = "a".repeat(40);
const B = "b".repeat(40);

function branch(name: string, upstream: string | null = null, upstreamRemote: string | null = null, oid = A): BranchInfo_Serialize {
  const remote = upstreamRemote ?? (upstream === null ? null : upstream.split("/")[0]);
  return {
    name,
    oid,
    upstream,
    upstream_configured: upstream !== null,
    upstream_remote: remote,
    // The branch on that remote, as the core reads `branch.<name>.merge` (a local upstream: the branch itself).
    upstream_branch: upstream === null ? null : remote === "." ? upstream : upstream.slice(remote!.length + 1),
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

const remote = (name: string, oid: string | null = B) => ({ name, oid });
const address = (name: string, a: string | null) => ({ name, address: a, separate_push: false, holds_secret: false });
const names = (m: ReadonlyMap<string, readonly { branch: string }[]>, branchName: string) => m.get(branchName)?.map((c) => c.branch);

test("a branch's counterpart is its upstream on that remote, under another name too", () => {
  const m = counterparts(
    refs({ locals: [branch("feature", "origin/feat")], remotes: [remote("origin/feat"), remote("origin/feature")], remote_names: ["origin"], active_remote: "origin" }),
  );
  // The upstream wins over the branch of the same name on the same remote.
  expect(names(m, "feature")).toEqual(["origin/feat"]);
});

test("with no upstream, the counterpart is the branch of the same name on each remote that has one", () => {
  const m = counterparts(
    refs({
      locals: [branch("fix")],
      remotes: [remote("origin/other"), remote("upstream/fix")],
      remote_names: ["origin", "upstream"],
      active_remote: "origin",
    }),
  );
  expect(names(m, "fix")).toEqual(["upstream/fix"]);
});

test("upstream on one remote and the same name on another: one counterpart per remote, the active remote first, then the panel's order", () => {
  const m = counterparts(
    refs({
      locals: [branch("main", "upstream/trunk")],
      remotes: [remote("a/main"), remote("origin/main"), remote("upstream/main"), remote("upstream/trunk"), remote("zed/other")],
      remote_names: ["a", "origin", "upstream", "zed"],
      active_remote: "origin",
    }),
  );
  expect(names(m, "main")).toEqual(["origin/main", "a/main", "upstream/trunk"]);
  expect(m.get("main")!.map((c) => c.remote)).toEqual(["origin", "a", "upstream"]);
});

test("each counterpart carries its commit id: null when the references read gives none", () => {
  const m = counterparts(
    refs({
      locals: [branch("main", "origin/main"), branch("dev")],
      remotes: [remote("origin/main", A), remote("origin/dev", null)],
      remote_names: ["origin"],
      active_remote: "origin",
    }),
  );
  expect(m.get("main")!.map((c) => c.oid)).toEqual([A]);
  expect(m.get("dev")!.map((c) => c.oid)).toEqual([null]);
});

test("a branch with no counterpart is not listed", () => {
  const m = counterparts(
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
  const m = counterparts(refs({ locals: [branch("x")], remotes: [remote("up/stream/x")], remote_names: ["up", "up/stream"], active_remote: null }));
  expect(m.get("x")!.map((c) => [c.remote, c.branch])).toEqual([["up/stream", "up/stream/x"]]);
});

test("each counterpart carries its remote's server, read from its address", () => {
  const m = counterparts(
    refs({
      locals: [branch("main", "origin/main")],
      remotes: [remote("origin/main"), remote("mirror/main"), remote("disk/main")],
      remote_names: ["disk", "mirror", "origin"],
      active_remote: "origin",
      remote_addresses: [address("disk", "/srv/app.git"), address("mirror", "https://git.example.com/app.git"), address("origin", "git@github.com:o/app.git")],
    }),
  );
  expect(m.get("main")).toEqual([
    { remote: "origin", branch: "origin/main", oid: B, server: { kind: "github", host: "github.com" } },
    { remote: "disk", branch: "disk/main", oid: B, server: { kind: "other", host: null } },
    { remote: "mirror", branch: "mirror/main", oid: B, server: { kind: "other", host: "git.example.com" } },
  ]);
});

test("no references, or no addresses, still answer", () => {
  expect(counterparts(null).size).toBe(0);
  const m = counterparts(refs({ locals: [branch("main")], remotes: [remote("origin/main")], remote_names: ["origin"], remote_addresses: undefined }));
  expect(m.get("main")).toEqual([{ remote: "origin", branch: "origin/main", oid: B, server: { kind: "other", host: null } }]);
});

test("the upstream counted is the one push and pull follow (B170): a raw upstream the core does not validate is not", () => {
  // `branch.feature.merge` is not a valid branch name: the core sends no validated upstream.
  const invalid = { ...branch("feature", "origin/feat"), upstream_kind: null };
  const m = counterparts(refs({ locals: [invalid], remotes: [remote("origin/feat"), remote("origin/feature")], remote_names: ["origin"], active_remote: "origin" }));
  expect(names(m, "feature")).toEqual(["origin/feature"]);
  // A validated upstream on a remote whose name holds a `/`: on that remote, not the shorter one.
  const slashed = { ...branch("x"), upstream: "up/stream/y", upstream_kind: { Remote: { remote: "up/stream", branch: "y" } } };
  const n = counterparts(refs({ locals: [slashed], remotes: [remote("up/stream/y")], remote_names: ["up", "up/stream"], active_remote: null }));
  expect(n.get("x")!.map((c) => [c.remote, c.branch])).toEqual([["up/stream", "up/stream/y"]]);
});
