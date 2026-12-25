/** What working out the pills' marks costs per references read (B238): each remote's address is read once. */
import { expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const counted = vi.hoisted(() => ({ hostOf: 0 }));
vi.mock("../remotes/host", async (actual) => {
  const real = await actual<typeof import("../remotes/host")>();
  return {
    ...real,
    hostOf: (address: string | null | undefined) => {
      counted.hostOf++;
      return real.hostOf(address);
    },
  };
});

import { pillMarks } from "./remoteMarks";

test("one references read works out each remote's server once, not once more for the counterparts", () => {
  const A = "a".repeat(40);
  const refs = {
    head: { Branch: "main" },
    locals: [{ name: "main", oid: A, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null }],
    remotes: [
      { name: "origin/main", oid: A },
      { name: "mirror/main", oid: A },
      { name: "disk/main", oid: A },
    ],
    tags: [],
    stashes: [],
    remote_names: ["disk", "mirror", "origin"],
    active_remote: "origin",
    unborn_upstream: null,
    worktrees: [],
    remote_addresses: [
      { name: "disk", address: "/srv/app.git", separate_push: false, holds_secret: false },
      { name: "mirror", address: "https://git.example.com/app.git", separate_push: false, holds_secret: false },
      { name: "origin", address: "git@github.com:o/app.git", separate_push: false, holds_secret: false },
    ],
  } as Refs_Serialize;
  counted.hostOf = 0;
  const marks = pillMarks(refs);
  expect(marks.local.get("main")!.kinds).toEqual(["github", "other"]);
  expect(counted.hostOf).toBe(3);
});
