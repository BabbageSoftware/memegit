/**
 * `New worktree…`: a branch (an existing local branch checked out nowhere, or a new one with
 * the commit or branch it starts from) and a folder. Mounted while open only.
 *
 * The folder is filled in beside the repository's folder, `<repository folder>-<branch, with
 * / written as ->`, and follows the branch until it is typed in or chosen with `Choose…` (the
 * native folder picker, driven from the core). What the list of worktrees already tells is
 * said under its field before anything is sent: a folder inside the repository, a new
 * branch's name that is taken. The core checks again, and refuses before Git runs (a folder
 * that is not empty, a branch name it does not accept); such a refusal is shown in the
 * dialog, which stays open. The add is the repository's one write; once it succeeds the new
 * worktree opens in a tab.
 */
import { useId, useRef, useState, type FormEvent } from "react";
import { commands, type Refs_Serialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine, visibleText } from "../oplog/text";
import { short, write, type Workbench } from "../refs/actions";
import { insideRepository, openWorktree, suggestedFolder } from "./worktrees";
import { isRefusal } from "../actions/refusal";

/** The new worktree dialog's props. */
type Props = {
  /** The repository the worktree is added to. */
  bench: Workbench;
  /** An existing local branch to check out, chosen where the dialog was asked for. */
  branch?: string;
  /** Closes the dialog: on Cancel or Escape, or once the worktree is added. */
  onClose: () => void;
};

/** The core's refusals of the folder, by their endings; every other refusal is the branch's. */
const FOLDER_REFUSAL = /(is not a full path\.|exists and is not empty\.|Choose a folder outside the repository\.)$/;

/** A refusal from the core, for the folder and branch it was sent with: shown under its field while they stay as sent. */
type Refusal = { folder: string; branch: string; field: "Folder" | "Branch"; text: string };

/** The local branches checked out in no worktree. */
function freeBranches(refs: Refs_Serialize | null): string[] {
  return (refs?.locals ?? []).filter((b) => !b.is_head && b.worktree == null).map((b) => b.name);
}

/** Where a new branch may start: HEAD's commit first (as its branch, when on one), then every branch and tag. */
function starts(refs: Refs_Serialize | null): { value: string; label: string }[] {
  if (!refs) return [];
  const out: { value: string; label: string }[] = [];
  const head = refs.head;
  if ("Branch" in head && head.Branch !== undefined) out.push({ value: `refs/heads/${head.Branch}`, label: `${head.Branch} (current)` });
  else if ("Detached" in head && head.Detached !== undefined) out.push({ value: head.Detached, label: `HEAD (${short(head.Detached)})` });
  for (const b of refs.locals) if (!b.is_head) out.push({ value: `refs/heads/${b.name}`, label: b.name });
  for (const r of refs.remotes) if (r.oid) out.push({ value: `refs/remotes/${r.name}`, label: r.name });
  for (const t of refs.tags) if (t.oid) out.push({ value: `refs/tags/${t.name}`, label: t.name });
  return out;
}

/**
 * The new worktree dialog. Its one write, `worktree_add`, goes through the write gate
 * (`write`); `Choose…` asks the core for the native folder picker. Branch names in the lists
 * go through `oneLine` and the lines under the fields through `visibleText`; the folder
 * field holds the suggested path as built from the listed one, as it is.
 */
export function NewWorktreeDialog({ bench, branch, onClose }: Props) {
  const refs = bench.refs();
  const free = freeBranches(refs);
  const [mode, setMode] = useState<"Existing" | "New">(branch !== undefined ? "Existing" : "New");
  const [existing, setExisting] = useState(branch ?? free[0] ?? "");
  const [name, setName] = useState("");
  const startList = starts(refs);
  const [start, setStart] = useState(startList[0]?.value ?? "");
  const [folder, setFolder] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [sending, setSending] = useState(false);
  const titleId = useId();
  const folderId = useId();
  const branchSelect = useRef<HTMLSelectElement>(null);
  const nameField = useRef<HTMLInputElement>(null);
  const running = useWriteInFlight(bench.repoId);
  const busy = busyText(running);

  const chosen = mode === "Existing" ? existing : name.trim();
  const shownFolder = folder ?? suggestedFolder(refs, chosen);
  const folderReason = shownFolder !== "" && insideRepository(refs, shownFolder) ? "Choose a folder outside the repository." : null;
  const nameReason = mode === "New" && refs?.locals.some((b) => b.name === name.trim()) ? `A branch named ${oneLine(name.trim())} exists.` : null;
  const said = refusal !== null && refusal.folder === shownFolder && refusal.branch === chosen ? refusal : null;
  const folderSaid = folderReason ?? (said?.field === "Folder" ? said.text : null);
  const branchSaid = nameReason ?? (said?.field === "Branch" ? said.text : null);
  const blocked = busy !== null || sending || chosen === "" || shownFolder === "" || folderReason !== null || nameReason !== null || (mode === "New" && start === "");

  function choose() {
    commands.worktreePickFolder().then(
      (picked) => {
        if (picked !== null) setFolder(picked);
      },
      (e) => notifyError(toCoreError(e)),
    );
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    setRefusal(null);
    const created = mode === "New" ? start : null;
    write(
      bench,
      `Adding worktree ${chosen}`,
      (opId) => commands.worktreeAdd(bench.repoId, shownFolder, chosen, created, opId),
      (err) => {
        if (!isRefusal(err)) return false;
        setRefusal({ folder: shownFolder, branch: chosen, field: FOLDER_REFUSAL.test(err.message) ? "Folder" : "Branch", text: err.message });
        return true;
      },
    ).then((r) => {
      setSending(false);
      if (!r?.ok) return;
      onClose();
      openWorktree(bench.repoId, r.value);
    });
  }

  const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
  const reason = (text: string | null) =>
    text !== null && (
      <span role="alert" className="select-text text-xs break-words text-danger">
        {visibleText(text)}
      </span>
    );
  return (
    <Modal rank="dialog" initialFocus={() => branchSelect.current ?? nameField.current} onEscape={onClose}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            New worktree
          </h2>
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-xs text-fg-muted">Branch</legend>
            <label className="flex items-center gap-1.5 text-xs">
              <input type="radio" name="mode" checked={mode === "Existing"} disabled={free.length === 0} onChange={() => setMode("Existing")} className="accent-accent" />
              An existing branch
            </label>
            {mode === "Existing" && (
              <select
                ref={branchSelect}
                aria-label="Existing branch"
                value={existing}
                onChange={(e) => setExisting(e.target.value)}
                className={field}
              >
                {free.map((b) => (
                  <option key={b} value={b}>
                    {oneLine(b)}
                  </option>
                ))}
              </select>
            )}
            <label className="flex items-center gap-1.5 text-xs">
              <input type="radio" name="mode" checked={mode === "New"} onChange={() => setMode("New")} className="accent-accent" />
              A new branch
            </label>
            {mode === "New" && (
              <>
                <label className="flex flex-col gap-1">
                  <span className="text-xs text-fg-muted">Branch name</span>
                  <input
                    ref={nameField}
                    value={name}
                    spellCheck={false}
                    autoCapitalize="off"
                    autoCorrect="off"
                    onChange={(e) => setName(e.target.value)}
                    className={field}
                  />
                </label>
                <label className="flex flex-col gap-1">
                  <span className="text-xs text-fg-muted">Starts from</span>
                  <select value={start} onChange={(e) => setStart(e.target.value)} className={field}>
                    {startList.map((s) => (
                      <option key={s.value} value={s.value}>
                        {oneLine(s.label)}
                      </option>
                    ))}
                  </select>
                </label>
              </>
            )}
            {reason(branchSaid)}
          </fieldset>
          <div className="flex flex-col gap-1">
            <label htmlFor={folderId} className="text-xs text-fg-muted">
              Folder
            </label>
            <span className="flex gap-2">
              <input
                id={folderId}
                value={shownFolder}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                onChange={(e) => setFolder(e.target.value)}
                className={`min-w-0 flex-1 ${field}`}
              />
              <button type="button" className="shrink-0 rounded border border-border px-2 py-1 text-xs hover:bg-surface" onClick={choose}>
                Choose…
              </button>
            </span>
            {reason(folderSaid)}
          </div>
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
              Add worktree
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
