/**
 * The app's one way to tell the person something: `notifyError` for a failure,
 * `notifyInfo` for information that is not one. Both are thin calls into the
 * notifications store (`notify/store.ts`), which the toasts, the status bar and the inbox
 * show; `Notices` is the toasts (`notify/Toasts.tsx`), mounted once by the app.
 *
 * Git's output can contain anything, so `message` and `detail` are shown as text only,
 * never as HTML. The same failure reported again while it is unread is not added twice:
 * it is counted and raised again.
 *
 * A failure of a Git command carries the id of its operation log entry (`log_entry`):
 * its card links to that entry, which opens the bottom panel on the operation log
 * with the entry marked. If the log no longer keeps it, the link says so instead.
 *
 * A notice may carry one action the person can take about it (`NoticeAction`), shown as
 * a button on it: a rejected push offers "Force push…" this way. Its question also opens by
 * itself while the refused repository's tab is shown (`remotes/push.ts`), and the button stays
 * the way back to it. An action belongs to a repository; its button goes when that tab is
 * forgotten.
 * A failure of the kind `SignInFailed` (the GitHub sign-in could not answer a run) always
 * offers `Connect…`, which opens the Connect dialog: that is what its sentence asks for. Any
 * other offer stays beside it (a clone's "Edit and try again…", so the address is not typed
 * again). A failure that carries an access finding (a GitHub remote GitPerseus's sign-in cannot
 * reach, `github/access.ts`) is shown with the finding's headline, its reason and Git's own
 * words, and the finding's button first (`Connect…` or the caller's offer beside it).
 *
 * `checkShellEnv` asks the core once per run whether Git runs without the login shell's
 * environment; if so, an informational notice says so and does not leave by itself.
 * `checkPromptHelper` does the same for Git being unable to ask for passwords in this run
 * (the askpass helper is missing). `checkStartupNotices` asks both.
 */
import { commands, type CoreError, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import {
  addNotification,
  clearAll,
  forgetRepo,
  hasAction,
  withdrawAction,
  type NoticeAction,
} from "../notify/store";
import { accessNotices } from "../github/access";
import { connectAction } from "../github/connect";

export { Toasts as Notices } from "../notify/Toasts";
export type { NoticeAction } from "../notify/store";

/** Set once `checkShellEnv` has asked, so it asks the core only once per run (the stage measurement script asks too). */
let shellEnvAsked = false;
/** Set once `checkPromptHelper` has asked, so the core is asked once per run. */
let helperAsked = false;

/**
 * Shows `err`'s message and, when present, its detail and a link to its operation log
 * entry. The same failure again links to its newest entry.
 */
export function notifyError(err: CoreError, action: NoticeAction | null = null): void {
  const logEntry = typeof err.log_entry === "number" ? err.log_entry : null;
  // A sign-in failure always offers Connect…; an offer of the caller's stays beside it.
  const signIn = err.kind === "SignInFailed";
  const offer = signIn ? connectAction() : action;
  // One notice per remote with an access finding, each with its own button.
  const access = accessNotices(err, (e) => notifyError(e));
  if (access.length > 0) {
    for (const a of access) {
      addNotification({ kind: "error", message: a.message, detail: a.detail, logEntry, action: a.action, also: a.also ?? offer });
    }
    return;
  }
  const also = signIn ? action : null;
  addNotification({ kind: "error", message: err.message, detail: err.detail ?? null, logEntry, action: offer, also });
}

/**
 * Shows `message` as information, not as an error: announced politely, leaving by itself.
 * The same message again while it is unread is not added twice. With `action`, its button
 * is on it and it stays until dismissed: an offer does not leave by itself. With `repoId`,
 * it is about that repository's view (the graph's): named under it, and its card shows only
 * while that tab is the active one.
 */
export function notifyInfo(message: string, action: NoticeAction | null = null, repoId: RepoId | null = null): void {
  addNotification({ kind: "info", message, detail: null, action, leaves: action === null, repoId, whileShown: repoId !== null });
}

/** Whether a notice still offers `action` (the same object). */
export function hasNoticeWith(action: NoticeAction): boolean {
  return hasAction(action);
}

/** `action`'s offer no longer holds: its button goes everywhere. */
export function withdrawNotice(action: NoticeAction): void {
  withdrawAction(action);
}

/** The buttons whose action acts on repository `repoId` go (its tab has gone). */
export function forgetNotices(repoId: RepoId): void {
  forgetRepo(repoId);
}

/** Removes every notice. */
export function clearNotices(): void {
  clearAll();
}

/** Information asked for at startup: it waits until dismissed, then in the inbox. */
function startupNotice(message: string, reason: string): void {
  addNotification({ kind: "info", message, detail: reason, leaves: false });
}

/**
 * Asks the core, once per run, whether the login shell's environment could not be
 * read; the core answers when its lookup has finished. A failure to ask is reported.
 */
export function checkShellEnv(): Promise<void> {
  if (shellEnvAsked) return Promise.resolve();
  shellEnvAsked = true;
  return commands.shellEnvFallback().then(
    (reason) => {
      if (reason === null) return;
      startupNotice(
        "GitPerseus could not read your login shell’s environment, so Git commands run with the environment GitPerseus was " +
          "started with. Hooks, credential helpers and signing programs may not find their tools.",
        reason,
      );
    },
    (e) => notifyError(toCoreError(e)),
  );
}

/**
 * Asks the core, once per run, whether Git cannot ask for a password or passphrase in this
 * run (`prompt_helper_missing`); if so, a startup notice says so with the core's reason. A
 * failure to ask is reported.
 */
export function checkPromptHelper(): Promise<void> {
  if (helperAsked) return Promise.resolve();
  helperAsked = true;
  return commands.promptHelperMissing().then(
    (reason) => {
      if (reason === null) return;
      startupNotice(
        "Git cannot ask you for a password or passphrase in this run, so a command that needs one fails. A credential " +
          "helper or an SSH agent that already holds the key still works.",
        reason,
      );
    },
    (e) => notifyError(toCoreError(e)),
  );
}

/** The informational notices asked for once at startup. */
export function checkStartupNotices(): Promise<void> {
  return Promise.all([checkShellEnv(), checkPromptHelper()]).then(() => undefined);
}
