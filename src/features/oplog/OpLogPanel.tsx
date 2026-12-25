/**
 * The operation log, as the timeline of the active repository: its steps newest
 * first, each with its title, time, duration and state, opening to show its commands;
 * the commands of no step (helper reads, a clone, the login-shell lookup) as plain rows
 * among them (see `timeline.ts`). With no repository open, only those plain rows. The
 * step Cmd+Z means carries an Undo button that asks for the undo dialog. Mounted only
 * while the bottom panel shows it, so a hidden log holds no entries.
 *
 * On mount it listens for `OpLogAdded` first, then reads the kept entries; an entry heard
 * both ways is listed once (by `seq`). A background fetch's line (auto fetch) is marked
 * `automatic`; one that `replaces` another takes its place. The core keeps at most 500 entries, each output
 * capped at 64 KiB and already redacted; the panel keeps no more than the core does
 * ({@link MAX_ENTRIES}, the newest), renders one line per entry and per step, and the
 * output of the entries opened only, in a bounded region that scrolls. The steps come
 * from the steps store, which re-reads them on `StepsChanged`.
 *
 * Everything shown is text: commands and output may hold anything a remote or a hook
 * printed, so control and bidirectional characters are shown as code points.
 *
 * A notice's link (an entry) opens the row holding that entry, a step row or a plain
 * row, and marks the entry; the receipt's link (`showStep`) marks the step row. Either is
 * opened, scrolled to and focused, once per link followed; an entry the log no longer
 * keeps is told so and nothing is marked. An entry of a step waits for the timeline, so
 * its step row is the one opened. An entry this timeline does not show (another
 * repository's) is said to be there, and nothing is marked.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { commands, events, type OpLogEntry, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { entryMissing, takeLink, useBottomPanel } from "../layout/panelState";
import { useSteps } from "../steps/store";
import { targetLabel } from "../steps/words";
import { notifyError } from "./Notice";
import { EntryRow, StepRow } from "./StepRow";
import { timelineRows } from "./timeline";

/** As many entries as the core keeps (`oplog::MAX_ENTRIES`). */
export const MAX_ENTRIES = 500;

/**
 * `list` plus `added`, each `seq` once, oldest first, at most {@link MAX_ENTRIES}; an entry
 * another one replaces (a background fetch's failure streak keeps one line) is left out.
 */
function merge(list: OpLogEntry[], added: OpLogEntry[]): OpLogEntry[] {
  const bySeq = new Map<number, OpLogEntry>();
  for (const e of [...list, ...added]) bySeq.set(e.seq, e);
  for (const e of [...bySeq.values()]) if (typeof e.replaces === "number") bySeq.delete(e.replaces);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq).slice(-MAX_ENTRIES);
}

/** Flips `key` in a set held in state. */
function flip<T>(set: ReadonlySet<T>, key: T): ReadonlySet<T> {
  const next = new Set(set);
  if (!next.delete(key)) next.add(key);
  return next;
}

/** Adds `key` to a set held in state, keeping the set when it is there. */
function add<T>(set: ReadonlySet<T>, key: T): ReadonlySet<T> {
  return set.has(key) ? set : new Set([...set, key]);
}

/** The operation log panel for repository `repoId`'s timeline; `null` with no repository open (plain rows only). */
export function OpLogPanel({ repoId }: { repoId: RepoId | null }) {
  // `null` until the kept entries are read.
  const [entries, setEntries] = useState<OpLogEntry[] | null>(null);
  // The entries (`seq`) and the steps (number) opened.
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const [openSteps, setOpenSteps] = useState<ReadonlySet<number>>(new Set());
  const list = useSteps(repoId);
  const { target, step: stepLink, asked } = useBottomPanel();
  const marked = useRef<HTMLLIElement>(null);
  // A link was acted on: scroll to and focus the marked row once it is drawn (a step's
  // entry is drawn only after its step opens).
  const reveal = useRef(false);
  // The link followed is to an entry of another repository's timeline: said, not marked.
  const [elsewhere, setElsewhere] = useState(false);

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

  // The link followed, once (not again as entries arrive, so a row the person closed
  // stays closed): its row opened, then scrolled to and focused; an entry the log no
  // longer keeps is reported missing. A step's link, and an entry of a step, wait for the
  // timeline.
  useEffect(() => {
    if (entries === null) return;
    const ofStep = stepLink !== null || (target !== null && entries.some((x) => x.seq === target && x.step != null));
    if (ofStep && repoId !== null && list === null) return;
    const link = takeLink();
    if (link === null) return;
    setElsewhere(false);
    if ("seq" in link) {
      const e = entries.find((x) => x.seq === link.seq);
      if (!e) return entryMissing(link.seq);
      const repo = e.repo ?? null;
      const step = e.step ?? null;
      // Kept, but another repository's: this tab's timeline does not show it.
      if (repoId === null ? step !== null : repo !== repoId && repo !== null) return setElsewhere(true);
      setOpen((o) => add(o, link.seq));
      if (repoId !== null && step !== null) setOpenSteps((o) => add(o, step));
    } else {
      if (link.repo !== repoId) return;
      setOpenSteps((o) => add(o, link.step));
    }
    reveal.current = true;
  }, [target, stepLink, asked, entries, list, repoId]);

  useEffect(() => {
    if (!reveal.current || !marked.current) return;
    reveal.current = false;
    marked.current.scrollIntoView?.({ block: "nearest" });
    marked.current.querySelector("button")?.focus();
  });

  const rows = useMemo(() => (entries === null ? [] : timelineRows(entries, list, repoId)), [entries, list, repoId]);
  const toggle = useCallback((seq: number) => setOpen((o) => flip(o, seq)), []);
  const toggleStep = useCallback((n: number) => setOpenSteps((o) => flip(o, n)), []);

  if (entries === null) return <p className="p-3 text-xs text-fg-muted">Reading the operation log…</p>;
  const note = elsewhere ? (
    <p role="status" className="shrink-0 border-b border-line px-3 py-1 text-xs text-fg-muted">
      That entry is in another repository's log. Open its tab to see it.
    </p>
  ) : null;
  if (rows.length === 0) {
    return (
      <>
        {note}
        <p className="p-3 text-xs text-fg-muted">No Git command has run yet.</p>
      </>
    );
  }

  const undoTarget = list && "Step" in list.target && list.target.Step ? list.target.Step : null;
  const markedStep = stepLink !== null && stepLink.repo === repoId ? stepLink.step : null;
  return (
    <div className="flex h-full flex-col">
      {note}
      <ul aria-label="Operation log" className="min-h-0 flex-1 overflow-y-auto font-mono text-xs">
        {rows.map((row) =>
          row.kind === "entry" ? (
            <EntryRow
              key={`e${row.entry.seq}`}
              entry={row.entry}
              expanded={open.has(row.entry.seq)}
              marked={row.entry.seq === target}
              markRef={marked}
              onToggle={toggle}
            />
          ) : (
            <StepRow
              key={`s${row.step.number}`}
              repoId={repoId!}
              step={row.step}
              entries={row.entries}
              undoLabel={undoTarget?.number === row.step.number ? targetLabel(list!.target) : null}
              finish={undoTarget?.number === row.step.number && undoTarget.finish}
              expanded={openSteps.has(row.step.number)}
              marked={row.step.number === markedStep}
              markedSeq={target}
              open={open}
              markRef={marked}
              onToggle={toggleStep}
              onToggleEntry={toggle}
            />
          ),
        )}
      </ul>
    </div>
  );
}
