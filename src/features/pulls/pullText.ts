/**
 * Every sentence the pull requests design shows, verbatim: its "Exact words", Part 2,
 * Part 3 and Part 4 (`docs/superpowers/specs/2026-12-24-pull-requests-design.md`). The
 * chip and the dialog take their words from here. A name from the repository (a branch, a
 * remote) is put in a sentence on one line (`oneLine`), so it can never add lines or
 * reorder what is around it; a number is a whole number the core kept.
 */
import { oneLine } from "../oplog/text";

// Entries.
export const CREATE_ENTRY = "Create pull request…";
/** The entry on another branch's menu: CURRENT into THIS. */
export const createFromInto = (current: string, target: string) => `Create pull request from ${oneLine(current)} into ${oneLine(target)}…`;
export const SIGN_IN_ENTRY = "Sign in to GitHub to create pull requests…";
export const CONNECT_AGAIN_ENTRY = "Connect GitHub again to create pull requests…";

// Reasons an entry is disabled.
export const CHECK_OUT_FIRST = "Check out a branch first.";
export const NOT_GITHUB = "This branch's remote is not a GitHub repository.";

// The dialog.
export const DIALOG_TITLE = "Create pull request";
export const FROM = "From";
export const INTO = "Into";
export const TITLE = "Title";
export const DESCRIPTION = "Description";
export const REVIEWERS = "Reviewers";
export const ASSIGNEES = "Assignees";
export const LABELS = "Labels";
export const DRAFT = "Draft";
export const ADD_REVIEWERS = "Add reviewers…";
export const ADD_ASSIGNEES = "Add assignees…";
export const ADD_LABELS = "Add labels…";
/** Under From, when the branch on the remote has another name. */
export const asOn = (name: string, remote: string) => `as ${oneLine(name)} on ${oneLine(remote)}`;
export const LOADING = "Loading…";
export const COULD_NOT_LOAD_REVIEWERS = "Could not load the reviewers.";
export const COULD_NOT_LOAD_ASSIGNEES = "Could not load the assignees.";
export const COULD_NOT_LOAD_LABELS = "Could not load the labels.";
export const TRY_AGAIN = "Try again";
export const SHOWING_FIRST = "Showing the first 1,000.";
/** The line above the buttons: the branch is not on its remote (the one pull requests belong to). */
export const notOnRemote = (remote: string) => `This branch is not on ${oneLine(remote)} yet. It is pushed first.`;
/** The line above the buttons: the branch is `n` commits ahead of REMOTE/NAME. */
export const aheadOf = (n: number, remote: string, name: string) =>
  n === 1
    ? `This branch is 1 commit ahead of ${oneLine(remote)}/${oneLine(name)}. It is pushed first.`
    : `This branch is ${n} commits ahead of ${oneLine(remote)}/${oneLine(name)}. They are pushed first.`;
/** The line above the buttons: behind or diverged; the button is disabled. */
export const diverged = (remote: string, name: string) =>
  `This branch and ${oneLine(remote)}/${oneLine(name)} have diverged. Pull or push it yourself first.`;
/** The line above the buttons: the core could not compare the two; nothing is pushed first, and the button stays enabled. */
export const NOT_COMPARED =
  "Could not compare the branch with the branch it pushes to, so nothing is pushed first. Push the branch yourself if it has new commits.";
export const CANCEL = "Cancel";
export const CREATE = "Create pull request";
export const PUSH_AND_CREATE = "Push and create pull request";
export const PUSHING = "Pushing…";
export const CREATING = "Creating…";

// After creating.
export const created = (n: number) => `Pull request #${n} created.`;
export const createdButAssigneesAndLabels = (n: number) => `Pull request #${n} was created, but its assignees and labels could not be set.`;
export const createdButReviewers = (n: number) => `Pull request #${n} was created, but its reviewers could not be requested.`;
export const createdButAll = (n: number) => `Pull request #${n} was created, but its reviewers, assignees and labels could not be set.`;
export const openButUnreadable = (n: number) => `Pull request #${n} is open, but GitHub's answer could not be read. Check it on GitHub.`;
export const OPEN_ON_GITHUB = "Open on GitHub";
export const CHANGED = "The branch or the remote changed. Open the dialog again.";

// Failures (Part 4).
export const alreadyOpen = (branch: string, target: string) => `A pull request from ${oneLine(branch)} into ${oneLine(target)} is already open.`;
export const noCommits = (branch: string, target: string) => `${oneLine(branch)} has no commits that ${oneLine(target)} lacks.`;
export const NO_DRAFTS = "This repository does not take draft pull requests. Untick Draft and try again.";
export const targetNotOnGithub = (target: string) => `${oneLine(target)} is not a branch on GitHub. Fetch, then choose again.`;
export const branchNotOnGithub = (branch: string) => `${oneLine(branch)} is not on GitHub. Push it, then try again.`;
export const REFUSED = "GitHub refused the pull request.";
export const SIGN_IN_AGAIN = "Sign in to GitHub again.";
export const NOT_ALLOWED =
  "GitHub did not allow this. The repository's organization may need to approve memegit, or your account may not have access.";
export const RATE_LIMITED = "GitHub's request limit is reached. Try again later.";
export const UNREACHABLE = "Could not reach GitHub. Try again.";

// The chip.
export const chip = (n: number, draft: boolean) => (draft ? `#${n} draft` : `#${n}`);
/** The last chip, past three: `+N`. */
export const more = (n: number) => `+${n}`;
/** What `+N` says to a screen reader. */
export const moreSpoken = (n: number) => (n === 1 ? "1 more pull request" : `${n} more pull requests`);
/** A chip's name for a screen reader, and its tip's first line. */
export const openTip = (n: number) => `Open pull request #${n} on GitHub`;
/** The tip's second line, when the base is known. */
export const into = (target: string) => `into ${oneLine(target)}`;

// The operation log (written by the core; here so the words have one home).
export const logLine = (branch: string, target: string) => `Create pull request ${oneLine(branch)} into ${oneLine(target)}`;
export const logOutput = (n: number) => `#${n}`;

/** A create refused after its dialog closed (its tab closed): the core's sentence, under the repository's name. */
export function refusedIn(repository: string, message: string): string {
  return `Creating the pull request in ${oneLine(repository)} was refused. ${message}`;
}
