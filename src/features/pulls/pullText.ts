/**
 * Every sentence of the pull request chips, the Create pull request dialog, its entries,
 * the notices after a create and its failures, verbatim. The chip and the dialog take
 * their words from here. A name from the repository (a branch, a
 * remote) is put in a sentence on one line (`oneLine`), so it can never add lines or
 * reorder what is around it; a number is a whole number the core kept.
 */
import { oneLine } from "../oplog/text";

// Entries.
/** The entry on the palette and on the current branch's menu, with an able account (or before the first answer). */
export const CREATE_ENTRY = "Create pull request…";
/** The entry on another branch's menu: CURRENT into THIS. */
export const createFromInto = (current: string, target: string) => `Create pull request from ${oneLine(current)} into ${oneLine(target)}…`;
/** The entry with no account signed in: it opens the sign-in dialog. */
export const SIGN_IN_ENTRY = "Sign in to GitHub to create pull requests…";
/** The entry with an account that lacks the permission: it opens the sign-in dialog. */
export const CONNECT_AGAIN_ENTRY = "Connect GitHub again to create pull requests…";

// Reasons an entry is disabled.
/** HEAD is on no branch with commits. */
export const CHECK_OUT_FIRST = "Check out a branch first.";
/** The branch's remote (its upstream's, else the active remote) is missing or not on `github.com`. */
export const NOT_GITHUB = "This branch's remote is not a GitHub repository.";

// The dialog.
/** The dialog's heading. */
export const DIALOG_TITLE = "Create pull request";
/** The label over the current branch's name. */
export const FROM = "From";
/** The label of the target branch's picker. */
export const INTO = "Into";
/** The label of the title field. */
export const TITLE = "Title";
/** The label of the description field. */
export const DESCRIPTION = "Description";
/** The label of the reviewers' picker. */
export const REVIEWERS = "Reviewers";
/** The label of the assignees' picker. */
export const ASSIGNEES = "Assignees";
/** The label of the labels' picker. */
export const LABELS = "Labels";
/** The label of the draft checkbox. */
export const DRAFT = "Draft";
/** The reviewers' field placeholder. */
export const ADD_REVIEWERS = "Add reviewers…";
/** The assignees' field placeholder. */
export const ADD_ASSIGNEES = "Add assignees…";
/** The labels' field placeholder. */
export const ADD_LABELS = "Add labels…";
/** Under From, when the branch on the remote has another name. */
export const asOn = (name: string, remote: string) => `as ${oneLine(name)} on ${oneLine(remote)}`;
/** A picker whose list is still on its way. */
export const LOADING = "Loading…";
/** The reviewers' picker when its list failed and none is kept. */
export const COULD_NOT_LOAD_REVIEWERS = "Could not load the reviewers.";
/** The assignees' picker when its list failed and none is kept. */
export const COULD_NOT_LOAD_ASSIGNEES = "Could not load the assignees.";
/** The labels' picker when its list failed and none is kept. */
export const COULD_NOT_LOAD_LABELS = "Could not load the labels.";
/** A failed picker's button: asks for its list once more. */
export const TRY_AGAIN = "Try again";
/** A picker list's last line when the core cut the list at 1,000. */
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
/** Closes while idle, cancels a push while it runs. */
export const CANCEL = "Cancel";
/** The button when nothing is pushed first. */
export const CREATE = "Create pull request";
/** The button when the branch is pushed first. */
export const PUSH_AND_CREATE = "Push and create pull request";
/** The button while the push runs. */
export const PUSHING = "Pushing…";
/** The button while the requests to GitHub run. */
export const CREATING = "Creating…";

// After creating.
/** The notice when pull request `n` was created with everything asked for. */
export const created = (n: number) => `Pull request #${n} created.`;
/** Created, but GitHub refused the assignees and labels; the notice stays. */
export const createdButAssigneesAndLabels = (n: number) => `Pull request #${n} was created, but its assignees and labels could not be set.`;
/** Created, but GitHub refused the reviewers; the notice stays. */
export const createdButReviewers = (n: number) => `Pull request #${n} was created, but its reviewers could not be requested.`;
/** Created, but GitHub refused the reviewers, assignees and labels; the notice stays. */
export const createdButAll = (n: number) => `Pull request #${n} was created, but its reviewers, assignees and labels could not be set.`;
/** GitHub said it is open but its answer could not be read; the notice stays. */
export const openButUnreadable = (n: number) => `Pull request #${n} is open, but GitHub's answer could not be read. Check it on GitHub.`;
/** The notice's action: opens the pull request in the browser. */
export const OPEN_ON_GITHUB = "Open on GitHub";
/** The commands' refusal when the branch or remote moved since the dialog opened (written by the commands; here so the words have one home). */
export const CHANGED = "The branch or the remote changed. Open the dialog again.";

// Failures.
/** The core's refusal when one from BRANCH into TARGET is open; the failures below are the core's sentences too, here so the words have one home. */
export const alreadyOpen = (branch: string, target: string) => `A pull request from ${oneLine(branch)} into ${oneLine(target)} is already open.`;
/** GitHub refused it: BRANCH has nothing TARGET lacks. */
export const noCommits = (branch: string, target: string) => `${oneLine(branch)} has no commits that ${oneLine(target)} lacks.`;
/** GitHub refused a draft in this repository. */
export const NO_DRAFTS = "This repository does not take draft pull requests. Untick Draft and try again.";
/** GitHub does not have TARGET. */
export const targetNotOnGithub = (target: string) => `${oneLine(target)} is not a branch on GitHub. Fetch, then choose again.`;
/** GitHub does not have BRANCH. */
export const branchNotOnGithub = (branch: string) => `${oneLine(branch)} is not on GitHub. Push it, then try again.`;
/** Any other refusal of GitHub's: its own text is never shown. */
export const REFUSED = "GitHub refused the pull request.";
/** GitHub no longer takes the sign-in; `createPull` matches it to learn the account is lost (it holds no name). */
export const SIGN_IN_AGAIN = "Sign in to GitHub again.";
/** GitHub forbade it: an organization's approval or the account's access. */
export const NOT_ALLOWED =
  "GitHub did not allow this. The repository's organization may need to approve GitPerseus, or your account may not have access.";
/** GitHub's rate limit. */
export const RATE_LIMITED = "GitHub's request limit is reached. Try again later.";
/** GitHub could not be reached. */
export const UNREACHABLE = "Could not reach GitHub. Try again.";

// The chip.
/** A chip's text: `#N`, or `#N draft`. */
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
/** The operation log's line for a create. */
export const logLine = (branch: string, target: string) => `Create pull request ${oneLine(branch)} into ${oneLine(target)}`;
/** The operation log's output for a create: the number. */
export const logOutput = (n: number) => `#${n}`;

/** A create refused after its dialog closed (its tab closed): the core's sentence, under the repository's name. */
export function refusedIn(repository: string, message: string): string {
  return `Creating the pull request in ${oneLine(repository)} was refused. ${message}`;
}
