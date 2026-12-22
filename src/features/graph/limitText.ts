/**
 * What the interface says about the commit limit: a graph holds at most the newest N
 * commits of a repository (N from the settings), with N in the person's number format.
 */

/** `n` as the person's locale writes numbers ("1,000" in English). */
export function commitCount(n: number): string {
  return n.toLocaleString();
}

/** The line below the last row of a graph cut at its limit of `n` commits. */
export function endLine(n: number): string {
  return `Showing the newest ${commitCount(n)} commits. Change the limit in Settings.`;
}

/** The notice for a commit asked for that is older than the `n` commits loaded. */
export function olderThanLoaded(n: number): string {
  return `That commit is older than the newest ${commitCount(n)} commits loaded. Raise the limit in Settings to show it.`;
}
