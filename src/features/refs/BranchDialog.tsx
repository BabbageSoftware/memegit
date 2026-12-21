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
import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { commands } from "../../ipc/bindings";
import { useWriteInFlight } from "../layout/writeGate";
import { write, type DialogRequest, type Workbench } from "./actions";

type NameDialogProps = {
  title: string;
  /** The text field's label. */
  label: string;
  initial?: string;
  /** The submit button's label. */
  action: string;
  /** An empty value is allowed (the stash message). */
  optional?: boolean;
  /** A checkbox under the field, and its starting state. */
  option?: { label: string; checked: boolean };
  /** Disables submitting, with this reason. */
  busy: string | null;
  /** Called with the trimmed value; resolves true to close the dialog. */
  onSubmit: (value: string, option: boolean) => Promise<boolean>;
  onClose: () => void;
};

export function NameDialog({ title, label, initial = "", action, optional, option, busy, onSubmit, onClose }: NameDialogProps) {
  const [value, setValue] = useState(initial);
  const [checked, setChecked] = useState(option?.checked ?? false);
  const [sending, setSending] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLFormElement>(null);
  const alive = useRef(true);
  const titleId = useId();

  useEffect(() => {
    alive.current = true;
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    input.current?.focus();
    input.current?.select();
    const el = box.current;
    return () => {
      alive.current = false;
      const active = document.activeElement;
      if ((!active || active === document.body || el?.contains(active)) && before?.isConnected) before.focus();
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

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-fg/30 p-6">
      <form
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onSubmit={submit}
        onKeyDown={onKeyDown}
        className="flex w-full max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="font-semibold break-words">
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
    </div>
  );
}

type BranchDialogProps = {
  bench: Workbench;
  request: Extract<DialogRequest, { kind: "CreateBranch" | "RenameBranch" }>;
  onClose: () => void;
};

/** Creating a branch at a reference or commit, or renaming a local branch. */
export function BranchDialog({ bench, request, onClose }: BranchDialogProps) {
  const running = useWriteInFlight(bench.repoId);
  const busy = running ? `Wait for “${running}” to finish` : null;
  const ok = (r: { ok: boolean } | null) => r?.ok === true;
  if (request.kind === "CreateBranch") {
    return (
      <NameDialog
        title={`New branch from ${request.startLabel}`}
        label="Branch name"
        action="Create branch"
        option={{ label: "Switch to the new branch", checked: true }}
        busy={busy}
        onClose={onClose}
        onSubmit={(name, checkout) =>
          write(bench, `Creating ${name}`, () => commands.branchCreate(bench.repoId, name, request.start, checkout, null)).then(ok)
        }
      />
    );
  }
  return (
    <NameDialog
      title={`Rename ${request.name}`}
      label="New name"
      initial={request.name}
      action="Rename"
      busy={busy}
      onClose={onClose}
      onSubmit={(name) => write(bench, `Renaming ${request.name}`, () => commands.branchRename(bench.repoId, request.name, name, null)).then(ok)}
    />
  );
}
