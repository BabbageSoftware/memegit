/**
 * The dialogs that ask for a name: a new branch (with whether to switch to it), a
 * branch's new name, and the stash's optional message. Mounted while open only.
 *
 * The name typed is sent to the core as data, with only its surrounding whitespace
 * trimmed; the core decides whether it is a valid branch name, and its refusal is shown
 * as a notice while the dialog stays open to correct it. Escape or Cancel closes it;
 * focus returns to what had it before. The dialog is withdrawn by its owner when its
 * subject goes (the branch renamed or deleted elsewhere, the repository gone).
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands } from "../../ipc/bindings";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { oneLine } from "../oplog/text";
import { useWriteInFlight } from "../layout/writeGate";
import { write, type DialogRequest, type Workbench } from "./actions";

/** What a dialog that asks for a name is given. */
type NameDialogProps = {
  /** The dialog's heading, rendered as text; a name from the repository goes into it through `oneLine`. */
  title: string;
  /** The text field's label. */
  label: string;
  /** The field's starting text, selected when the dialog opens (empty by default). */
  initial?: string;
  /** The submit button's label. */
  action: string;
  /** An empty value is allowed (the stash message). */
  optional?: boolean;
  /** A checkbox under the field, and its starting state. */
  option?: { label: string; checked: boolean };
  /** A line under the field that describes the dialog. */
  note?: string;
  /** Disables submitting, with this reason. */
  busy: string | null;
  /** Called with the trimmed value; resolves true to close the dialog. */
  onSubmit: (value: string, option: boolean) => Promise<boolean>;
  /** Closes the dialog: Cancel, Escape, or a submit that resolved true. */
  onClose: () => void;
};

/**
 * A modal form with one text field, an optional checkbox and note, Cancel and the submit
 * button. Submitting is blocked while `busy`, while a submit is on its way, and (unless
 * `optional`) while the trimmed value is empty; the dialog stays open until `onSubmit`
 * resolves true.
 */
export function NameDialog({ title, label, initial = "", action, optional, option, note, busy, onSubmit, onClose }: NameDialogProps) {
  const [value, setValue] = useState(initial);
  const [checked, setChecked] = useState(option?.checked ?? false);
  const [sending, setSending] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const titleId = useId();
  const noteId = useId();

  useEffect(() => {
    alive.current = true;
    input.current?.select();
    return () => {
      alive.current = false;
    };
  }, []);

  const trimmed = value.trim();
  const blocked = busy !== null || sending || (!optional && trimmed === "");

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    onSubmit(trimmed, checked).then((done) => {
      if (!alive.current) return;
      setSending(false);
      if (done) onClose();
    });
  }

  return (
    <Modal rank="dialog" initialFocus={() => input.current} onEscape={onClose}>
      {() => (
      <form
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={note ? noteId : undefined}
        onSubmit={submit}
        className="flex max-h-full w-full overflow-y-auto max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="max-h-24 shrink-0 overflow-y-auto font-semibold break-words">
          {title}
        </h2>
        <label className="flex flex-col gap-1">
          <span className="text-xs text-fg-muted">{label}</span>
          <input
            ref={input}
            value={value}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(e) => setValue(e.target.value)}
            className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
          />
        </label>
        {note && <p id={noteId} className="text-xs text-fg-muted">{note}</p>}
        {option && (
          <label className="flex items-center gap-1.5 text-xs text-fg-muted">
            <input type="checkbox" checked={checked} onChange={(e) => setChecked(e.target.checked)} className="accent-accent" />
            {option.label}
          </label>
        )}
        {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
        <div className="flex justify-end gap-2">
          <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
            Cancel
          </button>
          <button
            type="submit"
            disabled={blocked}
            className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
          >
            {action}
          </button>
        </div>
      </form>
      )}
    </Modal>
  );
}

/** What the branch dialog is given: the workbench, the request (create or rename), and how to close it. */
type BranchDialogProps = {
  bench: Workbench;
  request: Extract<DialogRequest, { kind: "CreateBranch" | "RenameBranch" }>;
  onClose: () => void;
};

/** Creating a branch at a reference or commit, or renaming a local branch. */
export function BranchDialog({ bench, request, onClose }: BranchDialogProps) {
  const running = useWriteInFlight(bench.repoId);
  const busy = busyText(running);
  const ok = (r: { ok: boolean } | null) => r?.ok === true;
  if (request.kind === "CreateBranch") {
    return (
      <NameDialog
        title={`New branch from ${oneLine(request.startLabel)}`}
        label="Branch name"
        action="Create branch"
        option={{ label: "Switch to the new branch", checked: true }}
        busy={busy}
        onClose={onClose}
        onSubmit={(name, checkout) =>
          write(bench, `Creating ${name}`, (opId) => commands.branchCreate(bench.repoId, name, request.start, checkout, opId)).then(ok)
        }
      />
    );
  }
  return (
    <NameDialog
      title={`Rename ${oneLine(request.name)}`}
      label="New name"
      // A name that would not show as it is is never put into a field.
      initial={oneLine(request.name) === request.name ? request.name : ""}
      action="Rename"
      busy={busy}
      onClose={onClose}
      onSubmit={(name) => write(bench, `Renaming ${request.name}`, (opId) => commands.branchRename(bench.repoId, request.name, name, opId)).then(ok)}
    />
  );
}
