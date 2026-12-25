/**
 * `Start a feature`, `Start a release`, `Start a hotfix`: a name (a feature) or a version (a
 * release or hotfix), and under it, as it is typed, the branch it makes and where from. The
 * branch is made from the development branch (a hotfix: the production branch) and switched
 * to: the existing `Create branch and switch` step. Mounted while open only.
 *
 * What the references already tell is said under the field before anything is sent: a branch
 * of that name, a tag of that version, another release (or hotfix) still open. The core's own
 * refusal of the name is said there too, while the field stays as sent. A base branch behind
 * its upstream is said, not refused. Once the dialog is gone (cancelled, or withdrawn) a
 * refusal of the write it sent is shown as the usual notice.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type FlowKind } from "../../ipc/bindings";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine, visibleText } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { KIND_WORD, behindNote, flowOf, prefixOf, ready, startRefusal } from "./flow";
import { isRefusal } from "../actions/refusal";

/** `bench`: the repository; `flow`: the kind to start; `onClose`: closes the dialog. */
type Props = { bench: Workbench; flow: FlowKind; onClose: () => void };

/**
 * The start dialog of one kind. Its one write, `branch_create` with switching, goes
 * through the write gate (`write`) and is not sent while another write of the repository
 * runs or the references already refuse the name. Under the field: the branch and where
 * from, each name through `oneLine`; a refusal (the core's, or one the references already
 * tell) and the behind note through `visibleText`, the app's own sentences with each name
 * through `oneLine`.
 */
export function FlowStartDialog({ bench, flow: kind, onClose }: Props) {
  const refs = bench.refs();
  const flow = flowOf(refs);
  const [value, setValue] = useState("");
  const [refusal, setRefusal] = useState<{ sent: string; text: string } | null>(null);
  const [sending, setSending] = useState(false);
  const titleId = useId();
  const lineId = useId();
  const behindId = useId();
  const nameField = useRef<HTMLInputElement>(null);
  const busy = busyText(useWriteInFlight(bench.repoId));
  // Set once the dialog is gone: a refusal is then a notice.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);
  const close = () => {
    gone.current = true;
    onClose();
  };

  const word = KIND_WORD[kind];
  const typed = value.trim();
  const base = ready(flow) ? (kind === "Hotfix" ? flow.production : flow.development) : null;
  const branch = ready(flow) ? prefixOf(flow, kind) + typed : "";
  const known = ready(flow) ? startRefusal(refs, flow, kind, branch, typed) : null;
  const said = known ?? (refusal !== null && refusal.sent === typed ? refusal.text : null);
  const behind = base !== null ? behindNote(refs, base) : null;
  const blocked = busy !== null || sending || base === null || typed === "" || known !== null;

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked || base === null) return;
    setSending(true);
    setRefusal(null);
    const sent = typed;
    write(
      bench,
      `Creating ${branch}`,
      (opId) => commands.branchCreate(bench.repoId, branch, `refs/heads/${base}`, true, opId),
      (err) => {
        if (!isRefusal(err) || gone.current) return false;
        setRefusal({ sent, text: err.message });
        return true;
      },
    ).then((r) => {
      setSending(false);
      if (r?.ok && !gone.current) close();
    });
  }

  const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
  return (
    <Modal rank="dialog" initialFocus={() => nameField.current} onEscape={close}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Start a {word}
          </h2>
          <div className="flex flex-col gap-1">
            <label className="flex flex-col gap-1">
              <span className="text-xs text-fg-muted">{kind === "Feature" ? "Name" : "Version"}</span>
              <input
                ref={nameField}
                value={value}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                aria-describedby={[typed !== "" && base !== null ? lineId : null, behind !== null ? behindId : null].filter((id) => id !== null).join(" ") || undefined}
                onChange={(e) => setValue(e.target.value)}
                className={field}
              />
            </label>
            {typed !== "" && base !== null && (
              <span id={lineId} className="text-xs break-words text-fg-muted">
                {`${oneLine(branch)}, from ${oneLine(base)}`}
              </span>
            )}
            {said !== null && (
              <span role="alert" className="select-text text-xs break-words text-danger">
                {visibleText(said)}
              </span>
            )}
          </div>
          {behind !== null && <p id={behindId} className="text-xs break-words text-fg-muted">{visibleText(behind)}</p>}
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={close}>
              Cancel
            </button>
            <button
              type="submit"
              disabled={blocked}
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
            >
              Start {word}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
