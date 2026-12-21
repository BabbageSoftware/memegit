/**
 * The operation log (§7.6): every Git command memegit ran, newest first, with its exit
 * status; choosing one shows its output. Mounted only while the bottom panel shows it,
 * so a hidden log holds no entries.
 *
 * On mount it listens for `OpLogAdded` first, then reads the kept entries; an entry heard
 * both ways is listed once (by `seq`). The core keeps at most 500 entries, each output
 * capped at 64 KiB and already redacted; the panel keeps no more than the core does
 * ({@link MAX_ENTRIES}, the newest), renders one line per entry, and the output of the
 * entries opened only, in a bounded region that scrolls.
 *
 * Everything shown is text: commands and output may hold anything a remote or a hook
 * printed, so control and bidirectional characters are shown as code points.
 *
 * The entry a notice's link asks for (`target` in the panel state) is opened, marked,
 * scrolled to and focused, once per link followed; if the log no longer keeps it, the link
 * is told so and nothing is marked.
 */
import { useEffect, useRef, useState } from "react";
import { commands, events, type OpLogEntry } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { entryMissing, takeLink, useBottomPanel } from "../layout/panelState";
import { notifyError } from "./Notice";
import { visibleText } from "./text";

/** As many entries as the core keeps (`oplog::MAX_ENTRIES`). */
export const MAX_ENTRIES = 500;

/** `list` plus `added`, each `seq` once, oldest first, at most {@link MAX_ENTRIES}. */
function merge(list: OpLogEntry[], added: OpLogEntry[]): OpLogEntry[] {
  const bySeq = new Map<number, OpLogEntry>();
  for (const e of [...list, ...added]) bySeq.set(e.seq, e);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq).slice(-MAX_ENTRIES);
}

export function OpLogPanel() {
  // `null` until the kept entries are read.
  const [entries, setEntries] = useState<OpLogEntry[] | null>(null);
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const { target, asked } = useBottomPanel();
  const marked = useRef<HTMLLIElement>(null);

  useEffect(() => {
    let live = true;
    let early: OpLogEntry[] = [];
    let loaded = false;
    const started = events.opLogAdded.listen(({ payload }) => {
      if (!live) return;
      if (loaded) setEntries((list) => merge(list ?? [], [payload]));
      else early.push(payload);
    });
    commands.oplogList().then(
      (list) => {
        if (!live) return;
        loaded = true;
        setEntries(merge(list, early));
        early = [];
      },
      (e) => live && notifyError(toCoreError(e)),
    );
    return () => {
      live = false;
      started.then(
        (stop) => stop(),
        () => {},
      );
    };
  }, []);

  // The entry a link asked for, once per link followed (not again as entries arrive, so
  // an entry the person closed stays closed): opened, scrolled to and focused, or, if
  // the log no longer keeps it, reported missing.
  useEffect(() => {
    if (entries === null) return;
    const seq = takeLink();
    if (seq === null) return;
    if (!entries.some((e) => e.seq === seq)) return entryMissing(seq);
    setOpen((o) => (o.has(seq) ? o : new Set([...o, seq])));
    marked.current?.scrollIntoView?.({ block: "nearest" });
    marked.current?.querySelector("button")?.focus();
  }, [target, asked, entries]);

  if (entries === null) return <p className="p-3 text-xs text-fg-muted">Reading the operation log…</p>;
  if (entries.length === 0) return <p className="p-3 text-xs text-fg-muted">No Git command has run yet.</p>;

  const toggle = (seq: number) =>
    setOpen((o) => {
      const next = new Set(o);
      if (!next.delete(seq)) next.add(seq);
      return next;
    });

  return (
    <ul aria-label="Operation log" className="h-full overflow-y-auto font-mono text-xs">
      {[...entries].reverse().map((e) => {
        const isTarget = e.seq === target;
        const expanded = open.has(e.seq);
        return (
          <li
            key={e.seq}
            ref={isTarget ? marked : undefined}
            aria-current={isTarget || undefined}
            className={`mg-log-row border-b border-border ${isTarget ? "bg-surface outline-2 -outline-offset-2 outline-accent" : ""}`}
          >
            <button
              aria-expanded={expanded}
              className="flex w-full items-baseline gap-3 px-3 py-0.5 text-left hover:bg-surface"
              onClick={() => toggle(e.seq)}
            >
              <span className="shrink-0 text-fg-muted">{new Date(e.started_ms).toLocaleTimeString()}</span>
              <bdi data-command="" className="min-w-0 flex-1 truncate">
                {visibleText(e.command)}
              </bdi>
              <span className={`shrink-0 ${e.exit_code === 0 ? "text-fg-muted" : "text-danger"}`}>{status(e)}</span>
            </button>
            {expanded && (
              <pre className="mx-3 mb-1 max-h-60 overflow-auto rounded bg-surface p-2 break-words whitespace-pre-wrap [unicode-bidi:isolate]">
                {e.output === "" ? "(no output)" : visibleText(e.output)}
              </pre>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function status(e: OpLogEntry): string {
  if (e.exit_code === null || e.exit_code === undefined) return "did not finish";
  return e.exit_code === 0 ? `${e.duration_ms} ms` : `exit ${e.exit_code}`;
}
