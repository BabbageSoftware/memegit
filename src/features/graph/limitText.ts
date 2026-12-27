/**
 * What the interface says about the commit limit and the graph's scope: a graph holds at
 * most the newest N commits of a repository (N from the settings), with N in the
 * person's number format, and shows all of them, those of the current branch, or the
 * person's own (`GraphScope`). N is always the limit the graph was built with, never its
 * number of rows: in Mine the two differ.
 */
import type { GraphMatches, GraphScope } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";

/** The chips above the graph, in their order, each with its palette action's id and label. */
export const SCOPES: { scope: GraphScope; label: string; action: { id: string; label: string } }[] = [
  { scope: "All", label: "All", action: { id: "view.scope.all", label: "Graph: show all commits" } },
  { scope: "CurrentBranch", label: "Current branch", action: { id: "view.scope.branch", label: "Graph: show current branch" } },
  { scope: "Mine", label: "Mine", action: { id: "view.scope.mine", label: "Graph: show my commits" } },
];

/** Why Mine cannot be chosen: Git has no `user.email` for the repository. */
export const NO_EMAIL = "Set user.email in Git to see your commits.";

/** The notice when the scope changed to All to show a commit it left out. */
export const SHOWING_ALL = "Showing all commits to show this one.";

/** `n` as the person's locale writes numbers ("1,000" in English). */
export function commitCount(n: number): string {
  return n.toLocaleString();
}

/**
 * The line below the last row of a graph in `scope` cut at its limit of `limit` commits;
 * `raised` when that limit is the tab's, raised for this session above the one in Settings
 * (a new limit in Settings replaces it, so the advice stays true).
 */
export function endLine(scope: GraphScope, limit: number, raised = false): string {
  const n = commitCount(limit);
  const tab = raised ? ", loaded for this tab" : "";
  switch (scope) {
    case "CurrentBranch":
      return `Showing the newest ${n} commits of this branch${tab}. Change the limit in Settings.`;
    case "Mine":
      return `Showing your commits among the newest ${n}${tab}. Change the limit in Settings.`;
    default:
      return `Showing the newest ${n} commits${tab}. Change the limit in Settings.`;
  }
}

/**
 * What a complete Mine graph with no rows says: none of the commits walked (the newest
 * `limit` when the history was cut) has `email` as its author's.
 */
export function noneMine(limit: number, truncated: boolean, email: string): string {
  const who = `Git knows you as ${oneLine(email)}.`;
  return truncated ? `None of the newest ${commitCount(limit)} commits are yours. ${who}` : `No commits here are yours. ${who}`;
}

/** The notice for a commit asked for that is older than the `n` commits loaded. */
export function olderThanLoaded(n: number): string {
  return `That commit is older than the newest ${commitCount(n)} commits loaded. Raise the limit in Settings to show it.`;
}

/**
 * What the search count adds for the commits searched in a narrow scope, naming the
 * `limit` the graph was built with when the history was cut; nothing in All, whose
 * count says the newest commits searched itself.
 */
export function searchWhere(scope: GraphScope, truncated: boolean, limit: number): string {
  switch (scope) {
    case "CurrentBranch":
      return truncated ? ` in the newest ${commitCount(limit)} commits of this branch` : " in this branch";
    case "Mine":
      return truncated ? ` in your commits among the newest ${commitCount(limit)}` : " in your commits";
    default:
      return "";
  }
}

/**
 * The palette's Commits heading: the scope searched when it is not All, as the search count
 * (`searchWhere`) names it, and the newest commits searched when the history was cut, in every
 * scope (in a narrow scope N is the limit the graph was built with).
 */
export function commitsHeading(m: Pick<GraphMatches, "scope" | "truncated" | "capped" | "limit" | "searched">): string {
  switch (m.scope) {
    case "CurrentBranch":
      return m.truncated ? `Commits in the newest ${commitCount(m.limit)} commits of this branch` : "Commits in this branch";
    case "Mine":
      return m.truncated ? `Your commits among the newest ${commitCount(m.limit)}` : "Your commits";
    default:
      // Capped, `searched` is where the search stopped, not the commits the graph holds.
      return m.truncated && !m.capped ? `Commits in the newest ${commitCount(m.searched)} commits` : "Commits";
  }
}
