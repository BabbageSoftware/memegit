/**
 * Choosing and ordering the repository's priority branches. Mounted while open only.
 *
 * A row per entry on the list, in order. A name shows the branch's number (its place among
 * the branches the list stands for); a name with no branch says `no such branch`, and one
 * whose branch exists but gets no place (patterns above it took all 16) says `past the
 * 16th place`. A pattern (an entry with `*` or `?`) shows, in place of a number, what it
 * stands for: `N branches`, or `N of M branches` when some of the M branches it could
 * take get no place, or `no branch matches`; the names it places are in its tooltip and in
 * its buttons' description. Each row has buttons that move the entry one place up or down
 * and take it off the list. Below, a picker of the local branches neither on the list nor
 * placed by a pattern adds the chosen one at the end, and a field adds a pattern at the end
 * once the core accepts it (a refusal is said at the field, again on each refused press);
 * both are disabled when the list is full, or when it already stands for 16 branches (what
 * they add would get no place). Every press saves the whole new list at once, so the left panel and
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
import { useId, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from "react";
import type { RepoId } from "../../ipc/bindings";
import { ArrowDownIcon, ArrowUpIcon, CloseIcon } from "../icons/icons";
import { Modal } from "../layout/Modal";
import { oneLine } from "../oplog/text";
import { MAX_PRIORITY, NO_PLACE, isPattern, matches, patternRefusal, placedOf, priorityOf, setPriority, usePriority } from "./priority";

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
/** Why nothing more can be added: the list holds 16 entries. */
const FULL = `The priority list is full (${MAX_PRIORITY} branches).`;

/** One row of the dialog: an entry, its number when it has one, and what it says beside it. */
type Row = {
  /** The entry as saved. */
  entry: string;
  /** Its place among the branches the list stands for (a placed name only). */
  number: number | undefined;
  /** What the row says beside the entry, or `null` (a placed name says nothing more). */
  note: string | null;
  /** The branches a pattern row places, in order (empty for a name). */
  placed: readonly string[];
};

/**
 * The rows of `list` over `locals`, and the branches the picker offers. Made once per list
 * and per references read (not per render: typing in the pattern field changes neither).
 */
function rowsOf(list: readonly string[], locals: readonly { name: string }[]) {
  const placed = placedOf(list, locals);
  const numbers = new Map(placed.map((p, i) => [p.name, i + 1] as const));
  const exists = new Set(locals.map((b) => b.name));
  const exact = new Set(list.filter((e) => !isPattern(e)));
  const byPattern = new Map<string, string[]>();
  for (const p of placed) if (p.pattern !== null) byPattern.set(p.pattern, [...(byPattern.get(p.pattern) ?? []), p.name]);
  // The branches placed by the entries above the row being made.
  const earlier = new Set<string>();
  const rows: Row[] = list.map((entry) => {
    if (!isPattern(entry)) {
      const number = numbers.get(entry);
      if (number !== undefined) earlier.add(entry);
      return { entry, number, note: rowNote(number !== undefined, exists.has(entry)), placed: [] };
    }
    const mine = byPattern.get(entry) ?? [];
    // What it could take: its matches no name on the list names and no entry above took.
    let any = false;
    let could = 0;
    for (const { name } of locals) {
      if (!matches(entry, name)) continue;
      any = true;
      if (!exact.has(name) && !earlier.has(name)) could++;
    }
    for (const name of mine) earlier.add(name);
    return { entry, number: undefined, note: patternNote(mine.length, could, any), placed: mine };
  });
  const viaPattern = new Set([...byPattern.values()].flat());
  const offered = locals.filter((b) => !list.includes(b.name) && !viaPattern.has(b.name));
  return { rows, offered, standsFor: placed.length };
}

/** What a name's row says: nothing when placed, else why it has no number. */
function rowNote(placed: boolean, exists: boolean): string | null {
  if (placed) return null;
  return exists ? "past the 16th place" : "no such branch";
}

/**
 * What a pattern's row says: it places `n` of the `could` branches it could take; `any`
 * tells whether it matches a branch at all (one named on the list or taken above counts).
 */
function patternNote(n: number, could: number, any: boolean): string {
  if (!any) return "no branch matches";
  if (n < could) return `${n} of ${could} branches`;
  return n === 1 ? "1 branch" : `${n} branches`;
}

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
  // Counts the refusals, so the same one said again is a new alert and is announced again.
  const [refused, setRefused] = useState(0);
  const rowsId = useId();
  const done = useRef<HTMLButtonElement>(null);
  const [follow, setFollow] = useState<Follow | null>(null);

  const { rows, offered, standsFor } = useMemo(() => rowsOf(list, locals), [list, locals]);
  // Why nothing can be added now, or `null`: an entry that could get no place is never added.
  const closed = list.length >= MAX_PRIORITY ? FULL : standsFor >= MAX_PRIORITY ? NO_PLACE : null;
  const full = closed !== null;

  /** Says `why` at the pattern field, as a new alert even when it is the same sentence. */
  function refuse(why: string) {
    setRefusal(why);
    setRefused((n) => n + 1);
  }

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
    const filled = now.length >= MAX_PRIORITY ? FULL : placedOf(now, locals).length >= MAX_PRIORITY ? NO_PLACE : null;
    const no = why ?? (now.includes(typed) ? ALREADY : filled);
    if (no !== null) {
      refuse(no);
      return;
    }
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
              {rows.map(({ entry: name, number: n, note, placed }, i) => {
                const shown = oneLine(name);
                // The names a pattern places, for the pointer (title) and for the keyboard and
                // screen readers (the buttons' description): at most 16.
                const names = placed.map(oneLine);
                const described = names.length > 0 ? `${rowsId}-${i}` : undefined;
                return (
                  <li key={name} className="flex items-center gap-2 rounded py-0.5 pl-1 hover:bg-surface">
                    <span className="w-4 shrink-0 text-right text-xs text-fg-muted tabular-nums">{n ?? ""}</span>
                    <span className="min-w-0 flex-1 truncate font-mono text-xs" title={shown}>
                      {shown}
                    </span>
                    {note !== null && (
                      <span className="shrink-0 text-xs text-fg-muted" title={names.length > 0 ? names.join("\n") : undefined}>
                        {note}
                      </span>
                    )}
                    {described && (
                      <span id={described} hidden>
                        {`Stands for ${names.join(", ")}`}
                      </span>
                    )}
                    <button
                      type="button"
                      aria-describedby={described}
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
                      aria-describedby={described}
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
                      aria-describedby={described}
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
              title={closed ?? undefined}
              onChange={(e) => {
                const name = e.currentTarget.value;
                if (name !== "") save([...list, name], "picker");
              }}
              className="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent disabled:text-fg-muted"
            >
              <option value="">choose a local branch</option>
              {offered.map((b) => (
                <option key={b.name} value={b.name}>
                  {oneLine(b.name)}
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
                title={closed ?? undefined}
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
              <p key={refused} id={refusalId} role="alert" className="select-text text-xs break-words text-danger">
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
