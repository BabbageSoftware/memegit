/**
 * The conflict editor's `Open in TOOL`: opens the file in the merge tool the person's Git
 * settings name (`merge.tool`, read by the core when the editor opens; no button when
 * none is set). The core runs `git mergetool` on that one file and holds the repository's
 * write gate until the tool closes, so the bar shows `Waiting for TOOL…` with `Stop`
 * (which ends the tool, `op_cancel`) and every other write waits. With unsaved edits it
 * asks first, since the tool writes the file. When the tool closes the status and the file
 * are read again (the write gate's refresh, and the editor's re-read on the change); the
 * note says what came of it. The interface never sends a tool name or a command.
 */
import { useEffect, useState } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { gatedWrite } from "../layout/gatedWrite";
import { cancelWrite, useRunningWrite } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";

type Props = {
  repoId: RepoId;
  /** The conflicted file, repo-relative. */
  path: string;
  /** Whether the editor holds unsaved edits now. */
  edited: () => boolean;
  /** Asks a question bound to the editor's lifetime; true when the person goes on. */
  ask: (options: { title: string; body: string; action: string }) => Promise<boolean>;
  /** What came of the run, for the editor's note. */
  onNote: (note: string) => void;
  className: string;
};

/** The write gate's label while the tool is open: what the bar and the workspace show. */
export const waitingFor = (tool: string) => `Waiting for ${oneLine(tool)}…`;

export function MergeToolButton({ repoId, path, edited, ask, onNote, className }: Props) {
  const [tool, setTool] = useState<string | null>(null);
  const running = useRunningWrite(repoId);

  useEffect(() => {
    let current = true;
    commands.mergeToolName(repoId).then(
      (name) => current && setTool(name),
      (e) => current && notifyError(toCoreError(e)),
    );
    return () => {
      current = false;
    };
  }, [repoId]);

  if (tool === null) return null;
  const name = oneLine(tool);
  const file = oneLine(path);
  const label = waitingFor(tool);

  if (running?.label === label) {
    return (
      <>
        <span className="shrink-0 text-fg-muted" aria-live="polite">
          {label}
        </span>
        <button className={className} disabled={running.cancelling} onClick={() => cancelWrite(repoId, (e) => notifyError(toCoreError(e)))}>
          {running.cancelling ? "Stopping…" : "Stop"}
        </button>
      </>
    );
  }

  function open() {
    const go = edited()
      ? ask({
          title: `Open ${file} in ${name} without your unsaved edits?`,
          body:
            `${name} opens ${file} as it is on disk and writes it; the edits you made here are not in that file. ` +
            `They stay in this editor, and saving them afterwards replaces what ${name} wrote. To give ${name} your edits, cancel and save first.`,
          action: `Open in ${name}`,
        })
      : Promise.resolve(true);
    go.then((yes) => {
      if (!yes) return;
      gatedWrite(repoId, label, (opId) => commands.conflictMergeTool(repoId, path, opId)).then((r) => {
        if (r === null) return;
        if (r.ok) {
          onNote(r.value === "Resolved" ? `${name} closed. Git marked ${file} resolved.` : `${name} closed without resolving ${file}; it still has conflicts.`);
        } else if (r.error.kind === "Cancelled") {
          onNote(`${name} was stopped. ${file} is as ${name} left it, still conflicted.`);
        }
      });
    });
  }

  const busy = running !== null;
  return (
    <button className={className} disabled={busy} title={busy ? `Wait for “${running.label}” to finish` : `Runs git mergetool on ${file} only`} onClick={open}>
      Open in {name}
    </button>
  );
}
