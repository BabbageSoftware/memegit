/**
 * The conflict editor's `Open in TOOL`: opens the file in the merge tool the person's Git
 * settings name (`merge.tool`, read by the core when the editor opens and again after
 * every run; no button when none is set). The core runs `git mergetool` on that one file
 * and holds the repository's write gate until the tool closes, so the bar shows `Waiting
 * for TOOL…` with `Stop` (which ends the tool, `op_cancel`) and every other write is
 * refused (its control disabled) until then.
 * With unsaved edits it asks first, since the tool writes the file. When the tool closes
 * the status and the file are read again (the write gate's refresh, and the editor's
 * re-read on the change); the note says what came of it, or, when the tool resolved the
 * file (the editor then closes), the app's ordinary notice. The interface never sends a
 * command; it sends the name the button shows, and the core runs nothing when the
 * settings name another tool now.
 */
import { useEffect, useState } from "react";
import { commands, type OpKind, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { gatedWrite } from "../layout/gatedWrite";
import { cancelWrite, useRunningWrite } from "../layout/writeGate";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { conflictLabels } from "./labels";

/** What the conflict editor gives its merge tool button. */
type Props = {
  /** The repository the file is in. */
  repoId: RepoId;
  /** The conflicted file, repo-relative. */
  path: string;
  /** The operation in progress, which names the sides (`labels.ts`); null for none. */
  op: OpKind | null;
  /** Whether the editor holds unsaved edits now. */
  edited: () => boolean;
  /** Asks a question bound to the editor's lifetime; true when the person goes on. */
  ask: (options: { title: string; body: string; action: string }) => Promise<boolean>;
  /** What came of the run, for the editor's note. */
  onNote: (note: string) => void;
  /** The classes of the editor's bar buttons, so this one looks like them. */
  className: string;
};

/** What the bar shows while the tool is open. */
export const waitingFor = (tool: string) => `Waiting for ${oneLine(tool)}…`;

/** The write gate's label while the tool is open on `path`: what other writes wait for. */
export const editingIn = (path: string, tool: string) => `Editing ${oneLine(path)} in ${oneLine(tool)}`;

/**
 * Which side the tool's LOCAL and REMOTE are, in the editor's words: Git's LOCAL is `Ours`
 * and REMOTE `Theirs`, so at a rebase LOCAL is the branch being rebased onto.
 */
export const toolSides = (op: OpKind | null) => {
  const labels = conflictLabels(op);
  return `In the tool, LOCAL is “${labels.ours}” and REMOTE is “${labels.theirs}”.`;
};

/**
 * `Open in TOOL`, once `merge_tool_name` has named a tool (nothing while it names none);
 * while its own run holds the write gate, `Waiting for TOOL…` and `Stop`. Disabled while
 * another write runs, saying which (`busyText`). Names from the settings, the path and the
 * running write's label go through `oneLine` before they are shown.
 */
export function MergeToolButton({ repoId, path, op, edited, ask, onNote, className }: Props) {
  const [tool, setTool] = useState<string | null>(null);
  const running = useRunningWrite(repoId);

  // Bumped after every run: the settings may name another tool now.
  const [reads, setReads] = useState(0);

  useEffect(() => {
    let current = true;
    commands.mergeToolName(repoId).then(
      (name) => current && setTool(name),
      (e) => current && notifyError(toCoreError(e)),
    );
    return () => {
      current = false;
    };
  }, [repoId, reads]);

  if (tool === null) return null;
  // The name the button shows, which the core compares with the settings' before it runs.
  const named = tool;
  const name = oneLine(tool);
  const file = oneLine(path);
  const label = editingIn(path, tool);

  if (running?.label === label) {
    // While it stops, Stop stays, not to be pressed again.
    return (
      <>
        <span className="shrink-0 text-fg-muted" aria-live="polite">
          {waitingFor(tool)}
        </span>
        <button className={className} disabled={running.cancelling} onClick={() => cancelWrite(repoId, (e) => notifyError(toCoreError(e)))}>
          Stop
        </button>
      </>
    );
  }

  function open() {
    const go = edited()
      ? ask({
          title: `Open ${file} in ${name} without your unsaved edits?`,
          body: `The tool does not see your unsaved edits. If it resolves the file, they are lost. To give ${name} your edits, cancel and save first.`,
          action: `Open in ${name}`,
        })
      : Promise.resolve(true);
    go.then((yes) => {
      if (!yes) return;
      gatedWrite(repoId, label, (opId) => commands.conflictMergeTool(repoId, path, named, opId)).then((r) => {
        if (r === null) return;
        setReads((n) => n + 1);
        if (r.ok && r.value === "Resolved") {
          // The editor closes once the file is no longer conflicted: said where it can be read.
          notifyInfo(`${name} closed. Git marked ${file} resolved.`);
        } else if (r.ok) {
          onNote(`${name} closed without resolving ${file}; it still has conflicts.`);
        } else if (r.error.kind === "Cancelled") {
          onNote(`${name} was stopped. ${file} is as ${name} left it, still conflicted.`);
        }
      });
    });
  }

  const busy = running !== null;
  return (
    <button className={className} disabled={busy} title={busy ? (busyText(running.label) ?? undefined) : `Runs git mergetool on ${file} only. ${toolSides(op)}`} onClick={open}>
      Open in {name}
    </button>
  );
}
