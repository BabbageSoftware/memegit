/**
 * Where creating a pull request starts (design Part 1): the palette's `Create pull
 * request…` (id `github.createPullRequest`), the current branch's menu, and another
 * branch's menu, `Create pull request from CURRENT into THIS…`, where THIS is that
 * branch's name on the active remote.
 *
 * Building an entry costs nothing: no command, no request. Its disabled reasons come from
 * what the interface already holds: the references (`Check out a branch first.` when HEAD
 * is on no branch with commits; `The active remote is not a GitHub repository.` when there
 * is no active remote or its address is not on `github.com`) and the write gate. Whether
 * an account is signed in is not held anywhere in the interface, and reading it would read
 * the Keychain: so the entry reads as the last `prEntry` answer said (`Sign in to GitHub
 * to create pull requests…`, `Connect GitHub again to create pull requests…`), and
 * `prEntry`, asked when the entry is chosen, has the last word.
 *
 * Another branch's entry is offered on a local branch only when a branch of the active
 * remote is its counterpart (its upstream there, else the same name there: the graph's
 * own rule, `branchRemotes`) and the repository has that remote branch; on a remote branch
 * only of the active remote; never for the branch the current one pushes to.
 */
import { commands, type Refs_Serialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import type { Action } from "../actions/types";
import { notifyError } from "../oplog/Notice";
import { headName, type Workbench } from "../refs/actions";
import { branchRemotes } from "../refs/branchRemotes";
import type { RefTarget } from "../refs/RefMenu";
import { remoteOf } from "../refs/remoteOf";
import { hostOf } from "../remotes/host";
import { CHECK_OUT_FIRST, CONNECT_AGAIN_ENTRY, CREATE_ENTRY, createFromInto, NOT_GITHUB, SIGN_IN_ENTRY } from "./pullText";

export const ENTRY_ID = "github.createPullRequest";

/** What the last `prEntry` answer said of the account; null before one, or since a sign-in. */
type Account = "SignIn" | "ConnectAgain" | "Ready" | null;
let account: Account = null;

/** The account as the core last said; the sign-in dialog clears it once an account connects. */
export function learnAccount(next: Account): void {
  account = next;
}

/** Tests only. */
export function resetAccountForTests(): void {
  account = null;
}

/** The current branch's name; null when HEAD is detached or unborn. */
function currentBranch(refs: Refs_Serialize | null): string | null {
  const head = refs?.head;
  return head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
}

/**
 * The name on the active remote of the branch local branch `branch` pushes to: its
 * upstream there, else its own name. Null with no active remote.
 */
function nameOnActive(refs: Refs_Serialize, branch: string): string | null {
  const active = refs.active_remote ?? null;
  if (active === null) return null;
  const info = refs.locals.find((b) => b.name === branch);
  const up = info?.upstream && info.upstream_remote !== "." ? info.upstream : null;
  return up !== null && remoteOf(up, refs.remote_names) === active ? up.slice(active.length + 1) : branch;
}

/** Local branch `branch`'s counterpart on the active remote, as the repository has it; null when none. */
export function counterpart(refs: Refs_Serialize, branch: string): string | null {
  const active = refs.active_remote ?? null;
  if (active === null || !branchRemotes(refs).get(branch)?.some((p) => p.remote === active)) return null;
  const name = nameOnActive(refs, branch);
  return name !== null && refs.remotes.some((r) => r.name === `${active}/${name}`) ? name : null;
}

/** Why the entry is disabled from what the references say; null when they allow it. */
function refsReason(refs: Refs_Serialize | null): string | null {
  if (refs === null) return null;
  if (currentBranch(refs) === null) return CHECK_OUT_FIRST;
  const active = refs.active_remote ?? null;
  const address = active === null ? null : refs.remote_addresses?.find((a) => a.name === active)?.address;
  return hostOf(address).kind === "github" ? null : NOT_GITHUB;
}

/** THIS for `target`'s menu; null when that menu offers no entry. Null `target`: the current branch's own. */
function intoOf(refs: Refs_Serialize | null, target: RefTarget): string | null {
  if (refs === null) return null;
  const active = refs.active_remote ?? null;
  const current = currentBranch(refs);
  const own = current === null ? null : nameOnActive(refs, current);
  let into: string | null = null;
  if (target.kind === "Local") into = counterpart(refs, target.name);
  else if (target.kind === "Remote" && active !== null && remoteOf(target.name, refs.remote_names) === active) {
    into = target.name.slice(active.length + 1);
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

const REASON = { NoBranch: CHECK_OUT_FIRST, NotGithub: NOT_GITHUB } as const;

/**
 * Asks the core what the entry offers now and acts on it: the dialog (with `target`
 * preset when given), the sign-in dialog, or the reason it cannot.
 */
export function openCreatePull(bench: Workbench, target?: string): void {
  commands.prEntry(bench.repoId).then(
    (entry) => {
      if (entry === "SignIn" || entry === "ConnectAgain") {
        learnAccount(entry);
        bench.openDialog({ kind: "GithubConnect" });
        return;
      }
      learnAccount("Ready");
      if ("Disabled" in entry && entry.Disabled !== undefined) {
        notifyError({ kind: "Internal", message: REASON[entry.Disabled], detail: null });
        return;
      }
      if ("Ready" in entry && entry.Ready !== undefined) bench.openDialog({ kind: "CreatePull", prepare: entry.Ready, target: target ?? null });
    },
    (e) => notifyError(toCoreError(e)),
  );
}
