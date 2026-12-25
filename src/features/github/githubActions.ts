/**
 * The repository-on-GitHub entries: `Publish to GitHub…` (the palette and
 * the REMOTE heading's menu), `Fork on GitHub…` (a GitHub remote's menu) and `Open on
 * GitHub` (a remote's menu, a remote branch's, a local branch's with an upstream, a
 * commit's).
 *
 * Building any of them costs nothing: no command, no request. Which remotes are GitHub
 * ones is read from the references the interface already holds (each remote's address,
 * through the same host check that draws the remotes' icons). The core checks again when
 * an entry runs: it opens only addresses it builds from checked parts.
 */
import { upstreamOfBranch } from "../remotes/upstream";
import { commands, type Open, type Refs_Serialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import type { Action } from "../actions/types";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { remoteOf } from "../refs/remoteOf";
import { hostOf } from "../remotes/host";

/** The palette's and the REMOTE heading's entry: publishes the repository as a new one on GitHub. */
export const PUBLISH = "Publish to GitHub…";
/** A GitHub remote's entry: forks its repository into the account. */
export const FORK = "Fork on GitHub…";
/** Opens a repository, branch or commit on GitHub, at an address the core builds. */
export const OPEN = "Open on GitHub";

/** Whether remote `name` of `refs` has an address on `github.com`. */
export function isGithubRemote(refs: Refs_Serialize | null, name: string): boolean {
  const address = refs?.remote_addresses?.find((a) => a.name === name)?.address;
  return hostOf(address).kind === "github";
}

/** Whether any configured remote of `refs` is on `github.com`. */
export function hasGithubRemote(refs: Refs_Serialize | null): boolean {
  return (refs?.remote_names ?? []).some((n) => isGithubRemote(refs, n));
}

/** `Publish to GitHub…`: opens the publish dialog; disabled while a write runs. */
export function publishAction(bench: Workbench, busy: string | null): Action {
  return {
    kind: "run",
    id: "github.publish",
    label: PUBLISH,
    disabled: busy,
    preview: null,
    run: () => bench.openDialog({ kind: "PublishGithub" }),
  };
}

/** `Fork on GitHub…` for remote `remote`: opens the fork dialog; disabled while a write runs. */
export function forkAction(bench: Workbench, remote: string, busy: string | null): Action {
  return {
    kind: "run",
    id: "github.fork",
    label: FORK,
    title: `Forks ${oneLine(remote)}'s repository into your account and adds the fork as a remote`,
    disabled: busy,
    preview: null,
    run: () => bench.openDialog({ kind: "ForkGithub", remote }),
  };
}

/** `Open on GitHub` for `what`: the core builds the address and opens it; a refusal is a notice. */
function openAction(bench: Workbench, what: Open): Action {
  return {
    kind: "run",
    id: "github.open",
    label: OPEN,
    disabled: null,
    preview: null,
    run: () =>
      void commands.githubOpen(bench.repoId, what).then(
        () => {},
        (e) => notifyError(toCoreError(e)),
      ),
  };
}

/** A GitHub remote's own entries: `Open on GitHub` and `Fork on GitHub…`; none for another remote. */
export function remoteGithubEntries(bench: Workbench, remote: string, busy: string | null): Action[] {
  if (!isGithubRemote(bench.refs(), remote)) return [];
  return [openAction(bench, { Repo: { remote } }), forkAction(bench, remote, busy)];
}

/** `Open on GitHub` for remote branch `name` (`origin/main`) when its remote is a GitHub one. */
export function remoteBranchOpen(bench: Workbench, name: string): Action | null {
  const refs = bench.refs();
  const remote = remoteOf(name, refs?.remote_names ?? []);
  if (remote === null || !isGithubRemote(refs, remote)) return null;
  return openAction(bench, { Branch: { remote, name: name.slice(remote.length + 1) } });
}

/**
 * `Open on GitHub` for local branch `name`: its upstream branch, as the references read
 * gives it validated (`upstream_kind`, the upstream push and pull follow), when that is on
 * a GitHub remote; null with no such upstream.
 */
export function localBranchOpen(bench: Workbench, name: string): Action | null {
  const refs = bench.refs();
  const info = refs?.locals.find((b) => b.name === name);
  // The upstream as push and pull follow it (the core's validated one), not the raw settings.
  const upstream = refs && info ? upstreamOfBranch(refs, info) : null;
  if (upstream === null || upstream.kind !== "Remote" || !isGithubRemote(refs, upstream.remote)) return null;
  return openAction(bench, { Branch: { remote: upstream.remote, name: upstream.branch } });
}

/**
 * `Open on GitHub` for commit `oid`, in the active remote's repository: only when the
 * active remote is a GitHub one (the core opens a commit there and nowhere else).
 */
export function commitOpen(bench: Workbench, oid: string): Action | null {
  const refs = bench.refs();
  const active = refs?.active_remote ?? null;
  if (active === null || !isGithubRemote(refs, active)) return null;
  return openAction(bench, { Commit: { oid } });
}
