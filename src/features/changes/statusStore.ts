/**
 * The status of each open repository, read once for everyone who shows it: the working
 * changes and the conflict banner both follow it, so a change is read once, not once
 * per panel.
 *
 * Reads never overlap: one asked for while another runs is made once that one ends, so
 * answers arrive in order and an older status never replaces a newer one.
 * A read that answers exactly what was read last tells no one, so an unchanged status
 * re-renders nothing; after a failed read, the next answer is told even when unchanged.
 * A failed read is shown as a notice, and each follower's `failed` is called.
 *
 * The one prediction the interface makes lives here: when a whole-file stage or unstage
 * succeeds, `moveEarly` moves its rows at once, from the status held, where that status
 * determines the result (`earlyStatus`), unless the status held came from a read started
 * after the write began (it may already show the write, and more). The read made after the
 * write replaces them; a read that started before the move is not applied, and is made again.
 *
 * The status is read when a listener subscribes (unless a read is already on its way,
 * whose answer it then gets), on every `RepoChanged` of the repository (the operation
 * in progress follows `Refs`, the files `Worktree` and `Index`), and when
 * `refreshStatus` asks, as after every write. Once the repository is gone nothing more
 * is read. With no listener left, the repository's entry is dropped and late answers are
 * ignored.
 */
import { useEffect, useState } from "react";
import { commands, type FileChange, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { notifyError } from "../oplog/Notice";

/** One follower of a repository's status (`subscribeStatus`). */
export type StatusListener = {
  /** A status was read. */
  status: (s: Status) => void;
  /** A read failed; the failure has been shown as a notice already. */
  failed?: () => void;
};

/** What is held for one followed repository, from its first follower to its last leaving. */
type Entry = {
  /** The status as last read (or moved early); null until the first answer. */
  last: Status | null;
  /** The last read failed: the next answer is told even if it is unchanged. */
  failed: boolean;
  /** The followers told of each new status. */
  listeners: Set<StatusListener>;
  /** A read is on its way. */
  running: boolean;
  /** One more read was asked for while one ran: made when it ends. */
  again: boolean;
  /** Early moves made so far: a read started before the latest one is not applied. */
  moves: number;
  /** Reads started so far, and the number of the read whose answer `last` is (0: none). */
  started: number;
  /** The number of the read whose answer `last` is (0: none). */
  lastFrom: number;
  /** The repository's folder went (`RepoGone`): nothing more is read. */
  gone: boolean;
  /** The last follower left: this entry is no longer the repository's, and answers are dropped. */
  dropped: boolean;
  /** Stop the entry's `RepoChanged` and `RepoGone` listeners. */
  stops: (() => void)[];
};

/** The followed repositories' entries; a repository with no follower has none. */
const entries = new Map<RepoId, Entry>();

/**
 * Who only watches a repository's status (the palette while open): told each status the
 * followers are told, never counted as one of them, so watching starts no read and keeps
 * no entry.
 */
const watchers = new Map<RepoId, Set<() => void>>();

/** Tells the followers of `repoId` and its watchers that status `s` is held now. */
function tell(repoId: RepoId, e: Entry, s: Status) {
  for (const l of [...e.listeners]) l.status(s);
  for (const w of [...(watchers.get(repoId) ?? [])]) w();
}

/**
 * Reads `repoId`'s status for entry `e`, or, while a read runs, asks for one more after it.
 * Nothing once the repository is gone or the entry dropped; an answer that comes after either
 * is ignored, and so is one started before an early move (it is read again).
 */
function read(repoId: RepoId, e: Entry) {
  if (e.gone || e.dropped) return;
  if (e.running) {
    e.again = true;
    return;
  }
  e.running = true;
  const moves = e.moves;
  const number = ++e.started;
  commands
    .status(repoId)
    .then(
      (s) => {
        if (e.dropped || e.gone) return;
        // Rows moved early after this read started: it may hold the old lists. Read again.
        if (e.moves !== moves) {
          e.again = true;
          return;
        }
        if (!e.failed && e.last && sameStatus(e.last, s)) {
          e.lastFrom = number;
          return;
        }
        e.failed = false;
        e.last = s;
        e.lastFrom = number;
        tell(repoId, e, s);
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

/** Whether two file lists hold the same paths, kinds and old paths, in the same order. */
const sameFiles = (a: Status["staged"], b: Status["staged"]) =>
  a.length === b.length && a.every((f, i) => f.path === b[i].path && f.kind === b[i].kind && (f.old_path ?? null) === (b[i].old_path ?? null));

/** Whether two status reads say the same thing. */
function sameStatus(a: Status, b: Status): boolean {
  return (
    (a.in_progress ?? null) === (b.in_progress ?? null) &&
    (a.rebase_step?.number ?? null) === (b.rebase_step?.number ?? null) &&
    (a.rebase_step?.total ?? null) === (b.rebase_step?.total ?? null) &&
    (a.rebase_step?.drops_joined ?? null) === (b.rebase_step?.drops_joined ?? null) &&
    (a.rebase_step?.message_refused ?? null) === (b.rebase_step?.message_refused ?? null) &&
    (a.rebase_step?.head_moved ?? false) === (b.rebase_step?.head_moved ?? false) &&
    a.conflicted.length === b.conflicted.length &&
    a.conflicted.every((p, i) => p === b.conflicted[i]) &&
    sameFiles(a.staged, b.staged) &&
    sameFiles(a.unstaged, b.unstaged)
  );
}

/** A whole-file write whose rows move early: `commands.stage` or `commands.unstage`. */
export type FileWrite = "stage" | "unstage";

/** A file's change kind, as the status lists it. */
type Kind = FileChange["kind"];
/** A file's entries after the write; undefined when the held status does not determine them. */
type Outcome = { staged: Kind | null; unstaged: Kind | null } | undefined;

/**
 * Staging a whole file (`git add --all`): the index takes the working tree's version,
 * so the file leaves the unstaged list and is staged as HEAD compared with the working
 * tree. `s` and `u` are its staged and unstaged kinds before.
 */
function staged(s: Kind | null, u: Kind | null): Outcome {
  const to = (kind: Kind | null): Outcome => ({ staged: kind, unstaged: null });
  if (s === null) {
    if (u === "Modified" || u === "TypeChanged" || u === "Deleted" || u === "Added") return to(u);
    if (u === "Untracked") return to("Added");
  }
  if ((s === "Modified" || s === "TypeChanged") && u === "Deleted") return to("Deleted");
  // A type change against the index or against HEAD stays one against HEAD.
  if ((s === "Modified" && u === "TypeChanged") || (s === "TypeChanged" && u === "Modified")) return to("TypeChanged");
  if (s === "Added") {
    if (u === "Modified" || u === "TypeChanged") return to("Added");
    if (u === "Deleted") return to(null);
  }
  // Modified twice, type changed twice, or deleted and untracked again: the working tree may match HEAD.
  return undefined;
}

/**
 * Unstaging a whole file (`git restore --staged`): the index takes HEAD's version, so
 * the file leaves the staged list and is listed unstaged as HEAD compared with the
 * working tree. A staged addition is never moved: its folder may hold nothing tracked
 * afterwards (then Git lists the folder, not the file), and on an unborn branch every
 * staged file is one.
 */
function unstaged(s: Kind | null, u: Kind | null): Outcome {
  const to = (kind: Kind | null): Outcome => ({ staged: null, unstaged: kind });
  if (s === "Modified" || s === "TypeChanged") {
    if (u === null) return to(s);
    if (u === "Deleted") return to("Deleted");
    if (u !== s && (u === "Modified" || u === "TypeChanged")) return to("TypeChanged");
  }
  if (s === "Deleted" && u === null) return to("Deleted");
  return undefined;
}

/** The folders above `path`, each ending in `/`. */
function ancestors(path: string): string[] {
  const out: string[] = [];
  for (let i = path.indexOf("/"); i >= 0; i = path.indexOf("/", i + 1)) out.push(path.slice(0, i + 1));
  return out;
}

/** Whether UTF-16 unit `c` is half of a surrogate pair. */
const isSurrogate = (c: number) => c >= 0xd800 && c <= 0xdfff;

/** The core's order: by the paths' UTF-8 bytes, which is code point order. */
function byPath(a: FileChange, b: FileChange): number {
  const x = a.path;
  const y = b.path;
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    const p = x.charCodeAt(i);
    const q = y.charCodeAt(i);
    if (p === q) continue;
    // A surrogate is part of a code point above every one a single unit holds.
    if (isSurrogate(p) !== isSurrogate(q)) return isSurrogate(p) ? 1 : -1;
    return p - q;
  }
  return x.length - y.length;
}

/** Merges two lists sorted by {@link byPath}. */
function merge(a: FileChange[], b: FileChange[]): FileChange[] {
  if (b.length === 0) return a;
  const out: FileChange[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) out.push(byPath(a[i], b[j]) <= 0 ? a[i++] : b[j++]);
  return out.concat(a.slice(i), b.slice(j));
}

/**
 * The status a successful `write` of whole files `paths` leads to, computed from the
 * held status `s`, in the core's order. Only files whose result `s` determines move; the
 * rest stay as they are for the next read to show: an untracked folder, a rename, a
 * conflicted or unlisted path, a file whose working tree may match HEAD, a staged
 * addition or deletion Git may pair with another into a rename, and a file whose
 * removal from the index or return to it may change how its folder is listed. Returns
 * `s` itself when nothing moves.
 */
export function earlyStatus(s: Status, write: FileWrite, paths: string[]): Status {
  const stagedBy = new Map(s.staged.map((c) => [c.path, c]));
  const unstagedBy = new Map(s.unstaged.map((c) => [c.path, c]));
  const moves = new Map<string, NonNullable<Outcome>>();
  let unknown = false;
  for (const path of new Set(paths)) {
    const was = { s: stagedBy.get(path), u: unstagedBy.get(path) };
    const outcome =
      path.endsWith("/") || was.s?.old_path || was.u?.old_path
        ? undefined
        : (write === "stage" ? staged : unstaged)(was.s?.kind ?? null, was.u?.kind ?? null);
    if (outcome) moves.set(path, outcome);
    else unknown = true;
  }
  const pairable = (o: NonNullable<Outcome>) => o.staged === "Added" || o.staged === "Deleted";
  if (write === "stage") {
    // Git pairs a staged addition and deletion of similar content into a rename.
    const after = [...s.staged.filter((c) => !moves.has(c.path)).map((c) => c.kind), ...[...moves.values()].map((o) => o.staged)];
    const pairs = after.includes("Renamed") || (after.includes("Added") && after.includes("Deleted"));
    // A path whose result is unknown (an untracked folder, say) may add the other half.
    if ([...moves.values()].some(pairable) && (unknown || pairs)) {
      for (const [path, o] of moves) if (pairable(o)) moves.delete(path);
    }
    // Leaving the index can leave a folder holding only untracked files, listed as one entry.
    const holdsUntracked = new Set(
      s.unstaged.filter((c) => c.kind === "Untracked" && !moves.has(c.path)).flatMap((c) => ancestors(c.path)),
    );
    for (const [path, o] of moves) {
      if (o.staged !== null && o.staged !== "Deleted") continue;
      if (ancestors(path).some((d) => holdsUntracked.has(d))) moves.delete(path);
    }
  } else {
    // Returning to the index takes the file, or a folder above it, out of an untracked folder entry.
    const folders = new Set(s.unstaged.filter((c) => c.kind === "Untracked" && c.path.endsWith("/")).map((c) => c.path));
    for (const path of moves.keys()) {
      const inFolder = [...ancestors(path), `${path}/`].some((d) => folders.has(d));
      if (stagedBy.get(path)?.kind === "Deleted" && inFolder) moves.delete(path);
    }
  }
  if (moves.size === 0) return s;
  const entries = (side: "staged" | "unstaged") =>
    [...moves]
      .filter(([, o]) => o[side] !== null)
      .map(([path, o]): FileChange => ({ path, old_path: null, kind: o[side]! }))
      .sort(byPath);
  return {
    ...s,
    staged: merge(s.staged.filter((c) => !moves.has(c.path)), entries("staged")),
    unstaged: merge(s.unstaged.filter((c) => !moves.has(c.path)), entries("unstaged")),
  };
}

/** Follows `repoId`'s status; returns the function that stops following it. */
export function subscribeStatus(repoId: RepoId, listener: StatusListener): () => void {
  let e = entries.get(repoId);
  if (!e) {
    const entry: Entry = { last: null, failed: false, listeners: new Set(), running: false, again: false, moves: 0, started: 0, lastFrom: 0, gone: false, dropped: false, stops: [] };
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

/**
 * Calls `cb` whenever a new status of `repoId` is held (`currentStatus` then has it),
 * without following it: nothing is read for this, and no read is kept going by it.
 * Returns the function that stops.
 */
export function watchStatus(repoId: RepoId, cb: () => void): () => void {
  let set = watchers.get(repoId);
  if (!set) watchers.set(repoId, (set = new Set()));
  const mine = set;
  mine.add(cb);
  return () => {
    mine.delete(cb);
    if (mine.size === 0 && watchers.get(repoId) === mine) watchers.delete(repoId);
  };
}

/** Reads `repoId`'s status again, for whoever follows it. */
export function refreshStatus(repoId: RepoId): void {
  const e = entries.get(repoId);
  if (e) read(repoId, e);
}

/**
 * After a successful whole-file `write` of `paths`: moves their rows between the lists at
 * once (see {@link earlyStatus}), without waiting for the status read. The caller reads
 * the status after every write all the same; that read confirms or corrects the move.
 * Nothing moves while no status is held, nor when the status held is from a read started
 * after `since` (`statusReads` taken before the write began).
 */
export function moveEarly(repoId: RepoId, write: FileWrite, paths: string[], since: number): void {
  const e = entries.get(repoId);
  if (!e?.last || e.gone || e.dropped || e.lastFrom > since) return;
  const s = earlyStatus(e.last, write, paths);
  if (s === e.last) return;
  e.moves++;
  e.last = s;
  tell(repoId, e, s);
}

/** How many reads of `repoId`'s status have started: taken before a write, for `moveEarly`. */
export function statusReads(repoId: RepoId): number {
  return entries.get(repoId)?.started ?? 0;
}

/** The status of `repoId` as last read (or moved early); null while none is held. */
export function currentStatus(repoId: RepoId): Status | null {
  return entries.get(repoId)?.last ?? null;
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
