/**
 * Choosing and ordering the repository's priority branches. Mounted while open only.
 *
 * A row per entry on the list, in order. A name shows the branch's number (its place among
 * the branches the list stands for; a name with no branch has none and says `no such
 * branch`). A pattern (an entry with `*` or `?`) shows, in place of a number, what it stands
 * for: `N branches`, their names in its tooltip, or `no branch matches`. Each row has
 * buttons that move the entry one place up or down and take it off the list. Below, a
 * picker of the local branches not on the list adds the chosen one at the end, and a field
 * adds a pattern at the end once the core accepts it (a refusal is said at the field); both
 * are disabled when the list is full. Every press saves the whole new list at once, so the left panel and
 * the graph behind follow; there is no Cancel, only Done (or Escape).
 *
 * The rows follow the list as the store holds it and the branches as last read, so a
 * branch deleted or renamed while the dialog is open turns to `no such branch` and keeps
 * its buttons. After a move the focus stays with the moved name (on its other arrow when
 * the one pressed is now disabled); after a removal it goes to the next row's removal, or
 * the picker, or Done; after an addition it stays on the picker or the pattern field (Done once
 * the list is full).
 *
 * Names and patterns are shown through `oneLine`, so a character that does not show is seen.
 */
import { useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import type { RepoId } from "../../ipc/bindings";
import { ArrowDownIcon, ArrowUpIcon, CloseIcon } from "../icons/icons";
import { Modal } from "../layout/Modal";
import { oneLine } from "../oplog/text";
import { MAX_PRIORITY, expand, isPattern, patternRefusal, priorityOf, setPriority, usePriority } from "./priority";

/** What the workspace hands the dialog. */
type Props = {
  /** The repository whose list is edited. */
  repoId: RepoId;
  /** The repository's local branches as last read. */
  locals: readonly { name: string }[];
  /** Done or Escape: the dialog closes (every change was sent when it was made). */
  onClose: () => void;
};

/** Where the focus goes once the list has changed. */
type Follow = { name: string; button: "up" | "down" } | { removedAt: number } | "picker" | "pattern";

/** The refusal shown at the pattern field for a pattern already on the list. */
const ALREADY = "This pattern is already on the list.";

/** A row's square icon buttons (up, down, remove): muted until hovered, faded while disabled. */
const ICON_BUTTON =
  "flex size-6 shrink-0 items-center justify-center rounded text-fg-muted hover:bg-surface hover:text-fg focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-fg-muted";

/** The modal dialog of `repoId`'s priority branches (see the file's header). */
export function PriorityDialog({ repoId, locals, onClose }: Props) {
  const list = usePriority(repoId);
  const titleId = useId();
  const helpId = useId();
  const pickerId = useId();
  const box = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLSelectElement>(null);
  const patternId = useId();
  const patternHintId = useId();
  const refusalId = useId();
  const patternField = useRef<HTMLInputElement>(null);
  const [pattern, setPattern] = useState("");
  const [refusal, setRefusal] = useState<string | null>(null);
  const done = useRef<HTMLButtonElement>(null);
  const [follow, setFollow] = useState<Follow | null>(null);

  const placed = expand(list, locals);
  const numbers = new Map(placed.map((p, i) => [p.name, i + 1] as const));
  const offered = locals.filter((b) => !list.includes(b.name));
  const full = list.length >= MAX_PRIORITY;

  /** Saves `next`, shown at once; the focus goes as `then` says. */
  function save(next: string[], then: Follow) {
    void setPriority(repoId, next);
    setFollow(then);
  }

  /** Adds the pattern typed at the end of the list, once the core accepts it; else says why at the field. */
  async function addPattern(e: FormEvent) {
    e.preventDefault();
    const typed = pattern;
    if (typed === "") return;
    const why = priorityOf(repoId).includes(typed) ? ALREADY : await patternRefusal(typed);
    // The list as it is now: another press may have changed it while the core answered.
    const now = priorityOf(repoId);
    if (why !== null || now.includes(typed)) {
      setRefusal(why ?? ALREADY);
      return;
    }
    if (now.length >= MAX_PRIORITY) return;
    setPattern("");
    setRefusal(null);
    save([...now, typed], "pattern");
  }

  function move(i: number, by: -1 | 1) {
    const next = [...list];
    [next[i], next[i + by]] = [next[i + by], next[i]];
    save(next, { name: list[i], button: by < 0 ? "up" : "down" });
  }

  useLayoutEffect(() => {
    if (follow === null) return;
    setFollow(null);
    const buttons = (i: number) => box.current?.querySelectorAll<HTMLButtonElement>(`li:nth-of-type(${i + 1}) button`);
    const pickerOrDone = picker.current && !picker.current.disabled ? picker.current : done.current;
    let target: HTMLElement | null | undefined;
    if (follow === "picker") target = pickerOrDone;
    else if (follow === "pattern") target = patternField.current && !patternField.current.disabled ? patternField.current : done.current;
    else if ("name" in follow) {
      const at = list.indexOf(follow.name);
      if (at < 0) return;
      const [up, down] = [...(buttons(at) ?? [])];
      const wanted = follow.button === "up" ? up : down;
      target = wanted && !wanted.disabled ? wanted : follow.button === "up" ? down : up;
    } else {
      const row = Math.min(follow.removedAt, list.length - 1);
      target = row >= 0 ? [...(buttons(row) ?? [])][2] : pickerOrDone;
    }
    target?.focus();
  }, [follow, list]);

  return (
    <Modal rank="dialog" initialFocus={() => (picker.current && !picker.current.disabled ? picker.current : done.current)} onEscape={onClose}>
      {() => (
        <div
          ref={box}
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-describedby={helpId}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Priority branches
          </h2>
          <p id={helpId} className="text-xs text-fg-muted">
            The first is the most significant: on top in the list, leftmost in the graph.
          </p>
          {list.length > 0 && (
            <ol className="flex flex-col">
              {list.map((name, i) => {
                const glob = isPattern(name);
                const n = glob ? undefined : numbers.get(name);
                const matched = glob ? placed.filter((p) => p.pattern === name).map((p) => p.name) : [];
                const shown = oneLine(name);
                return (
                  <li key={name} className="flex items-center gap-2 rounded py-0.5 pl-1 hover:bg-surface">
                    <span className="w-4 shrink-0 text-right text-xs text-fg-muted tabular-nums">{n ?? ""}</span>
                    <span className="min-w-0 flex-1 truncate font-mono text-xs" title={shown}>
                      {shown}
                    </span>
                    {glob && matched.length > 0 && (
                      <span className="shrink-0 text-xs text-fg-muted" title={matched.map(oneLine).join("\n")}>
                        {matched.length === 1 ? "1 branch" : `${matched.length} branches`}
                      </span>
                    )}
                    {glob && matched.length === 0 && <span className="shrink-0 text-xs text-fg-muted">no branch matches</span>}
                    {!glob && n === undefined && <span className="shrink-0 text-xs text-fg-muted">no such branch</span>}
                    <button
                      type="button"
                      aria-label={`Move ${shown} up`}
                      title={`Move ${shown} up`}
                      disabled={i === 0}
                      className={ICON_BUTTON}
                      onClick={() => move(i, -1)}
                    >
                      <ArrowUpIcon className="size-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`Move ${shown} down`}
                      title={`Move ${shown} down`}
                      disabled={i === list.length - 1}
                      className={ICON_BUTTON}
                      onClick={() => move(i, 1)}
                    >
                      <ArrowDownIcon className="size-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`Remove ${shown} from the priority branches`}
                      title={`Remove ${shown} from the priority branches`}
                      className={ICON_BUTTON}
                      onClick={() => save(list.filter((x) => x !== name), { removedAt: i })}
                    >
                      <CloseIcon className="size-3.5" />
                    </button>
                  </li>
                );
              })}
            </ol>
          )}
          <div className="flex items-center gap-2">
            <label htmlFor={pickerId} className="shrink-0 text-xs text-fg-muted">
              Add a branch:
            </label>
            <select
              id={pickerId}
              ref={picker}
              value=""
              disabled={full}
              title={full ? `The priority list is full (${MAX_PRIORITY} branches).` : undefined}
              onChange={(e) => {
                const name = e.currentTarget.value;
                if (name !== "") save([...list, name], "picker");
              }}
              className="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent disabled:text-fg-muted"
            >
              <option value="">choose a local branch</option>
              {offered.map((b) => (
                <option key={b.name} value={b.name}>
                  {b.name}
                </option>
              ))}
            </select>
          </div>
          <form className="flex flex-col gap-1" onSubmit={(e) => void addPattern(e)}>
            <div className="flex items-center gap-2">
              <label htmlFor={patternId} className="shrink-0 text-xs text-fg-muted">
                Add a pattern:
              </label>
              <input
                id={patternId}
                ref={patternField}
                type="text"
                value={pattern}
                disabled={full}
                title={full ? `The priority list is full (${MAX_PRIORITY} branches).` : undefined}
                aria-describedby={refusal === null ? patternHintId : `${patternHintId} ${refusalId}`}
                aria-invalid={refusal !== null}
                spellCheck={false}
                autoComplete="off"
                onChange={(e) => {
                  setPattern(e.currentTarget.value);
                  setRefusal(null);
                }}
                className="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent disabled:text-fg-muted"
              />
              <button
                type="submit"
                disabled={full || pattern === ""}
                className="shrink-0 rounded border border-border px-2 py-1 text-xs hover:bg-surface disabled:opacity-40 disabled:hover:bg-transparent"
              >
                Add
              </button>
            </div>
            <p id={patternHintId} className="text-xs text-fg-muted">
              * matches any characters, ? matches one. Example: release/*
            </p>
            {refusal !== null && (
              <p id={refusalId} role="alert" className="text-xs break-words text-danger">
                {refusal}
              </p>
            )}
          </form>
          <div className="flex justify-end">
            <button
              ref={done}
              type="button"
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface"
              onClick={onClose}
            >
              Done
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}
