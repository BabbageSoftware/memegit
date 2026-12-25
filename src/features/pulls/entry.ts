/**
 * Where creating a pull request starts: the palette's `Create pull
 * request…` (id `github.createPullRequest`), the current branch's menu, and another
 * branch's menu, `Create pull request from CURRENT into THIS…`, where THIS is that
 * branch's name on the current branch's remote (its upstream's remote, else the active
 * remote: the remote the core reads the dialog's Into list from).
 *
 * Building an entry costs nothing: no command, no request. Its disabled reasons come from
 * what the interface already holds: the references (`Check out a branch first.` when HEAD
 * is on no branch with commits; `This branch's remote is not a GitHub repository.` when there
 * is no such remote (its upstream's, else the active remote) or its address is not on
 * `github.com`) and the write gate. How the
 * account stands is what the pull requests store last heard from the core (`accountStanding`,
 * told with each chip refresh): `Sign in to GitHub to create pull requests…` with no
 * account, `Connect GitHub again to create pull requests…` with one that lacks the
 * permission, `Create pull request…` with an able one or before the first answer.
 * `prEntry`, asked when the entry is chosen, has the last word.
 *
 * Another branch's entry is offered on a local branch only when a branch of the current
 * branch's remote is its counterpart (its upstream there, else the same name there: the
 * graph's own rule, `counterparts`, decided here for the one branch) and the repository
 * has that remote branch; on a remote branch only of that remote; never for the branch the
 * current one pushes to.
 */
import { commands, type Refs_Serialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import type { Action } from "../actions/types";
import { notifyError } from "../oplog/Notice";
import { headName, type Workbench } from "../refs/actions";
import { openConnect } from "../github/connect";
import type { RefTarget } from "../refs/RefMenu";
import { remoteOf } from "../refs/remoteOf";
import { hostOf } from "../remotes/host";
import { pullsRemote, upstreamOfBranch } from "../remotes/upstream";
import { counterpartOn } from "../refs/branchRemotes";
import { CHECK_OUT_FIRST, CONNECT_AGAIN_ENTRY, CREATE_ENTRY, createFromInto, NOT_GITHUB, SIGN_IN_ENTRY } from "./pullText";
import { accountSaid, accountStanding } from "./store";

/** The entry's id in the palette and the menus. */
export const ENTRY_ID = "github.createPullRequest";

/** The current branch's name; null when HEAD is detached or unborn. */
function currentBranch(refs: Refs_Serialize | null): string | null {
  const head = refs?.head;
  return head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
}

/**
 * The name on `remote` of the branch local branch `branch` pushes to: its upstream there
 * (`upstreamOfBranch`), else its own name.
 */
function nameOn(refs: Refs_Serialize, remote: string, branch: string): string {
  const info = refs.locals.find((b) => b.name === branch);
  const up = info ? upstreamOfBranch(refs, info) : null;
  return up?.kind === "Remote" && up.remote === remote ? up.branch : branch;
}

/**
 * Local branch `branch`'s counterpart on the current branch's remote (`pullsRemote`), as
 * the repository has it; null when none. Only this branch is looked at: menus and the
 * palette build it per entry.
 */
export function counterpart(refs: Refs_Serialize, branch: string): string | null {
  const remote = pullsRemote(refs);
  if (remote === null) return null;
  const info = refs.locals.find((b) => b.name === branch);
  if (!info) return null;
  const full = counterpartOn(refs, branch, upstreamOfBranch(refs, info), remote, (f) => refs.remotes.some((r) => r.name === f));
  return full === null ? null : full.slice(remote.length + 1);
}

/** Why the entry is disabled from what the references say; null when they allow it. */
function refsReason(refs: Refs_Serialize | null): string | null {
  if (refs === null) return null;
  if (currentBranch(refs) === null) return CHECK_OUT_FIRST;
  // The branch's remote: its upstream's, else the active remote (as the core and the chips read it).
  const home = pullsRemote(refs);
  const address = home === null ? null : refs.remote_addresses?.find((a) => a.name === home)?.address;
  return hostOf(address).kind === "github" ? null : NOT_GITHUB;
}

/** THIS for `target`'s menu; null when that menu offers no entry. Null `target`: the current branch's own. */
function intoOf(refs: Refs_Serialize | null, target: RefTarget): string | null {
  if (refs === null) return null;
  const remote = pullsRemote(refs);
  const current = currentBranch(refs);
  const own = current === null || remote === null ? null : nameOn(refs, remote, current);
  let into: string | null = null;
  if (target.kind === "Local") into = counterpart(refs, target.name);
  else if (target.kind === "Remote" && remote !== null && remoteOf(target.name, refs.remote_names) === remote) {
    into = target.name.slice(remote.length + 1);
  }
  return into === null || into === "HEAD" || into === own ? null : into;
}

/**
 * The entry for `target`'s menu (null: the palette's, or the current branch's menu), or
 * null where none is offered. `busy` is the write gate's reason.
 */
export function pullEntry(bench: Workbench, target: RefTarget | null, busy: string | null): Action | null {
  const refs = bench.refs();
  const own = target === null || (target.kind === "Local" && (target.isHead || target.name === currentBranch(refs)));
  const into = own ? null : target && intoOf(refs, target);
  if (!own && into === null) return null;
  const account = accountStanding();
  const signIn = account === "SignIn" || account === "ConnectAgain";
  return {
    kind: "run",
    id: ENTRY_ID,
    label: account === "SignIn" ? SIGN_IN_ENTRY : account === "ConnectAgain" ? CONNECT_AGAIN_ENTRY : into === null ? CREATE_ENTRY : createFromInto(headName(refs?.head), into),
    // Signing in is not a write and is not about the branch.
    disabled: signIn ? null : (refsReason(refs) ?? busy),
    preview: null,
    run: () => openCreatePull(bench, into ?? undefined),
  };
}

/**
 * The sentence for each reason the core's `prEntry` gives for a disabled entry; the
 * interface's own words, shown as a notice.
 */
const REASON = { NoBranch: CHECK_OUT_FIRST, BranchRefused: 'This branch cannot be pushed as it is: it links to another branch, or its name starts with "-".', NotGithub: NOT_GITHUB } as const;

/**
 * Asks the core what the entry offers now and acts on it: the dialog (with `target`
 * preset when given), the sign-in dialog, or the reason it cannot.
 */
export function openCreatePull(bench: Workbench, target?: string): void {
  commands.prEntry(bench.repoId).then(
    (entry) => {
      if (entry === "SignIn" || entry === "ConnectAgain") {
        accountSaid(entry);
        openConnect();
        return;
      }
      // The core looks at the account first: anything else means an able one.
      accountSaid("Ready");
      if ("Disabled" in entry && entry.Disabled !== undefined) {
        notifyError({ kind: "Internal", message: REASON[entry.Disabled], detail: null });
        return;
      }
      if ("Ready" in entry && entry.Ready !== undefined) bench.openDialog({ kind: "CreatePull", prepare: entry.Ready, target: target ?? null });
    },
    (e) => notifyError(toCoreError(e)),
  );
}
