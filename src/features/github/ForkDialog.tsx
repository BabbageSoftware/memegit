/**
 * `Fork on GitHub…`: asks GitHub to fork remote `remote`'s repository into
 * the account, waits until the fork exists (the core waits up to 30 s) and adds it as a
 * remote. The active remote does not change.
 *
 * The field is the remote's name: the account's login (asked once when the dialog opens),
 * editable, refused while it is not a valid remote name or is taken, checked against the
 * remotes the references read lists, with no call to the core while typing. While GitHub
 * makes the fork the dialog says so, with `Cancel`, which stops the wait by the write's
 * operation id. How it ended, when not added (the fork still being made, the wait
 * stopped, a refusal), is the core's sentence, shown in the dialog with the field kept.
 * The fork runs as the repository's one write; once it is added, the dialog closes and the
 * fork is fetched straight away (`fetchAddedRemote`), its own operation.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { cancelWrite, useRunningWrite } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { fetchAddedRemote } from "../remotes/ops";
import { ConnectDialog } from "./ConnectDialog";
import { NOT_SET_UP } from "./sentences";
import { remoteNameProblem } from "./remoteName";
import { useGithubAccount } from "./NewRepositoryDialog";

/** Said while the core waits for GitHub to make the fork, beside `Cancel`. */
export const WAITING = "Waiting for GitHub to make the fork…";
/** Said with no account connected, beside `Connect…`. */
export const NOT_CONNECTED = "Connect to GitHub to fork repositories.";

/** What the fork dialog is opened with, from a GitHub remote's menu. */
type Props = {
  /** The repository's workbench: its remotes (for the name check) and the write gate. */
  bench: Workbench;
  /** The GitHub remote whose repository is forked. */
  remote: string;
  /** Closes the dialog: Cancel or Close while idle, or once the fork is added. */
  onClose: () => void;
};

/** The dialog's secondary buttons. */
const button = "rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";

/** The dialog forking `remote`'s repository; see the header. */
export function ForkDialog({ bench, remote, onClose }: Props) {
  const titleId = useId();
  const errorId = useId();
  const { account, reread } = useGithubAccount(false);
  const connected = account?.connected === true;
  const [typed, setTyped] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const running = useRunningWrite(bench.repoId);
  const busy = waiting ? null : busyText(running?.label ?? null);
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const name = typed ?? account?.login ?? "";
  const problem = remoteNameProblem(name, bench.refs()?.remote_names ?? []);
  const blocked = waiting || busy !== null || !connected || problem !== null;

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setWaiting(true);
    setOutcome(null);
    write(bench, `Forking ${oneLine(remote)} on GitHub`, (opId) => commands.githubFork(bench.repoId, remote, name, opId), () => alive.current).then(
      (r) => {
        if (alive.current) {
          setWaiting(false);
          if (r?.ok) onClose();
          else if (r) setOutcome(r.error.message);
        }
        // The fork added is fetched straight away, by the name the core added it under.
        if (r?.ok) void fetchAddedRemote(bench.repoId, r.value.remote);
      },
    );
  }

  const cancel = () => cancelWrite(bench.repoId, (e) => notifyError(toCoreError(e)));

  return (
    <Modal rank="dialog" initialFocus={() => input.current} onEscape={() => (waiting ? cancel() : onClose())}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Fork on GitHub
          </h2>
          <p className="text-xs text-fg-muted">
            Forks the repository of {oneLine(remote)} into your account and adds the fork as a remote. The active remote does not change.
          </p>
          {account !== null &&
            !connected &&
            (account.setUp ? (
              <div className="flex items-center gap-2">
                <span className="flex-1 text-xs text-fg-muted">{NOT_CONNECTED}</span>
                <button type="button" className={button} onClick={() => setConnecting(true)}>
                  Connect…
                </button>
              </div>
            ) : (
              <p className="text-xs text-fg-muted">{NOT_SET_UP}</p>
            ))}
          <div className="flex flex-col gap-1">
            <label className="flex flex-col gap-1">
              <span className="text-xs text-fg-muted">Remote name</span>
              <input
                ref={input}
                value={name}
                disabled={waiting}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                autoComplete="off"
                aria-describedby={problem && name !== "" ? errorId : undefined}
                onChange={(e) => {
                  setTyped(e.target.value);
                  setOutcome(null);
                }}
                className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
              />
            </label>
            {problem && (account !== null || typed !== null) && (
              <p id={errorId} className="select-text text-xs text-danger">
                {problem}
              </p>
            )}
          </div>
          {outcome && (
            <p role="alert" className="select-text text-xs break-words text-danger">
              {outcome}
            </p>
          )}
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex items-center justify-end gap-2">
            {waiting && (
              <span role="status" className="flex-1 text-xs text-fg-muted">
                {running?.cancelling ? "Cancelling…" : WAITING}
              </span>
            )}
            <button type="button" className={button} disabled={waiting && running?.cancelling === true} onClick={() => (waiting ? cancel() : onClose())}>
              {outcome && !waiting ? "Close" : "Cancel"}
            </button>
            <button
              type="submit"
              disabled={blocked}
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
            >
              Fork
            </button>
          </div>
          {connecting && (
            <ConnectDialog
              onConnected={() => {
                setConnecting(false);
                reread();
              }}
              onClose={() => setConnecting(false)}
            />
          )}
        </form>
      )}
    </Modal>
  );
}

export default ForkDialog;
