/**
 * One stand-in for `src/ipc/bindings.ts`, for tests that mount the whole app.
 *
 * Every command the generated bindings declare is a `vi.fn`, read from the bindings
 * file itself, so a command added to the core is here without editing this file.
 * `resetBindings()` gives each one a quiet answer (an empty session, an unborn
 * repository, no status, no prompts), which a test then changes where it matters.
 * Every event can be listened to, and `emit` sends one to its listeners.
 *
 * Use:
 *   vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act } from "@testing-library/react";
import { vi, type Mock } from "vitest";
import { setOsForTests } from "../platform";
import { headOidFromRefs } from "./headOid";
import { quietSteps, quietUndoCover, quietUndoPlan } from "./steps";
import type { AddedFetch_Serialize, PrList_Serialize, PrRefresh_Serialize } from "../ipc/bindings";

const source = readFileSync(resolve(__dirname, "../ipc/bindings.ts"), "utf8");

/** The names declared in the `export const <name> = { … };` block of the bindings. */
function names(block: string, entry: RegExp): string[] {
  const start = source.indexOf(`export const ${block} = {`);
  const end = source.indexOf("\n};", start);
  if (start < 0 || end < 0) throw new Error(`bindings: no ${block} block`);
  return [...source.slice(start, end).matchAll(entry)].map((m) => m[1]);
}

const COMMANDS = names("commands", /^\t(\w+): \(/gm);
const EVENTS = names("events", /^\t(\w+): makeEvent/gm);

type Listener = (e: { payload: unknown }) => void;
const listeners = new Map<string, Set<Listener>>();

export const commands: Record<string, Mock> = Object.fromEntries(COMMANDS.map((n) => [n, vi.fn()]));

export const events = Object.fromEntries(
  EVENTS.map((name) => [
    name,
    {
      listen: (cb: Listener) => {
        let set = listeners.get(name);
        if (!set) listeners.set(name, (set = new Set()));
        set.add(cb);
        return Promise.resolve(() => void listeners.get(name)?.delete(cb));
      },
    },
  ]),
);

/** What `vi.mock` of the bindings returns. */
export const bindingsModule = { commands, events };

/** Sends event `name` (its name in `events`, e.g. "repoChanged") to every listener. */
export async function emit(name: string, payload: unknown): Promise<void> {
  if (!EVENTS.includes(name)) throw new Error(`bindings: no event ${name}`);
  await act(async () => {
    for (const l of [...(listeners.get(name) ?? [])]) l({ payload });
  });
}

/** Quiet answers for every command; listeners are kept (the app's stay registered). */
export function resetBindings(): void {
  for (const c of Object.values(commands)) {
    c.mockReset();
    c.mockResolvedValue(null);
  }
  commands.appVersion.mockResolvedValue("0.0.0-test");
  // The app runs on macOS unless a test injects another system (`setOsForTests`).
  commands.appPlatform.mockResolvedValue({ os: "macos" });
  setOsForTests("macos");
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
  commands.refsList.mockResolvedValue({ head: { Unborn: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  // HEAD's id follows whatever the references read is set to answer, so the two never disagree.
  commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));
  commands.graphLen.mockResolvedValue({ generation: 0, known: 0, complete: true });
  commands.graphRows.mockResolvedValue({ generation: 0, rows: [] });
  commands.graphIndexOf.mockResolvedValue({ generation: 0, index: null });
  commands.graphSearch.mockResolvedValue({ generation: 0, rows: [], complete: true });
  commands.repoGone.mockResolvedValue(false);
  // Asked for whenever the palette opens with none held.
  commands.previewTemplates.mockResolvedValue([]);
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: null });
  commands.promptCurrent.mockResolvedValue([]);
  commands.oplogList.mockResolvedValue([]);
  commands.measureConfig.mockResolvedValue({ active: false, scroll: false, stage: false });
  commands.stepsList.mockResolvedValue(quietSteps());
  commands.undoPlan.mockResolvedValue(quietUndoPlan());
  commands.undoCover.mockResolvedValue(quietUndoCover());
  // No priority branches; a saved list is the list asked for.
  commands.priorityBranches.mockResolvedValue([]);
  commands.priorityBranchesSet.mockImplementation(async (_id: unknown, names: string[]) => names);
  // Asked for by a menu for the item with the focus.
  commands.forecast.mockResolvedValue("Unknown");
  // Asked for by the pull request chips once a branch and an active remote are known. The
  // core's answer for the repository above (no branch, no active remote): nothing read. A
  // test with a branch and an active remote answers with them itself.
  commands.prRefresh.mockResolvedValue({ account: null, branch: null, remote: null, open: [] } satisfies PrRefresh_Serialize);
  // Asked for by the pull requests' section once shown for a repository on GitHub: the
  // core's answer for a repository whose pull requests are not there. A test of the
  // section answers with a list itself.
  commands.prList.mockResolvedValue("NotGithub" satisfies PrList_Serialize);
  // Asked for when the new repository, publish or fork dialog opens: no account, no owners.
  commands.githubOwners.mockResolvedValue([]);
  // Asked for after a remote is added: fetched, nothing matched by name.
  commands.fetchAddedRemote.mockResolvedValue({ matched: 0, unmatched: null } satisfies AddedFetch_Serialize);
  // Asked for when the repository picker opens for a repository with a GitHub remote.
  commands.githubRelated.mockResolvedValue({ parent: null, forks: [] });
}
