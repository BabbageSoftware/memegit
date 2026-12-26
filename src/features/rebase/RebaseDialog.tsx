/**
 * The interactive rebase dialog: the commits of the current branch, newest first, each
 * with one action (Pick, Reword, Squash, Fixup, Drop), in an order the person sets by
 * dragging a line's handle or with Alt+Up / Alt+Down. Mounted while open only.
 *
 * The list is read from the core when the dialog opens (`rebase_list`) and is a
 * snapshot: the core compares it with a fresh look when `Rebase` is pressed and refuses
 * if the branch changed. A refusal of the read is shown in place of the list. After
 * `Rebase` the dialog stays open, the button reading `Rebasing…`, until the core answers,
 * and is locked meanwhile: no line moves, no action or field changes, `Cancel` is
 * disabled and Escape does nothing. A refusal is shown in the dialog and unlocks it with
 * the lines and messages as sent; a rebase that ran (done, or stopped on a conflict)
 * closes it.
 *
 * Under a `Reword` line its message opens in a field; under a line others are squashed
 * into, the joined message, prefilled as Git joins messages. What the person leaves in a
 * field is sent byte for byte; a field left as it was sends nothing (a reword is then a
 * pick, a joined message is joined by the core from the stored messages). A field others
 * are joined into never shows leading blank lines, as Git keeps none there (`messageOf`
 * decides what a field shows and what is sent alike). A commit whose message is not
 * stored as UTF-8 cannot be reworded or joined, and where Git replays it the line says
 * Git saves its message as UTF-8. A dropped line is struck through and stays.
 *
 * Opened with a preset (the run menu's `Squash N commits…` or `Drop N commits…`), the
 * listed lines start with its action, set once when the list is read. A preset action is
 * not an edit: Escape closes an untouched dialog without asking. A preset naming a commit
 * the list does not hold shows `NOT_ALL_ON_BRANCH` in place of the list.
 *
 * Keys in the list: Up / Down move the focus, `p` `r` `s` `f` `d` set the focused line's
 * action (never while a text field or a menu has the focus), Alt+Up / Alt+Down move it,
 * Enter does nothing. Escape cancels, asking first when a message was typed.
 *
 * Subjects, short ids and the branch names in the title go through `oneLine`. Shown as
 * they are: the warning line's remote-tracking branch name (`warningText`), the core's
 * message when it refuses the read or the rebase, and the message fields, which hold the
 * messages as stored so they can be edited.
 *
 * What `Rebase` sends (`rebase_interactive`, through the write gate): where the list
 * started, the branch, its tip and base as read, and each line's id, action and edited
 * message (`toPlan`). The core looks again and refuses, running nothing, among other
 * cases when the range changed since the read, another operation is in progress, tracked
 * files have changes, nothing would be left, a join has no kept line below it, or a new
 * message is empty.
 */
import { memo, useCallback, useEffect, useId, useMemo, useReducer, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { commands, type CoreError, type RebaseAction, type RebaseFrom, type RebaseList_Serialize as RebaseList, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { useStatus } from "../changes/statusStore";
import { confirm } from "../confirm/confirm";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { ACTIONS, actionBlock, blocker, initialLines, lineInfo, messageOf, move, moveTo, NOT_ALL_ON_BRANCH, presetFits, presetLines, reducePlan, resultText, setAction, setMessage, toPlan, typed, utf8Note, warningText, type Line, type RebasePreset } from "./plan";

/** Why `Rebase` is disabled while tracked files have changes or files are conflicted; the core refuses changes in tracked files in the same words. */
export const UNCOMMITTED = "Commit or stash your changes first.";
/** Escape's question with a typed message, when an error left the rebase Git began in progress. */
const LEFT_IN_PROGRESS = "The rebase Git began stays in progress: continue or abort it in the conflict banner. The messages you typed here are lost.";
/** Shown when the rebase was cancelled while it ran. */
export const CANCELLED = "The rebase was cancelled. If Git had begun it, the conflict banner shows it in progress: continue or abort it there.";
/** The note under a line whose message is not stored as UTF-8 and that Git replays (`utf8Note`). */
export const SAVED_AS_UTF8 = "Git saves this message as UTF-8 when it rewrites the commit.";

/** The dialog's props. */
type Props = {
  /** The repository. */
  bench: Workbench;
  /** Where the list starts: sent to `rebase_list` and back in the plan. */
  from: RebaseFrom;
  /** For `Rebase interactively onto NAME…`: NAME, as shown. */
  ontoName: string | null;
  /** Actions set on the listed lines when the list is read (the run menu's squash or drop). */
  preset?: RebasePreset;
  /** Closes the dialog: after a rebase that ran, or a cancel. */
  onClose: () => void;
};

/** The letter keys that set the focused line's action. */
const KEYS: Record<string, RebaseAction> = { p: "Pick", r: "Reword", s: "Squash", f: "Fixup", d: "Drop" };

/** Whether `status` has changes Git would refuse to rebase over: staged, unstaged in tracked files, conflicted. */
function uncommitted(status: Status | null): boolean {
  if (!status) return false;
  return status.staged.length > 0 || status.conflicted.length > 0 || status.unstaged.some((f) => f.kind !== "Untracked");
}

/** The interactive rebase dialog for `bench`'s current branch; see the file's comment. */
export function RebaseDialog({ bench, from, ontoName, preset, onClose }: Props) {
  const repoId = bench.repoId;
  const [list, setList] = useState<RebaseList | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  // The lines and the lock: while the core works on what was sent, no change of the lines
  // takes effect, whatever asked for it (`reducePlan`).
  const [plan, change] = useReducer(reducePlan, { lines: [], locked: false });
  const lines = plan.lines;
  const sending = plan.locked;
  const edit = useCallback((e: (ls: Line[]) => Line[]) => change({ kind: "edit", edit: e }), []);
  const [focus, setFocus] = useState(0);
  // For the stable callbacks below.
  const lockedRef = useRef(false);
  lockedRef.current = sending;
  const [refusal, setRefusal] = useState<string | null>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const status = useStatus(repoId);
  const running = useWriteInFlight(repoId);
  const titleId = useId();
  const listRef = useRef<HTMLOListElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const rebaseRef = useRef<HTMLButtonElement>(null);
  const focusRebase = useRef(false);
  const focusAfter = useRef<number | null>(null);

  useEffect(() => {
    let alive = true;
    commands.rebaseList(repoId, from).then(
      (l) => {
        if (!alive) return;
        const lines = initialLines(l);
        // A preset acts on the commits it names or on none: never on the part the list holds.
        if (!presetFits(lines, preset)) return setFailed(NOT_ALL_ON_BRANCH);
        setList(l);
        change({ kind: "load", lines: presetLines(lines, preset) });
        focusAfter.current = 0;
      },
      (e) => alive && setFailed(toCoreError(e).message),
    );
    return () => {
      alive = false;
    };
  }, []);

  // After a move or a key, the focus follows the line it belongs to.
  useEffect(() => {
    if (focusAfter.current === null) return;
    const at = focusAfter.current;
    focusAfter.current = null;
    listRef.current?.querySelectorAll<HTMLElement>("[data-row]")[at]?.focus();
  });

  // After a refusal unlocks the dialog, the focus goes back to `Rebase`, or to `Cancel` when `Rebase` is disabled.
  useEffect(() => {
    if (!focusRebase.current || sending) return;
    focusRebase.current = false;
    (why === null ? rebaseRef : cancelRef).current?.focus();
  });

  const onto = ontoName !== null;
  const info = useMemo(() => lineInfo(lines), [lines]);
  const why = list ? (sending ? "Rebasing…" : (busyText(running) ?? (uncommitted(status) ? UNCOMMITTED : blocker(list, lines, onto)))) : null;

  function cancel() {
    // While the core works the rebase is not cancelled: nothing closes the dialog but its answer.
    if (sending) return;
    if (!typed(lines)) return onClose();
    void confirm({
      title: "Discard the messages you typed?",
      // An error can leave the rebase Git began in progress: it is not cancelled then.
      body: status?.in_progress === "Rebase" ? LEFT_IN_PROGRESS : "The rebase is cancelled and the messages you typed are lost.",
      action: "Discard",
      danger: true,
    }).then((yes) => yes && onClose());
  }

  function run() {
    if (!list || why !== null) return;
    const sent = toPlan(list, from, lines);
    // A drag in progress ends without moving anything.
    setDrag(null);
    change({ kind: "lock" });
    setRefusal(null);
    // A failure is shown here while the dialog is open; once it is closed, as a notice.
    const here = (e: CoreError) => {
      if (!alive.current) return false;
      setRefusal(e.message);
      return true;
    };
    void write(bench, `Rebasing ${list.branch} interactively`, (opId) => commands.rebaseInteractive(repoId, sent, opId), here).then((r) => {
      if (!alive.current) return;
      if (r?.ok) return onClose();
      // A cancel from the palette or the running indicator is the core's answer too: said here, since
      // Git may have begun.
      if (r && !r.ok && r.error.kind === "Cancelled") setRefusal(CANCELLED);
      focusRebase.current = true;
      change({ kind: "unlock" });
    });
  }

  function moveLine(i: number, by: -1 | 1) {
    if (sending || move(lines, i, by) === lines) return;
    edit((ls) => move(ls, i, by));
    setFocus(i + by);
    focusAfter.current = i + by;
  }

  function onListKey(e: KeyboardEvent<HTMLOListElement>) {
    // Keys typed in a field or a menu are theirs.
    const row = e.target instanceof HTMLElement && e.target.dataset.row !== undefined ? Number(e.target.dataset.index) : null;
    if (row === null || Number.isNaN(row)) return;
    if (sending) {
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown" && e.key !== "Tab") e.preventDefault();
      if (e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    }
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      const by = e.key === "ArrowUp" ? -1 : 1;
      if (e.altKey) return moveLine(row, by);
      const to = Math.max(0, Math.min(lines.length - 1, row + by));
      setFocus(to);
      focusAfter.current = to;
      return;
    }
    if (e.key === "Enter") return e.preventDefault();
    const action = !e.metaKey && !e.ctrlKey && !e.altKey ? KEYS[e.key.toLowerCase()] : undefined;
    if (action && allowed(row, action)) {
      e.preventDefault();
      edit((ls) => setAction(ls, row, action));
    }
  }

  /** Whether line `i` may take `action`: the oldest line cannot be joined into anything, nor a message not stored as UTF-8 reworded or joined. */
  function allowed(i: number, action: RebaseAction): boolean {
    if ((action === "Squash" || action === "Fixup") && i === lines.length - 1) return false;
    return actionBlock(lines, i, action) === null;
  }

  // Stable, so a line redraws only when what it shows changes.
  const onAction = useCallback((i: number, a: RebaseAction) => edit((ls) => setAction(ls, i, a)), [edit]);
  const onMessage = useCallback((i: number, text: string) => edit((ls) => setMessage(ls, i, text)), [edit]);

  // Dragging a line by its handle. The lines' middles are measured once, when it starts,
  // not on every move; how far the list has scrolled since (a wheel under the held line),
  // heard from its scroll events, is added to the pointer, so a middle is still compared
  // with the point of the list under it.
  const [drag, setDrag] = useState<{ from: number; to: number } | null>(null);
  const middles = useRef<number[]>([]);
  const scrolled = useRef({ atStart: 0, now: 0 });
  const dragStart = useCallback((i: number, e: PointerEvent<HTMLElement>) => {
    e.preventDefault();
    if (lockedRef.current) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    middles.current = [...(listRef.current?.querySelectorAll<HTMLElement>("[data-row]") ?? [])].map((o) => {
      const r = o.getBoundingClientRect();
      return r.top + r.height / 2;
    });
    const top = listRef.current?.scrollTop ?? 0;
    scrolled.current = { atStart: top, now: top };
    setDrag({ from: i, to: i });
  }, []);
  function dragMove(e: PointerEvent<HTMLElement>) {
    if (!drag) return;
    const y = e.clientY + scrolled.current.now - scrolled.current.atStart;
    let to = middles.current.findIndex((middle) => y < middle);
    if (to < 0) to = middles.current.length - 1;
    else if (to > drag.from) to -= 1;
    if (to !== drag.to) setDrag({ ...drag, to });
  }
  function dragEnd() {
    if (!drag) return;
    setDrag(null);
    if (sending) return;
    edit((ls) => moveTo(ls, drag.from, drag.to));
    setFocus(drag.to);
    focusAfter.current = drag.to;
  }

  const count = list?.commits.length ?? 0;
  const title = list ? `Rebase ${count} ${count === 1 ? "commit" : "commits"} of ${oneLine(list.branch)}` : "Rebase interactively";
  const where = list ? (onto ? `onto ${oneLine(ontoName ?? "")}` : list.base ? `onto ${list.base.slice(0, 7)}` : "from the first commit") : "";
  const warning = list ? warningText(list) : null;

  return (
    <Modal rank="dialog" initialFocus={() => listRef.current?.querySelector<HTMLElement>("[data-row]") ?? cancelRef.current} onEscape={cancel}>
      {() => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex max-h-full w-full max-w-3xl flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <div className="flex items-baseline gap-3">
            <h2 id={titleId} className="min-w-0 flex-1 truncate font-semibold">
              {title}
            </h2>
            <span className="shrink-0 font-mono text-xs text-fg-muted">{where}</span>
          </div>
          {failed !== null && <p className="select-text text-danger">{failed}</p>}
          {refusal !== null && <p className="select-text text-danger">{refusal}</p>}
          {failed === null && !list && <p className="text-fg-muted">Reading the commits…</p>}
          {list && (
            <ol
              ref={listRef}
              aria-label="Commits, newest first"
              className="min-h-0 flex-1 overflow-y-auto rounded border border-border"
              onKeyDown={onListKey}
              onPointerMove={dragMove}
              onPointerUp={dragEnd}
              onPointerCancel={() => setDrag(null)}
              onScroll={drag ? (e) => (scrolled.current.now = e.currentTarget.scrollTop) : undefined}
            >
              {lines.map((line, i) => (
                <Row
                  key={line.id}
                  line={line}
                  index={i}
                  oldest={i === lines.length - 1}
                  focused={i === focus}
                  dropTarget={drag !== null && drag.to === i && drag.from !== i}
                  message={messageOf(lines, i, info)}
                  joined={info[i].joined.some((j) => lines[j].action === "Squash")}
                  blocked={blockedActions(lines, i)}
                  note={list !== null && utf8Note(list, lines, i, onto)}
                  locked={sending}
                  onFocus={setFocus}
                  onAction={onAction}
                  onMessage={onMessage}
                  onHandle={dragStart}
                />
              ))}
            </ol>
          )}
          {warning && <p className="text-xs text-warn">{warning}</p>}
          <div className="flex items-center gap-2">
            <p className="min-w-0 flex-1 text-xs text-fg-muted">
              {list && resultText(lines)}
              {list && uncommitted(status) && <span className="ml-2 text-danger">{UNCOMMITTED}</span>}
            </p>
            <button
              ref={cancelRef}
              type="button"
              disabled={sending}
              className="rounded border border-border px-3 py-1 hover:bg-surface disabled:text-fg-muted disabled:hover:bg-transparent"
              onClick={cancel}
            >
              Cancel
            </button>
            {list && (
              <button
                ref={rebaseRef}
                type="button"
                disabled={why !== null}
                title={why ?? undefined}
                onClick={run}
                className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
              >
                {sending ? "Rebasing…" : "Rebase"}
              </button>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}

/** For each action line `i` may not take for a reason the person is told, that reason. */
function blockedActions(lines: Line[], i: number): Partial<Record<RebaseAction, string>> {
  const blocked: Partial<Record<RebaseAction, string>> = {};
  for (const a of ACTIONS) {
    const why = actionBlock(lines, i, a);
    if (why !== null) blocked[a] = why;
  }
  // The same object for every line with none, so a line redraws only when it changes.
  return Object.keys(blocked).length > 0 ? blocked : NONE_BLOCKED;
}
/** The one empty set of refused actions, shared by every line with none. */
const NONE_BLOCKED: Partial<Record<RebaseAction, string>> = Object.freeze({});

/** One line's props. */
type RowProps = {
  /** The line shown. */
  line: Line;
  /** Its place in the list, newest first. */
  index: number;
  /** It is the last (oldest) line: it cannot be joined into anything. */
  oldest: boolean;
  /** It is the one line in the tab order. */
  focused: boolean;
  /** A dragged line would land here: a mark above it. */
  dropTarget: boolean;
  /** The message its field shows, or null for no field. */
  message: string | null;
  /** Lines are squashed into it: the field holds the joined message. */
  joined: boolean;
  /** Why each action it may not take is refused (the oldest line's joins are refused without words). */
  blocked: Partial<Record<RebaseAction, string>>;
  /** It shows {@link SAVED_AS_UTF8}. */
  note: boolean;
  /** While the core works: nothing changes. */
  locked: boolean;
  /** It received the focus. */
  onFocus: (i: number) => void;
  /** An action was chosen in its menu. */
  onAction: (i: number, a: RebaseAction) => void;
  /** Its message field was edited. */
  onMessage: (i: number, text: string) => void;
  /** A press on its drag handle: a drag starts. */
  onHandle: (i: number, e: PointerEvent<HTMLElement>) => void;
};

/** One line: its handle, its action menu, its short id and subject (through `oneLine`), its note and its message field. Redrawn only when its props change. */
const Row = memo(function Row({ line, index, oldest, focused, dropTarget, message, joined, blocked, note, locked, onFocus, onAction, onMessage, onHandle }: RowProps) {
  const id = oneLine(line.shortId);
  const dropped = line.action === "Drop";
  return (
    <li className={`border-b border-line last:border-b-0 ${dropTarget ? "border-t-2 border-t-accent" : ""}`}>
      <div
        data-row=""
        role="group"
        aria-label={`${id} ${oneLine(line.subject)}: ${line.action}`}
        data-index={index}
        tabIndex={focused ? 0 : -1}
        onFocus={() => onFocus(index)}
        className={`flex items-center gap-2 px-2 py-1 outline-none focus-visible:bg-surface ${dropped ? "text-fg-muted line-through" : ""}`}
      >
        <span
          aria-hidden="true"
          title="Drag to move"
          className="touch-none select-none text-fg-muted"
          onPointerDown={(e) => onHandle(index, e)}
        >
          ⠿
        </span>
        <select
          aria-label={`Action for ${id}`}
          value={line.action}
          tabIndex={-1}
          disabled={locked}
          onChange={(e) => onAction(index, e.currentTarget.value as RebaseAction)}
          className="w-20 shrink-0 rounded border border-border bg-bg px-1 py-0.5 text-xs no-underline"
        >
          {ACTIONS.map((a) => (
            <option key={a} value={a} disabled={(oldest && (a === "Squash" || a === "Fixup")) || blocked[a] !== undefined} title={blocked[a]}>
              {a}
            </option>
          ))}
        </select>
        <span className="shrink-0 font-mono text-xs text-fg-muted">{id}</span>
        <span className="min-w-0 flex-1 truncate" title={oneLine(line.subject)}>
          {oneLine(line.subject)}
        </span>
      </div>
      {note && <p className="mx-2 mb-1 text-xs text-fg-muted">{SAVED_AS_UTF8}</p>}
      {message !== null && (
        <textarea
          aria-label={`${joined ? "Joined message" : "New message"} for ${id}`}
          value={message}
          spellCheck={false}
          rows={Math.min(8, Math.max(3, message.split("\n").length))}
          readOnly={locked}
          onChange={(e) => onMessage(index, e.currentTarget.value)}
          className="mx-2 mb-1.5 block w-[calc(100%-1rem)] resize-y rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
        />
      )}
    </li>
  );
});
