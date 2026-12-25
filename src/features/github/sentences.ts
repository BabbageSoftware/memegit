/**
 * Sentences of the GitHub sign-in that several surfaces show: the GitHub section, the
 * `GitHub` tab of Add a remote, and the create and fork dialogs. A module of its own, so a
 * surface that shows one does not load the section or the connect dialog for it.
 */
import { oneLine } from "../oplog/text";

/** This build has no GitHub sign-in set up, so no account can be connected. */
export const NOT_SET_UP = "GitHub sign-in is not set up in this build.";
/** A connected account whose sign-in lacks the permission to list repositories: `Connect again` follows it. */
export const CANNOT_LIST = "memegit cannot list your repositories yet.";

/** `owner/repo on GitHub`: the repository an address or a choice names, shown as repository text. */
export const onGithub = (owner: string, repo: string) => `${oneLine(`${owner}/${repo}`)} on GitHub`;
