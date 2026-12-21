/**
 * The status of each open repository, read once for everyone who shows it: the working
 * changes and the conflict banner both follow it, so a change is read once, not once
 * per panel.
 *
 * Reads never overlap: one asked for while another runs is made once that one ends, so
 * answers arrive in order and an older status never replaces a newer one. The status is
 * A read that answers exactly what was read last tells no one, so an unchanged status
 * re-renders nothing. The status is
 * read when a listener subscribes (unless a read is already on its way, whose answer
 * it then gets), on every `RepoChanged` of the repository (the
 * operation in progress follows `Refs`, the files `Worktree` and `Index`), and when
 * `refreshStatus` asks, as after every write. Once the repository is gone nothing more
 * is read. With no listener left, the repository's entry is dropped and late answers are
 * ignored.
 */
import { useEffect, useState } from "react";
import { commands, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { notifyError } from "../oplog/Notice";

export type StatusListener = {
  /** A status was read. */
  status: (s: Status) => void;
  /** A read failed; the failure has been shown as a notice already. */
  failed?: () => void;
};

type Entry = {
  last: Status | null;
  /** The last read failed: the next answer is told even if it is unchanged. */
  failed: boolean;
  listeners: Set<StatusListener>;
  running: boolean;
  again: boolean;
  gone: boolean;
  dropped: boolean;
  stops: (() => void)[];
};

const entries = new Map<RepoId, Entry>();

function read(repoId: RepoId, e: Entry) {
  if (e.gone || e.dropped) return;
  if (e.running) {
    e.again = true;
    return;
  }
  e.running = true;
  commands
    .status(repoId)
    .then(
      (s) => {
        if (e.dropped || e.gone) return;
        if (!e.failed && e.last && sameStatus(e.last, s)) return;
        e.failed = false;
        e.last = s;
        for (const l of [...e.listeners]) l.status(s);
      },
      (err) => {
        if (e.dropped || e.gone) return;
        e.failed = true;
        notifyError(toCoreError(err));
        for (const l of [...e.listeners]) l.failed?.();
      },
    )
    .then(() => {
      e.running = false;
      if (e.again) {
        e.again = false;
        read(repoId, e);
      }
    });
}

const sameFiles = (a: Status["staged"], b: Status["staged"]) =>
  a.length === b.length && a.every((f, i) => f.path === b[i].path && f.kind === b[i].kind && (f.old_path ?? null) === (b[i].old_path ?? null));

/** Whether two status reads say the same thing. */
function sameStatus(a: Status, b: Status): boolean {
  return (
    (a.in_progress ?? null) === (b.in_progress ?? null) &&
    a.conflicted.length === b.conflicted.length &&
    a.conflicted.every((p, i) => p === b.conflicted[i]) &&
    sameFiles(a.staged, b.staged) &&
    sameFiles(a.unstaged, b.unstaged)
  );
}

/** Follows `repoId`'s status; returns the function that stops following it. */
export function subscribeStatus(repoId: RepoId, listener: StatusListener): () => void {
  let e = entries.get(repoId);
  if (!e) {
    const entry: Entry = { last: null, failed: false, listeners: new Set(), running: false, again: false, gone: false, dropped: false, stops: [] };
    entry.stops = [
      onRepoChanged(repoId, () => read(repoId, entry)),
      onRepoGone(repoId, () => (entry.gone = true)),
    ];
    entries.set(repoId, (e = entry));
  }
  const entry = e;
  entry.listeners.add(listener);
  if (entry.last) listener.status(entry.last);
  // A read already on its way answers this listener too: it was asked for just now.
  if (!entry.running) read(repoId, entry);
  return () => {
    entry.listeners.delete(listener);
    if (entry.listeners.size > 0 || entries.get(repoId) !== entry) return;
    entry.dropped = true;
    entries.delete(repoId);
    entry.stops.forEach((stop) => stop());
  };
}

/** Reads `repoId`'s status again, for whoever follows it. */
export function refreshStatus(repoId: RepoId): void {
  const e = entries.get(repoId);
  if (e) read(repoId, e);
}

/** The latest status of `repoId`; null until the first read is in. */
export function useStatus(repoId: RepoId): Status | null {
  const [status, setStatus] = useState<Status | null>(null);
  useEffect(() => {
    setStatus(null);
    return subscribeStatus(repoId, { status: setStatus });
  }, [repoId]);
  return status;
}
