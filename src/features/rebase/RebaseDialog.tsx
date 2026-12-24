/**
 * The interactive rebase dialog: the commits of the current branch, newest first, each
 * with one action (Pick, Reword, Squash, Fixup, Drop), in an order the person sets by
 * dragging a line's handle or with Alt+Up / Alt+Down. Mounted while open only.
 *
 * The list is read from the core when the dialog opens (`rebase_list`) and is a
 * snapshot: the core compares it with a fresh look when `Rebase` is pressed and refuses
 * if the branch changed. A refusal of the read is shown in place of the list.
 *
 * Under a `Reword` line its message opens in a field; under a line others are squashed
 * into, the joined message, prefilled as Git joins messages. What the person leaves in a
 * field is sent byte for byte. A dropped line is struck through and stays.
 *
 * Keys in the list: Up / Down move the focus, `p` `r` `s` `f` `d` set the focused line's
 * action (never while a text field or a menu has the focus), Alt+Up / Alt+Down move it,
 * Enter does nothing. Escape cancels, asking first when a message was edited.
 *
 * Every text from the repository (subjects, ids, branch names) goes through `oneLine`.
 */
import { memo, useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { commands, type RebaseAction, type RebaseFrom, type RebaseList_Serialize as RebaseList, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { useStatus } from "../changes/statusStore";
import { confirm } from "../confirm/confirm";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { ACTIONS, blocker, edited, initialLines, lineInfo, messageOf, move, moveTo, resultText, setAction, setMessage, toPlan, warningText, type Line } from "./plan";

export const UNCOMMITTED = "Commit or stash your changes first.";

type Props = {
  bench: Workbench;
  from: RebaseFrom;
  /** For `Rebase interactively onto NAME…`: NAME, as shown. */
  ontoName: string | null;
  onClose: () => void;
};

const KEYS: Record<string, RebaseAction> = { p: "Pick", r: "Reword", s: "Squash", f: "Fixup", d: "Drop" };

/** Whether `status` has changes Git would refuse to rebase over: staged, unstaged in tracked files, conflicted. */
function uncommitted(status: Status | null): boolean {
  if (!status) return false;
  return status.staged.length > 0 || status.conflicted.length > 0 || status.unstaged.some((f) => f.kind !== "Untracked");
}

export function RebaseDialog({ bench, from, ontoName, onClose }: Props) {
  const repoId = bench.repoId;
  const [list, setList] = useState<RebaseList | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [lines, setLines] = useState<Line[]>([]);
  const [focus, setFocus] = useState(0);
  const status = useStatus(repoId);
  const running = useWriteInFlight(repoId);
  const titleId = useId();
  const listRef = useRef<HTMLOListElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const focusAfter = useRef<number | null>(null);

  useEffect(() => {
    let alive = true;
    commands.rebaseList(repoId, from).then(
      (l) => {
        if (!alive) return;
        setList(l);
        setLines(initialLines(l));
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

  const onto = ontoName !== null;
  const info = useMemo(() => lineInfo(lines), [lines]);
  const why = list ? (busyText(running) ?? (uncommitted(status) ? UNCOMMITTED : blocker(list, lines, onto))) : null;

  function cancel() {
    if (!edited(lines)) return onClose();
    void confirm({
      title: "Discard the messages you typed?",
      body: "The rebase is cancelled and the messages you typed are lost.",
      action: "Discard",
      danger: true,
    }).then((yes) => yes && onClose());
  }

  function run() {
    if (!list || why !== null) return;
    const plan = toPlan(list, from, lines);
    onClose();
    void write(bench, `Rebasing ${list.branch} interactively`, (opId) => commands.rebaseInteractive(repoId, plan, opId));
  }

  function moveLine(i: number, by: -1 | 1) {
    const next = move(lines, i, by);
    if (next === lines) return;
    setLines(next);
    setFocus(i + by);
    focusAfter.current = i + by;
  }

  function onListKey(e: KeyboardEvent<HTMLOListElement>) {
    // Keys typed in a field or a menu are theirs.
    const row = e.target instanceof HTMLElement && e.target.dataset.row !== undefined ? Number(e.target.dataset.index) : null;
    if (row === null || Number.isNaN(row)) return;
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
      setLines(setAction(lines, row, action));
    }
  }

  /** Whether line `i` may take `action`: the oldest line cannot be joined into anything. */
  function allowed(i: number, action: RebaseAction): boolean {
    return !((action === "Squash" || action === "Fixup") && i === lines.length - 1);
  }

  // Stable, so a line redraws only when what it shows changes.
  const onAction = useCallback((i: number, a: RebaseAction) => setLines((ls) => setAction(ls, i, a)), []);
  const onMessage = useCallback((i: number, text: string) => setLines((ls) => setMessage(ls, i, text)), []);

  // Dragging a line by its handle.
  const [drag, setDrag] = useState<{ from: number; to: number } | null>(null);
  const dragStart = useCallback((i: number, e: PointerEvent<HTMLElement>) => {
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({ from: i, to: i });
  }, []);
  function dragMove(e: PointerEvent<HTMLElement>) {
    if (!drag) return;
    const options = [...(listRef.current?.querySelectorAll<HTMLElement>("[data-row]") ?? [])];
    let to = options.findIndex((o) => {
      const r = o.getBoundingClientRect();
      return e.clientY < r.top + r.height / 2;
    });
    if (to < 0) to = options.length - 1;
    else if (to > drag.from) to -= 1;
    if (to !== drag.to) setDrag({ ...drag, to });
  }
  function dragEnd() {
    if (!drag) return;
    setLines(moveTo(lines, drag.from, drag.to));
    setFocus(drag.to);
    focusAfter.current = drag.to;
    setDrag(null);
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
          {failed !== null && <p className="text-danger">{failed}</p>}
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
            <button ref={cancelRef} type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={cancel}>
              Cancel
            </button>
            {list && (
              <button
                type="button"
                disabled={why !== null}
                title={why ?? undefined}
                onClick={run}
                className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
              >
                Rebase
              </button>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}

type RowProps = {
  line: Line;
  index: number;
  oldest: boolean;
  focused: boolean;
  dropTarget: boolean;
  /** The message its field shows, or null for no field. */
  message: string | null;
  /** Lines are squashed into it: the field holds the joined message. */
  joined: boolean;
  onFocus: (i: number) => void;
  onAction: (i: number, a: RebaseAction) => void;
  onMessage: (i: number, text: string) => void;
  onHandle: (i: number, e: PointerEvent<HTMLElement>) => void;
};

const Row = memo(function Row({ line, index, oldest, focused, dropTarget, message, joined, onFocus, onAction, onMessage, onHandle }: RowProps) {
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
          onChange={(e) => onAction(index, e.currentTarget.value as RebaseAction)}
          className="w-20 shrink-0 rounded border border-border bg-bg px-1 py-0.5 text-xs no-underline"
        >
          {ACTIONS.map((a) => (
            <option key={a} value={a} disabled={oldest && (a === "Squash" || a === "Fixup")}>
              {a}
            </option>
          ))}
        </select>
        <span className="shrink-0 font-mono text-xs text-fg-muted">{id}</span>
        <span className="min-w-0 flex-1 truncate" title={oneLine(line.subject)}>
          {oneLine(line.subject)}
        </span>
      </div>
      {message !== null && (
        <textarea
          aria-label={`${joined ? "Joined message" : "New message"} for ${id}`}
          value={message}
          spellCheck={false}
          rows={Math.min(8, Math.max(3, message.split("\n").length))}
          onChange={(e) => onMessage(index, e.currentTarget.value)}
          className="mx-2 mb-1.5 block w-[calc(100%-1rem)] resize-y rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
        />
      )}
    </li>
  );
});
