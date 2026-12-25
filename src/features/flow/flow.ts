/**
 * What the interface derives from the references' git flow settings (`Refs.flow`): whether
 * git flow is ready, what kind a branch is, the flow branches, and the words the set up and
 * start dialogs say before anything is sent. The core decides the state; nothing here reads
 * Git's configuration.
 */
import type { Flow, FlowKind, Refs_Serialize } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";

/** Each kind as the words name it: `Start a feature…`, `Finish release NAME…`. */
export const KIND_WORD: Record<FlowKind, "feature" | "release" | "hotfix"> = { Feature: "feature", Release: "release", Hotfix: "hotfix" };

/** The three kinds, in the order menus, the palette and the prefixes list them. */
export const KINDS: FlowKind[] = ["Feature", "Release", "Hotfix"];

/** The repository's git flow settings; null when neither branch key is set. */
export function flowOf(refs: Refs_Serialize | null): Flow | null {
  return refs?.flow ?? null;
}

/** Set up: both branches exist and differ, the prefixes will do. */
export function ready(flow: Flow | null): flow is Flow {
  return flow?.state === "Ready";
}

/** The branch the settings name that does not exist, or null. */
export function missingBranch(flow: Flow | null): string | null {
  const state = flow?.state;
  return typeof state === "object" && state !== null && "MissingBranch" in state ? state.MissingBranch : null;
}

/** The prefix of `kind`'s branches. */
export function prefixOf(flow: Flow, kind: FlowKind): string {
  return kind === "Feature" ? flow.feature : kind === "Release" ? flow.release : flow.hotfix;
}

/**
 * What kind `branch` is, and its name after the prefix; null unless git flow is ready, and
 * never for the production or the development branch, whatever the prefixes.
 */
export function kindOf(flow: Flow | null, branch: string): { kind: FlowKind; name: string } | null {
  if (!ready(flow)) return null;
  if (branch === flow.production || branch === flow.development) return null;
  for (const kind of KINDS) {
    const prefix = prefixOf(flow, kind);
    if (branch.startsWith(prefix) && branch.length > prefix.length) return { kind, name: branch.slice(prefix.length) };
  }
  return null;
}

/** The local feature, release and hotfix branches, in the references' order. */
export function flowBranches(refs: Refs_Serialize | null): { branch: string; kind: FlowKind; name: string }[] {
  const flow = flowOf(refs);
  return (refs?.locals ?? []).flatMap((b) => {
    const k = kindOf(flow, b.name);
    return k ? [{ branch: b.name, ...k }] : [];
  });
}

/** Set up waits for a first commit. */
export const FIRST_COMMIT = "Make a first commit before setting up git flow.";
/** Said under the development field when it names the production branch; nothing is sent. */
export const SAME_BRANCH = "The production and development branches must be two different branches.";
/** Said under a feature, release or hotfix prefix left empty; nothing is sent. The version tag prefix may be empty. */
export const EMPTY_PREFIX = "A prefix cannot be empty.";

/**
 * The branch the set up dialog offers as production when the settings name none: `main`,
 * `master`, the current branch, else the first local branch; empty with no local branch.
 */
export function defaultProduction(refs: Refs_Serialize | null): string {
  const locals = refs?.locals ?? [];
  const has = (n: string) => locals.some((b) => b.name === n);
  const head = refs?.head;
  const current = head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
  if (has("main")) return "main";
  if (has("master")) return "master";
  if (current !== null && has(current)) return current;
  return locals[0]?.name ?? "";
}

/**
 * Where a development branch that does not exist is created from: the active remote's
 * branch of that name when there is one, else the production branch. Null when it exists.
 */
export function developmentStart(refs: Refs_Serialize | null, development: string, production: string): { start: string; label: string } | null {
  if (refs?.locals.some((b) => b.name === development)) return null;
  const active = refs?.active_remote ?? null;
  const remote = active !== null ? `${active}/${development}` : null;
  if (remote !== null && refs?.remotes.some((r) => r.name === remote)) return { start: `refs/remotes/${remote}`, label: remote };
  return { start: `refs/heads/${production}`, label: production };
}

/**
 * Why `kind`'s branch `branch` (with version `value`) cannot be started, known before sending; or null.
 * The sentence holds branch and tag names through `oneLine`; the start dialog shows it through
 * `visibleText`.
 */
export function startRefusal(refs: Refs_Serialize | null, flow: Flow, kind: FlowKind, branch: string, value: string): string | null {
  if (kind !== "Feature") {
    const open = flowBranches(refs).find((b) => b.kind === kind);
    if (open) return `Finish ${oneLine(open.branch)} first: git flow keeps one ${KIND_WORD[kind]} open at a time.`;
  }
  if (value === "") return null;
  if (refs?.locals.some((b) => b.name === branch)) return `A branch named ${oneLine(branch)} exists.`;
  if (kind !== "Feature") {
    const tag = flow.version_tag + value;
    if (refs?.tags.some((t) => t.name === tag)) return `Tag ${oneLine(tag)} exists already.`;
  }
  return null;
}

/** Said, not refused, when `base` is behind its configured upstream; or null. Names go through `oneLine`. */
export function behindNote(refs: Refs_Serialize | null, base: string): string | null {
  const b = refs?.locals.find((l) => l.name === base);
  if (!b || b.upstream === null || b.behind <= 0) return null;
  const commits = b.behind === 1 ? "1 commit" : `${b.behind} commits`;
  return `${oneLine(base)} is ${commits} behind ${oneLine(b.upstream)}. Pull it first if this should start from the newest ${oneLine(base)}.`;
}
