/**
 * The app's one way to show a failure: `notifyError` adds a notice, `<Notices />`
 * (mounted once by the app) shows them until dismissed.
 *
 * Git's output can contain anything, so `message` and `detail` are shown as text only,
 * never as HTML, with their line breaks kept; long output scrolls inside its notice.
 * The same failure reported again while it is still shown is not added twice, and only
 * the latest {@link MAX_NOTICES} are kept.
 *
 * A failure of a Git command carries the id of its operation log entry (`log_entry`):
 * its notice links to that entry, which opens the bottom panel on the operation log
 * with the entry marked. If the log no longer keeps it, the link says so instead.
 *
 * A notice may carry one action the person can take about it (`NoticeAction`), shown as
 * a button on it: a rejected push offers "Force push…" this way, so nothing opens by
 * itself. An action belongs to a repository; its notices go when that tab is forgotten.
 *
 * `notifyInfo` shows information that is not a failure (normal behaviour the person
 * should know about) the way the startup notices are shown: as a status, announced
 * politely, outside the list of errors, until dismissed.
 *
 * `checkShellEnv` asks the core once per run whether Git runs without the login shell's
 * environment; if so, an informational notice says so until dismissed.
 * `checkPromptHelper` does the same for Git being unable to ask for passwords in this run
 * (the askpass helper is missing). `checkStartupNotices` asks both.
 */
import { useSyncExternalStore, type ReactNode } from "react";
import { commands, type CoreError, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { entryMissing, showLogEntry, useBottomPanel } from "../layout/panelState";
import { visibleText } from "./text";

/** How many notices are kept at once; the oldest go first. */
export const MAX_NOTICES = 5;

/** Something the person can do about a notice: a button on it. */
export type NoticeAction = {
  label: string;
  /** The repository it acts on (its notice goes with its tab), or null for none. */
  repoId: RepoId | null;
  /** Runs when pressed; `dismiss` removes the notice. */
  run: (dismiss: () => void) => void;
};

type Notice = { id: number; error: CoreError; logEntry: number | null; action: NoticeAction | null };

let notices: Notice[] = [];
/** Informational notices, oldest first; see `notifyInfo`. */
let infos: { id: number; message: string }[] = [];
let nextId = 1;
const listeners = new Set<() => void>();

/** Why Git runs without the login shell's environment, while that notice is shown. */
let shellEnv: string | null = null;
let shellEnvAsked = false;
let helperMissing: string | null = null;
let helperAsked = false;

function set(next: Notice[]) {
  notices = next;
  for (const l of [...listeners]) l();
}

/**
 * Shows `err`'s message and, when present, its detail and a link to its operation log
 * entry. The same failure again links to its newest entry.
 */
export function notifyError(err: CoreError, action: NoticeAction | null = null): void {
  const detail = err.detail ?? null;
  const logEntry = typeof err.log_entry === "number" ? err.log_entry : null;
  const same = notices.find((n) => n.error.message === err.message && (n.error.detail ?? null) === detail);
  if (same) {
    const newer = { ...same, logEntry: logEntry ?? same.logEntry, action: action ?? same.action };
    if (newer.logEntry !== same.logEntry || newer.action !== same.action) set(notices.map((n) => (n === same ? newer : n)));
    return;
  }
  set([...notices, { id: nextId++, error: { kind: err.kind, message: err.message, detail }, logEntry, action }].slice(-MAX_NOTICES));
}

/**
 * Shows `message` as information, not as an error: polite, outside the errors list,
 * until dismissed. The same message again while it is shown is not added twice; only the
 * latest {@link MAX_NOTICES} are kept.
 */
export function notifyInfo(message: string): void {
  if (infos.some((i) => i.message === message)) return;
  infos = [...infos, { id: nextId++, message }].slice(-MAX_NOTICES);
  set([...notices]);
}

/** Whether a notice with `action` (the same object) is shown. */
export function hasNoticeWith(action: NoticeAction): boolean {
  return notices.some((n) => n.action === action);
}

/** Removes the notice with `action` (the same object), if it is shown: its offer no longer holds. */
export function withdrawNotice(action: NoticeAction): void {
  if (hasNoticeWith(action)) set(notices.filter((n) => n.action !== action));
}

/** Removes the notices whose action acts on repository `repoId` (its tab has gone). */
export function forgetNotices(repoId: RepoId): void {
  if (notices.some((n) => n.action?.repoId === repoId)) set(notices.filter((n) => n.action?.repoId !== repoId));
}

/** Removes every notice. */
export function clearNotices(): void {
  infos = [];
  set([]);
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
      shellEnv = reason;
      set([...notices]);
    },
    (e) => notifyError(toCoreError(e)),
  );
}

export function checkPromptHelper(): Promise<void> {
  if (helperAsked) return Promise.resolve();
  helperAsked = true;
  return commands.promptHelperMissing().then(
    (reason) => {
      if (reason === null) return;
      helperMissing = reason;
      set([...notices]);
    },
    (e) => notifyError(toCoreError(e)),
  );
}

/** The informational notices asked for once at startup. */
export function checkStartupNotices(): Promise<void> {
  return Promise.all([checkShellEnv(), checkPromptHelper()]).then(() => undefined);
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function Notices() {
  const shown = useSyncExternalStore(subscribe, () => notices);
  return (
    <>
      {shellEnv !== null && (
        <StartupNotice
          reason={shellEnv}
          onDismiss={() => {
            shellEnv = null;
            set([...notices]);
          }}
        >
          memegit could not read your login shell’s environment, so Git commands run with the environment memegit was
          started with. Hooks, credential helpers and signing programs may not find their tools.
        </StartupNotice>
      )}
      {helperMissing !== null && (
        <StartupNotice
          reason={helperMissing}
          onDismiss={() => {
            helperMissing = null;
            set([...notices]);
          }}
        >
          Git cannot ask you for a password or passphrase in this run, so a command that needs one fails. A credential
          helper or an SSH agent that already holds the key still works.
        </StartupNotice>
      )}
      {infos.map(({ id, message }) => (
        <StartupNotice
          key={id}
          onDismiss={() => {
            infos = infos.filter((i) => i.id !== id);
            set([...notices]);
          }}
        >
          {visibleText(message)}
        </StartupNotice>
      ))}
      {shown.length > 0 && <ErrorList shown={shown} />}
    </>
  );
}

/** The login shell's environment could not be read: what that means, in plain words. */
/** An informational notice, with the core's reason if it gave one, until dismissed. */
function StartupNotice({ reason, onDismiss, children }: { reason?: string; onDismiss: () => void; children: ReactNode }) {
  return (
    <div role="status" className="flex shrink-0 items-start gap-2 border-b border-line bg-surface px-3 py-1 text-sm">
      <div className="min-w-0 flex-1">
        <p>{children}</p>
        {reason !== undefined && (
          <p className="mt-1 max-h-20 overflow-auto text-xs break-words whitespace-pre-wrap text-fg-muted">
            <bdi>{visibleText(reason)}</bdi>
          </p>
        )}
      </div>
      <button
        aria-label="Dismiss"
        className="shrink-0 rounded px-1.5 hover:bg-bg"
        onClick={onDismiss}
      >
        ×
      </button>
    </div>
  );
}

/**
 * Opens the operation log on entry `seq` if the log still keeps it. If not, the link
 * says so and the bottom panel is left as it is.
 */
function followLink(seq: number) {
  commands.oplogList().then(
    (kept) => (kept.some((e) => e.seq === seq) ? showLogEntry(seq) : entryMissing(seq)),
    (e) => notifyError(toCoreError(e)),
  );
}

function ErrorList({ shown }: { shown: Notice[] }) {
  const { missing } = useBottomPanel();
  return (
    <ul aria-label="Errors" className="flex shrink-0 flex-col gap-px border-b border-line text-sm">
      {shown.map(({ id, error, logEntry, action }) => (
        <li key={id} role="alert" className="flex items-start gap-2 bg-surface px-3 py-1">
          <div className="min-w-0 flex-1">
            <p className="max-h-24 overflow-y-auto break-words whitespace-pre-wrap text-danger">{visibleText(error.message)}</p>
            {error.detail && (
              <pre className="mt-1 max-h-40 overflow-auto font-mono text-xs break-words whitespace-pre-wrap text-fg-muted">
                {visibleText(error.detail)}
              </pre>
            )}
            {logEntry !== null &&
              (missing.has(logEntry) ? (
                <p className="mt-1 text-xs text-fg-muted">This command is no longer in the operation log.</p>
              ) : (
                <button className="mt-1 text-xs text-accent hover:underline" onClick={() => followLink(logEntry)}>
                  Show in operation log
                </button>
              ))}
            {action && (
              <button
                className="mt-1 block rounded border border-border px-2 py-0.5 text-xs hover:bg-bg"
                onClick={() => action.run(() => set(notices.filter((n) => n.id !== id)))}
              >
                {action.label}
              </button>
            )}
          </div>
          <button
            aria-label="Dismiss"
            className="shrink-0 rounded px-1.5 hover:bg-bg"
            onClick={() => set(notices.filter((n) => n.id !== id))}
          >
            ×
          </button>
        </li>
      ))}
    </ul>
  );
}
