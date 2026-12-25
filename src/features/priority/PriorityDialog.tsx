/**
 * Choosing and ordering the repository's priority branches. Mounted while open only.
 *
 * A row per name on the list, in order: the branch's number (its place among the names
 * that are branches; a name with no branch has none and says `no such branch`), then
 * buttons that move it one place up or down and take it off the list. Below, a picker of
 * the local branches not on the list adds the chosen one at the end; it is disabled when
 * the list is full. Every press saves the whole new list at once, so the left panel and
 * the graph behind follow; there is no Cancel, only Done (or Escape).
 *
 * The rows follow the list as the store holds it and the branches as last read, so a
 * branch deleted or renamed while the dialog is open turns to `no such branch` and keeps
 * its buttons. After a move the focus stays with the moved name (on its other arrow when
 * the one pressed is now disabled); after a removal it goes to the next row's removal, or
 * the picker, or Done; after an addition it stays on the picker (Done once the list is full).
 */
import { useId, useLayoutEffect, useRef, useState } from "react";
import type { RepoId } from "../../ipc/bindings";
import { ArrowDownIcon, ArrowUpIcon, CloseIcon } from "../icons/icons";
import { Modal } from "../layout/Modal";
import { MAX_PRIORITY, ranked, setPriority, usePriority } from "./priority";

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
type Follow = { name: string; button: "up" | "down" } | { removedAt: number } | "picker";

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
  const done = useRef<HTMLButtonElement>(null);
  const [follow, setFollow] = useState<Follow | null>(null);

  const numbers = new Map(ranked(list, locals).map((n, i) => [n, i + 1] as const));
  const offered = locals.filter((b) => !list.includes(b.name));
  const full = list.length >= MAX_PRIORITY;

  /** Saves `next`, shown at once; the focus goes as `then` says. */
  function save(next: string[], then: Follow) {
    void setPriority(repoId, next);
    setFollow(then);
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
                const n = numbers.get(name);
                return (
                  <li key={name} className="flex items-center gap-2 rounded py-0.5 pl-1 hover:bg-surface">
                    <span className="w-4 shrink-0 text-right text-xs text-fg-muted tabular-nums">{n ?? ""}</span>
                    <span className="min-w-0 flex-1 truncate font-mono text-xs" title={name}>
                      {name}
                    </span>
                    {n === undefined && <span className="shrink-0 text-xs text-fg-muted">no such branch</span>}
                    <button
                      type="button"
                      aria-label={`Move ${name} up`}
                      title={`Move ${name} up`}
                      disabled={i === 0}
                      className={ICON_BUTTON}
                      onClick={() => move(i, -1)}
                    >
                      <ArrowUpIcon className="size-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`Move ${name} down`}
                      title={`Move ${name} down`}
                      disabled={i === list.length - 1}
                      className={ICON_BUTTON}
                      onClick={() => move(i, 1)}
                    >
                      <ArrowDownIcon className="size-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`Remove ${name} from the priority branches`}
                      title={`Remove ${name} from the priority branches`}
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
