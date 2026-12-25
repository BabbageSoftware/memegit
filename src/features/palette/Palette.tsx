/**
 * The command palette (Cmd+K, or the tab bar's ⌘K): every action, reference, changed
 * file, repository and loaded commit, from what the interface holds, ranked as the
 * person types. Mounted by the app, so it works with no repository open; it acts on the
 * workspace shown when it opened and closes when that changes (`store.ts`).
 *
 * Keys: Up/Down move, Home/End jump, Enter runs the row's default, Tab on a reference
 * opens its menu's items (step two), as Enter on a picker opens the references it
 * accepts. Backspace in an empty input or Esc in step two goes back; Esc in step one
 * closes, and Cmd+K closes from either step. A held key's repeats run nothing and toggle
 * nothing. Running a row (other than one that opens step two) closes the palette first,
 * so a confirmation it asks for opens with focus already back where it was before the
 * palette, and returns it there.
 *
 * The input is a combobox over a listbox of labelled groups; the active row is its
 * `aria-activedescendant`. The count of results is said politely after a pause, and
 * step two's title at once. Why the active row is disabled is shown at its right and
 * said when Enter is pressed on it.
 */
import { useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { useActionContext, type WorkspaceContext } from "../actions/context";
import { paletteActions } from "../actions/paletteActions";
import type { CommitPicker, RefPicker } from "../actions/types";
import { busyTitle } from "../actions/busyTitle";
import { Modal } from "../layout/Modal";
import { useRunningWrite } from "../layout/writeGate";
import { oneLine, shortCommand } from "../oplog/text";
import type { RefTarget } from "../refs/target";
import { stepsOf, subscribeSteps } from "../steps/store";
import { watchStatus } from "../changes/statusStore";
import { useCommitSearch } from "./commitSearch";
import type { Ranges } from "./match";
import { previewText, usePreviews } from "./previews";
import { isComposing, isPaletteShortcut } from "./shortcut";
import { buildSections, commitPickerRows, menuRows, pickerRows, refDefault, type Row, type Section } from "./sections";
import { commands, type RebaseStart } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { closePalette, usePaletteOpen } from "./store";

/** How long the results must stay unchanged before their count is said. */
const COUNT_PAUSE_MS = 400;
/** A repository id no repository has: the write gate followed while none is shown. */
const NO_REPO = -1;

/** The palette while it is open (`usePaletteOpen`), nothing while closed. No props. */
export function Palette() {
  return usePaletteOpen() ? <PaletteDialog /> : null;
}

/** Step two: a picker's choices (`pick`, by the picker's id) or a reference's menu items (`menu`); `title` is shown above the input and said. */
type Step = { kind: "pick"; id: string; title: string } | { kind: "menu"; target: RefTarget; title: string };

/** The count of results, as said to a screen reader after a pause. */
const countText = (n: number) => (n === 0 ? "No results" : n === 1 ? "1 result" : `${n} results`);

/**
 * The open palette. Its reads from the core are the Commits search (`graph_search`, then
 * `graph_rows` for the summaries) and a commit picker's starting commits
 * (`rebase_starts`); everything else comes from what the interface holds (opening the
 * palette also asks for the command templates again when none are held, `openPalette`).
 * A picker row,
 * or a reference row whose default is its menu, opens step two. Any other row closes the
 * palette, then: an action or step-two row calls its definition's `run`, which may open a
 * dialog, ask a confirmation or start a write (writes go through the write gate; while one
 * runs, the rows that would write are disabled with its reason, `busyTitle`); a reference row runs its Switch or reveals its commit in
 * the graph; a file row shows its diff; a tab or recent row activates or opens that
 * repository; a commit row reveals it in the graph. A disabled row runs nothing and says
 * why. Labels, references, paths and commit summaries are shown
 * through `oneLine` (`sections.ts`), as is a filled-in command; a disabled reason or an
 * action's title is shown as its definition gives it.
 */
function PaletteDialog() {
  const { app, workspace: ws } = useActionContext();
  // Re-rendered as writes start and end, so rows follow the write gate live.
  const write = useRunningWrite(ws?.bench.repoId ?? NO_REPO);
  // The same reason the action rows give (paletteActions): one rule, read now.
  const busy = ws ? busyTitle(ws.bench.repoId) : null;
  // Re-rendered when the core's templates arrive, so rows show them without a key.
  const previews = usePreviews();
  // Re-rendered when the held steps change, so Undo names what Cmd+Z would undo now.
  const steps = useSyncExternalStore(subscribeSteps, () => (ws ? stepsOf(ws.bench.repoId) : null));
  // Re-rendered on each references read, so a branch deleted or added elsewhere while
  // open is gone from, or shown in, the rows (no request: the workspace reads them).
  const [refsRead, setRefsRead] = useState(0);
  useEffect(() => {
    if (!ws) return;
    const watch = ws.bench.watch(() => {
      setRefsRead((n) => n + 1);
      return true;
    });
    return watch.stop;
  }, [ws]);
  // Re-rendered on each status held, so a file committed or reverted elsewhere while open
  // is gone from the rows (no request: the working changes read it).
  const [statusRead, setStatusRead] = useState(0);
  useEffect(() => (ws ? watchStatus(ws.bench.repoId, () => setStatusRead((n) => n + 1)) : undefined), [ws]);
  const [query, setQuery] = useState("");
  const [step, setStep] = useState<(Step & { back: string }) | null>(null);
  const [active, setActive] = useState(0);
  const [live, setLive] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const titleSaid = useRef(false);
  const listId = useId();

  // Everything the rows are worked out from: what the person typed and where they are, the
  // contexts, the write gate, and each re-render tick above (templates, steps, references read,
  // status read). Not the active row: moving it, by key or pointer, works out no row again.
  const commits = useCommitSearch(step ? null : ws, step ? "" : query);
  // A picker's definition as it is now (the write gate included), looked up once per change.
  const picker = useMemo(
    () => (step?.kind === "pick" && ws ? (paletteActions(app, ws).find((e): e is RefPicker | CommitPicker => (e.kind === "pick" || e.kind === "pickCommit") && e.id === step.id) ?? null) : null),
    [step, app, ws, write, busy, previews, steps, refsRead, statusRead],
  );
  const rebaseStarts = useStarts(ws?.bench.repoId ?? null, picker?.kind === "pickCommit");
  const sections: Section[] = useMemo(
    () => (step && ws ? [{ id: "refs", heading: step.title, rows: stepRows(step, ws) }] : buildSections(query, app, ws, busy, commits)),
    [query, step, picker, commits, rebaseStarts, app, ws, write, busy, previews, steps, refsRead, statusRead],
  );
  const rows = useMemo(() => sections.flatMap((s) => s.rows), [sections]);
  const at = Math.max(0, Math.min(active, rows.length - 1));
  const rowId = (i: number) => `${listId}-${i}`;
  const resultsKey = useMemo(() => rows.map((r) => r.key).join("\n"), [rows]);

  useEffect(() => {
    if (titleSaid.current) {
      titleSaid.current = false;
      return;
    }
    const timer = setTimeout(() => setLive(countText(rows.length)), COUNT_PAUSE_MS);
    return () => clearTimeout(timer);
  }, [resultsKey]);

  useEffect(() => {
    document.getElementById(rowId(at))?.scrollIntoView?.({ block: "nearest" });
  }, [at, resultsKey]);

  /** Step two's rows, from the definitions as they are now (the write gate included). */
  function stepRows(s: Step, w: WorkspaceContext): Row[] {
    if (s.kind === "menu") return menuRows(query, w, s.target, busy);
    if (picker?.kind === "pickCommit") return commitPickerRows(query, picker, rebaseStarts);
    return picker ? pickerRows(query, w, picker) : [];
  }

  function change(text: string) {
    setQuery(text);
    setActive(0);
  }

  function enter(next: Step) {
    // A picker's title holds the current branch's name: shown as repository text.
    next = { ...next, title: oneLine(next.title) };
    setStep({ ...next, back: query });
    setQuery("");
    setActive(0);
    titleSaid.current = true;
    setLive(next.title);
  }

  function back() {
    if (!step) return;
    setQuery(step.back);
    setStep(null);
    setActive(0);
  }

  /** Closes the palette, then runs `fn`: focus is back where it was before it opened. */
  function leave(fn: () => void) {
    flushSync(() => closePalette());
    fn();
  }

  function disabledOf(row: Row): string | null {
    if (row.type === "action") return row.entry.disabled;
    if (row.type === "run") return row.action.disabled;
    if (row.type === "ref") return row.disabled;
    return null;
  }

  function run(row: Row | undefined) {
    if (!row) return;
    const why = disabledOf(row);
    if (why !== null) {
      // Emptied first, so the same reason again is a change and is said again.
      flushSync(() => setLive(""));
      return setLive(why);
    }
    switch (row.type) {
      case "action": {
        const entry = row.entry;
        if (entry.kind === "pick" || entry.kind === "pickCommit") return enter({ kind: "pick", id: entry.id, title: entry.stepTitle });
        return leave(entry.run);
      }
      case "run":
        return leave(row.action.run);
      case "ref": {
        if (!ws) return;
        const d = refDefault(ws, row.target, busy);
        if (d.kind === "menu") return openMenu(row);
        if (d.kind === "run") return leave(d.action.run);
        const graph = ws.graph();
        return leave(() => graph?.reveal(d.oid));
      }
      case "file": {
        const { side, path } = row;
        return leave(() => ws?.showFileDiff(side, path));
      }
      case "tab": {
        const id = row.id;
        return leave(() => app?.activateTab(id));
      }
      case "recent": {
        const index = row.index;
        return leave(() => app?.openRecent(index));
      }
      case "commit": {
        const graph = ws?.graph() ?? null;
        const oid = row.oid;
        return leave(() => graph?.reveal(oid));
      }
    }
  }

  function openMenu(row: Row & { type: "ref" }) {
    enter({ kind: "menu", target: row.target, title: `${row.text}: choose an action` });
  }

  /**
   * Every key, before the layer's Escape and focus trap. During an input method's
   * composition the key is taken and left alone, so the input method keeps Escape and
   * Tab; otherwise Tab on a reference row opens its menu's items.
   */
  function onLayerKey(e: KeyboardEvent): boolean {
    if (isComposing(e)) return true;
    // Cmd+K again closes, from either step; the window's listener never sees it.
    if (isPaletteShortcut(e)) {
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) closePalette();
      return true;
    }
    if (e.key !== "Tab" || e.shiftKey || step) return false;
    const row = rows[at];
    if (row?.type !== "ref") return false;
    e.preventDefault();
    openMenu(row);
    return true;
  }

  function onKeyDown(e: ReactKeyboardEvent<HTMLInputElement>) {
    // Enter, arrows, Home, End and Backspace pick or edit the composition's text.
    if (isComposing(e.nativeEvent)) return;
    const last = rows.length - 1;
    const move = (to: number) => {
      e.preventDefault();
      setActive(Math.max(0, Math.min(last, to)));
    };
    switch (e.key) {
      case "ArrowDown":
        return move(at + 1);
      case "ArrowUp":
        return move(at - 1);
      case "Home":
        return move(0);
      case "End":
        return move(last);
      case "Enter":
        e.preventDefault();
        // A held Enter's repeats would run step two's first row: they run nothing.
        if (e.repeat) return;
        return run(rows[at]);
      case "Backspace":
        if (step && query === "") {
          e.preventDefault();
          back();
        }
        return;
    }
  }

  // Each section's first row number, for the rows' ids.
  const starts = useMemo(() => sections.map((_, k) => sections.slice(0, k).reduce((n, s) => n + s.rows.length, 0)), [sections]);
  return (
    <Modal rank="dialog" initialFocus={() => input.current} onEscape={() => (step ? back() : closePalette())} onKey={onLayerKey}>
      {() => (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Command palette"
          className="mt-[12vh] flex max-h-[70vh] w-[40rem] max-w-full flex-col self-start overflow-hidden rounded-md border border-border bg-bg text-sm text-fg shadow-lg"
        >
          {step && <p className="truncate border-b border-line px-3 py-1 text-xs text-fg-muted">{step.title}</p>}
          <input
            ref={input}
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={rows.length > 0 ? rowId(at) : undefined}
            aria-autocomplete="list"
            aria-label={step ? step.title : "Command palette"}
            placeholder={step ? "Type to filter" : "Type an action, branch, file, repository or commit"}
            value={query}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            onChange={(e) => change(e.target.value)}
            onKeyDown={onKeyDown}
            className="w-full shrink-0 border-b border-line bg-bg px-3 py-2 outline-none"
          />
          <div role="listbox" id={listId} aria-label="Results" className="min-h-0 overflow-x-hidden overflow-y-auto py-1">
            {sections.map((s, k) => (
              <div key={`${s.id}:${s.heading}`} role="group" aria-labelledby={`${listId}-${s.id}`}>
                <div id={`${listId}-${s.id}`} className="px-3 pt-2 pb-0.5 text-xs text-fg-muted">
                  {s.heading}
                </div>
                {s.rows.map((row, j) => {
                  const i = starts[k] + j;
                  return (
                    <Option
                      key={row.key}
                      row={row}
                      id={rowId(i)}
                      active={i === at}
                      disabled={disabledOf(row)}
                      onRun={() => run(row)}
                      onHover={() => setActive(i)}
                      onMenu={row.type === "ref" ? () => openMenu(row) : undefined}
                    />
                  );
                })}
              </div>
            ))}
          </div>
          {rows.length === 0 && <p className="px-3 py-2 text-fg-muted">No results</p>}
          <div aria-live="polite" className="sr-only">
            {live}
          </div>
        </div>
      )}
    </Modal>
  );
}

/** No commits: one array, so the rows worked out from it are kept while no commit picker is open. */
const NO_STARTS: RebaseStart[] = [];

/** The commits a commit picker lists, read from the core while its step is open (`rebase_starts`). */
function useStarts(repoId: number | null, open: boolean): RebaseStart[] {
  const [starts, setStarts] = useState<RebaseStart[]>([]);
  useEffect(() => {
    if (!open || repoId === null) return;
    let alive = true;
    commands.rebaseStarts(repoId).then(
      (list) => alive && setStarts(list),
      (e) => alive && notifyError(toCoreError(e)),
    );
    return () => {
      alive = false;
    };
  }, [repoId, open]);
  return open ? starts : NO_STARTS;
}

/** One result row's props. */
type OptionProps = {
  /** The row shown. */
  row: Row;
  /** Its element id, for the input's `aria-activedescendant`. */
  id: string;
  /** It is the active row: highlighted, and its disabled reason shown. */
  active: boolean;
  /** Why it cannot run, or null; shown as its title. */
  disabled: string | null;
  /** A click on the row: runs it. */
  onRun: () => void;
  /** The pointer moved over it while it was not active: makes it the active row. */
  onHover: () => void;
  /** A right-click on the row: its actions, as Tab gives them (reference rows only). */
  onMenu?: () => void;
};

/**
 * One result row: its text with the matched characters marked, and on its right the
 * detail (`Detail`). A press does not take focus from the input; a dangerous action's row
 * is drawn in the danger colour while enabled.
 */
function Option({ row, id, active, disabled, onRun, onHover, onMenu }: OptionProps) {
  const action = row.type === "action" ? row.entry : row.type === "run" ? row.action : null;
  const danger = !disabled && action !== null && "danger" in action && action.danger;
  const title = disabled ?? (action && "title" in action ? action.title : undefined);
  return (
    <div
      role="option"
      id={id}
      aria-selected={active}
      aria-disabled={disabled !== null ? "true" : "false"}
      title={title ?? undefined}
      className={`flex cursor-default items-baseline gap-3 px-3 py-1 ${active ? "bg-surface" : ""} ${disabled ? "text-fg-muted" : danger ? "text-danger" : ""}`}
      onMouseDown={(e) => e.preventDefault()}
      onMouseMove={() => !active && onHover()}
      onClick={onRun}
      onContextMenu={
        onMenu &&
        ((e) => {
          e.preventDefault();
          onMenu();
        })
      }
    >
      <span className="min-w-0 truncate" title={row.text}>
        {marked(row.text, row.ranges)}
      </span>
      <Detail row={row} command={action ? (("command" in action ? action.command : null) ?? previewText(action.preview)) : null} why={active ? disabled : null} />
    </div>
  );
}

/**
 * The row's right side: why it is disabled while it is the active row (`why`), else the
 * Git command an action runs (in full where known, else its template), a file's side,
 * a commit's id. At most a little over half the row; the label gives way first.
 */
function Detail({ row, command, why }: { row: Row; command: string | null; why: string | null }) {
  const right = "ml-auto min-w-0 max-w-[55%] shrink-0 truncate text-fg-muted";
  if (why !== null) {
    return (
      <span className={`${right} text-xs`} title={why}>
        {why}
      </span>
    );
  }
  if (row.type === "action" || row.type === "run") {
    if (!command) return null;
    // A command filled in may hold repository text (a path, a branch name).
    const shown = oneLine(command);
    return (
      <span className={`${right} font-mono text-xs`} title={shown}>
        {shortCommand(shown)}
      </span>
    );
  }
  if (row.type === "file") return <span className={`${right} text-xs`}>{row.side === "Staged" ? "staged" : "unstaged"}</span>;
  if (row.type === "commit") return <span className={`${right} font-mono text-xs`}>{row.oid.slice(0, 7)}</span>;
  return null;
}

/** `text` with the characters in `ranges` marked. */
function marked(text: string, ranges: Ranges): ReactNode {
  if (ranges.length === 0) return text;
  const parts: ReactNode[] = [];
  let from = 0;
  for (const [start, end] of ranges) {
    if (start > from) parts.push(text.slice(from, start));
    parts.push(
      <mark key={start} className="bg-transparent font-semibold text-accent">
        {text.slice(start, end)}
      </mark>,
    );
    from = end;
  }
  if (from < text.length) parts.push(text.slice(from));
  return parts;
}

