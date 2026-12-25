/**
 * One picker of the Create pull request dialog: Into (one branch), Reviewers, Assignees
 * and Labels (several). A labelled group holds the chosen entries as removable chips and
 * a type-to-filter field; the entries that match are listed under it once a click,
 * typing or Down in the field opens the list (not the focus alone, so a freshly opened
 * dialog closes on one Escape and Tab opens nothing), chosen ones ticked, and the last
 * line says `Showing the first 1,000.` when the list was cut there. The list closes when
 * the field loses the focus or is disabled. While the list loads the picker says
 * `Loading…`; when it failed, its own sentence and `Try again`.
 *
 * Keys in the field: Down opens the list and moves through the entries listed, Up moves
 * back, Enter chooses or unchooses the one marked (Up and Enter only while the list is
 * shown), Backspace in an empty field removes the last chip, Escape closes the list (the
 * dialog lets it through to the field while the focused field's list is shown). A click
 * on an entry does the same as Enter. Past the limit nothing more can be chosen: the
 * entries not chosen are marked disabled. In a single picker, choosing replaces.
 *
 * Every name (a branch, a login, a label) is shown as plain text on one line (`oneLine`),
 * never as HTML, and is never put in a tip.
 */
import { useEffect, useId, useMemo, useState, type KeyboardEvent } from "react";
import { oneLine } from "../oplog/text";
import { LOADING, SHOWING_FIRST, TRY_AGAIN } from "./pullText";

/** A picker's list: loading, failed, or the entries (`capped` past 1,000). */
export type PickState<T> = { kind: "loading" } | { kind: "failed" } | { kind: "ready"; entries: readonly T[]; capped: boolean };

/** What a picker is given by the dialog. */
type Props<T> = {
  /** The picker's name, shown above it and spoken for the field and the list. */
  label: string;
  /** The field's placeholder (`Add reviewers…`); none for Into. */
  placeholder?: string;
  /** The list to choose from, as loaded. */
  state: PickState<T>;
  /** The sentence when the list failed. */
  failed?: string;
  /** `Try again` after a failure: the dialog asks for the list once more. */
  onRetry?: () => void;
  /** An entry's name: what is shown, filtered on and chosen. */
  nameOf: (entry: T) => string;
  /** An entry's colour, six hexadecimal digits; null for none (no dot). */
  colourOf?: (entry: T) => string | null;
  /** The names chosen, in the order chosen; shown as chips. */
  chosen: readonly string[];
  /** Told the whole new choice on each change. */
  onChange: (next: string[]) => void;
  /** The most names chosen; past it the entries not chosen are disabled. */
  limit: number;
  /** One entry at most; choosing another replaces it. */
  single?: boolean;
  /** Disabled while a create runs (and always for Into into a fork's parent): nothing can be chosen or removed. */
  disabled: boolean;
};

/** A colour drawn only when it is exactly six hexadecimal digits, so GitHub's text never reaches a style. */
const HEX = /^[0-9a-fA-F]{6}$/;

/** A label's colour as a small dot, hidden from screen readers; nothing for no colour or one not `HEX`. */
function Dot({ colour }: { colour: string | null | undefined }) {
  if (!colour || !HEX.test(colour)) return null;
  return <span data-dot="" aria-hidden="true" className="size-2 shrink-0 rounded-full ring-1 ring-border" style={{ backgroundColor: `#${colour}` }} />;
}

/** One picker: chips for what is chosen, a filter field and the list under it; see the header. */
export function Picker<T>({ label, placeholder, state, failed, onRetry, nameOf, colourOf, chosen, onChange, limit, single = false, disabled }: Props<T>) {
  const labelId = useId();
  const listId = useId();
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(0);
  // Disabled under the focus, a field may get no blur: its list is closed all the same.
  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  const entries = state.kind === "ready" ? state.entries : [];
  const shown = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    return needle === "" ? entries : entries.filter((e) => nameOf(e).toLowerCase().includes(needle));
  }, [entries, filter, nameOf]);
  const marked = Math.min(at, Math.max(0, shown.length - 1));
  const full = !single && chosen.length >= limit;
  const colours = useMemo(() => new Map(entries.map((e) => [nameOf(e), colourOf?.(e) ?? null])), [entries, nameOf, colourOf]);

  function toggle(name: string) {
    if (disabled) return;
    if (chosen.includes(name)) onChange(chosen.filter((c) => c !== name));
    else if (single) onChange([name]);
    else if (!full) onChange([...chosen, name]);
  }

  function key(e: KeyboardEvent<HTMLInputElement>) {
    if (e.key === "ArrowDown") {
      setOpen(true);
      setAt(Math.min(marked + 1, Math.max(0, shown.length - 1)));
    } else if (e.key === "ArrowUp" && listed) setAt(Math.max(marked - 1, 0));
    else if (e.key === "Enter" && listed && !e.metaKey && !e.ctrlKey) {
      const entry = shown[marked];
      if (entry !== undefined) toggle(nameOf(entry));
    } else if (e.key === "Backspace" && filter === "" && chosen.length > 0) onChange(chosen.slice(0, -1));
    else if (e.key === "Escape" && listed) setOpen(false);
    else return;
    e.preventDefault();
  }

  const optionId = (i: number) => `${listId}-${i}`;
  const listed = open && !disabled && state.kind === "ready";

  return (
    <div role="group" aria-labelledby={labelId} className="flex flex-col gap-1">
      <span id={labelId} className="text-xs text-fg-muted">
        {label}
      </span>
      <div className="flex flex-wrap items-center gap-1 rounded border border-border bg-bg px-1 py-0.5 focus-within:border-accent">
        {chosen.length > 0 && (
          <ul aria-label={`${label} chosen`} className="contents">
            {chosen.map((name) => (
              <li key={name} className="flex max-w-full items-center gap-1 rounded-sm bg-surface py-px pr-0.5 pl-1.5 text-xs">
                <Dot colour={colours.get(name)} />
                <span className="truncate">{oneLine(name)}</span>
                <button
                  type="button"
                  aria-label={`Remove ${oneLine(name)}`}
                  disabled={disabled}
                  onClick={() => toggle(name)}
                  className="rounded-sm px-1 text-fg-muted hover:bg-raised hover:text-fg disabled:opacity-50"
                >
                  <span aria-hidden="true">×</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <input
          role="combobox"
          aria-label={label}
          aria-expanded={listed}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={listed && shown.length > 0 ? optionId(marked) : undefined}
          value={filter}
          placeholder={placeholder}
          disabled={disabled}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          autoComplete="off"
          onClick={() => setOpen(true)}
          onBlur={() => setOpen(false)}
          onKeyDown={key}
          onChange={(e) => {
            setFilter(e.target.value);
            setAt(0);
            setOpen(true);
          }}
          className="min-w-24 flex-1 bg-transparent px-1 py-0.5 text-xs outline-none"
        />
      </div>
      {state.kind === "loading" && <p className="text-xs text-fg-muted">{LOADING}</p>}
      {state.kind === "failed" && (
        <div className="flex items-center gap-2">
          <p className="text-xs text-fg-muted">{failed}</p>
          <button type="button" disabled={disabled} onClick={onRetry} className="rounded border border-border px-2 text-xs hover:bg-surface disabled:opacity-50">
            {TRY_AGAIN}
          </button>
        </div>
      )}
      {listed && (
        <ul
          id={listId}
          role="listbox"
          aria-label={label}
          aria-multiselectable={!single}
          // A press on the list keeps the field's focus, so the list stays open.
          onMouseDown={(e) => e.preventDefault()}
          className="max-h-40 overflow-y-auto rounded border border-border bg-bg py-0.5 text-xs"
        >
          {shown.map((entry, i) => {
            const name = nameOf(entry);
            const isChosen = chosen.includes(name);
            const off = !isChosen && full;
            return (
              <li
                key={name}
                id={optionId(i)}
                role="option"
                aria-selected={isChosen}
                aria-disabled={off}
                onClick={() => toggle(name)}
                className={`flex items-center gap-2 px-2 py-0.5 ${i === marked ? "bg-surface" : ""} ${off ? "text-fg-muted" : ""}`}
              >
                <span aria-hidden="true" className="w-3 shrink-0 text-accent">
                  {isChosen ? "✓" : ""}
                </span>
                <Dot colour={colourOf?.(entry)} />
                <span className="min-w-0 flex-1 truncate">{oneLine(name)}</span>
              </li>
            );
          })}
          {state.capped && (
            <li role="presentation" className="px-2 py-0.5 text-fg-muted">
              {SHOWING_FIRST}
            </li>
          )}
        </ul>
      )}
    </div>
  );
}
