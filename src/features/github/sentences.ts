/**
 * Sentences of the GitHub sign-in that several surfaces show: the GitHub section, the
 * `GitHub` tab of Add a remote, the create and fork dialogs, and an access finding's notice,
 * remote mark and menu item (`access.ts`). A module of its own, so a
 * surface that shows one does not load the section or the connect dialog for it.
 */
import type { AccessNote, Finding } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";

/** This build has no GitHub sign-in set up, so no account can be connected. */
export const NOT_SET_UP = "GitHub sign-in is not set up in this build.";
/** A connected account whose sign-in lacks the permission to list repositories: `Connect again` follows it. */
export const CANNOT_LIST = "GitPerseus cannot list your repositories yet.";

/** `owner/repo on GitHub`: the repository an address or a choice names, shown as repository text. */
export const onGithub = (owner: string, repo: string) => `${oneLine(`${owner}/${repo}`)} on GitHub`;

/** The button that opens GitPerseus's access page on GitHub: on a notice, the picker, and (with `…`) a menu. */
export const GRANT_ACCESS = "Grant access on GitHub";

/** The finding's button on the notice, and (with `…`) the remote's menu item. */
export function accessButton(finding: Finding): string {
  if (finding === "SignOnNeeded") return "Sign in to the organisation";
  if (finding === "ReadOnly") return "Open on GitHub";
  return GRANT_ACCESS;
}

/** The account a reason names: by its login when known, as repository text. */
function account(login: string | null | undefined): string {
  return login ? `your GitHub account ${oneLine(login)}` : "your GitHub account";
}

/**
 * The notice's headline for an access finding: `GitPerseus has no access to owner/name on
 * GitHub`, or for a push that may not push, `Your GitHub account, or GitPerseus's access, does
 * not allow pushing to owner/name` (GitHub may answer so for an organisation that has not
 * approved GitPerseus too).
 */
export function accessHeadline(note: AccessNote): string {
  const repo = oneLine(`${note.owner}/${note.name}`);
  return note.finding === "ReadOnly"
    ? `Your GitHub account, or GitPerseus's access, does not allow pushing to ${repo}`
    : `GitPerseus has no access to ${repo} on GitHub`;
}

/** The reason under the headline, one sentence per finding, naming the account when its login is known. */
export function accessReason(note: AccessNote): string {
  const who = account(note.login);
  const org = oneLine(note.owner);
  switch (note.finding) {
    case "NotVisible":
      return `GitHub does not show this repository to ${who}: it may not exist, the account may not have access to it, or its organisation has not approved GitPerseus.`;
    case "OrgNotApproved":
      return `GitHub refused GitPerseus access to ${oneLine(`${note.owner}/${note.name}`)}. If it belongs to an organisation, the organisation may need to approve GitPerseus: grant access if you own ${org}, or request it and wait for an owner of ${org} to approve it.`;
    case "SignOnNeeded":
      return `The organisation ${org} uses single sign-on: sign in to it with ${who} before GitPerseus can reach its repositories.`;
    case "ReadOnly":
      return `${who.charAt(0).toUpperCase()}${who.slice(1)} can read this repository but GitHub does not let GitPerseus push to it: the account may lack write access, or the repository's organisation may not have approved GitPerseus.`;
  }
}

/** The remote's mark's tip in the side panel: the headline, and where to act. */
export function accessTip(note: AccessNote): string {
  return `${accessHeadline(note)}\nOpen the remote's menu for ${accessButton(note.finding)}…`;
}

/** An old notice's button, once its finding is gone (a run worked, the remote or the account changed). */
export const accessGone = (note: AccessNote) =>
  `GitPerseus no longer finds an access problem with ${oneLine(`${note.owner}/${note.name}`)}. Fetch or push again to check.`;

/** The repository picker's line under the list, before its `Grant access on GitHub` button. */
export const MISSING_REPOSITORY = "Missing a repository? Its organisation may not have approved GitPerseus.";
