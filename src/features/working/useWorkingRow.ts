/**
 * The workspace's side of the working row (spec, Part 4): whether the row is in the layout,
 * and the selection leaving the working changes for HEAD's commit by itself.
 *
 * Shown is `rowShown` of the status, the drag and the selection. While a menu is open (a
 * reference's, a commit's, a run's or the drop menu) the answer is held as it was when the
 * menu opened and brought up to date when it closes, so no row appears or disappears under
 * a menu; a drag's row therefore stays through its drop menu.
 *
 * The selection moves to HEAD's commit, by id and with no scroll, only at four moments and
 * only when `leavesForHead` says so:
 * - the first status of an opened repository (once per repository while the app runs, not
 *   on every return to its tab), with HEAD as the first references read gives it;
 * - the status going from files to none;
 * - a commit or an amend succeeding, as the core's timeline says (its newest step a
 *   `Commit` or `Amend` that succeeded).
 * - the graph dropping the selected commit, no longer in the history (`afterDrop`, which the
 *   workspace calls with HEAD as the references just read give it): HEAD's commit on a
 *   clean, idle tree, else none. That status may be older than the drop (a `reset --soft`
 *   whose status has not arrived): a status within `DROP_STATUS_MS` of the choice undoes it
 *   if it has files or an operation, unless the person has selected something meanwhile
 *   (`dropPick`).
 * For the last two HEAD is read again from the core when the moment comes, so a commit made
 * just before is never missed for a references read still on its way. One read at a time;
 * its answer moves the selection only if the tree is still clean and idle with nothing
 * selected, so a status that flips many times a second moves it at most once.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type RepoId, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { subscribeStatus } from "../changes/statusStore";
import { useDragOffers } from "../drag/drag";
import { headOid } from "../refs/actions";
import { followSteps } from "../steps/store";
import { atRest, leavesForHead, rowShown, type LeaveMoment, type RowFacts } from "./shown";

/** Repositories whose first status has been taken while the app runs (a repository id is never reused). */
const opened = new Set<RepoId>();

/** Tests only: every repository counts as not yet opened. */
export function forgetOpenedForTests(): void {
  opened.clear();
}

const filesOf = (s: Status) => s.staged.length + s.unstaged.length + s.conflicted.length;

type Options = {
  repoId: RepoId;
  /** The repository's own view is shown: nothing is read before. */
  active: boolean;
  selectedOid: string | null;
  /** A reference's, commit's, run's or the drop menu is open. */
  menuOpen: boolean;
  /** The references as last read; null before the first read. */
  refs: Refs_Serialize | null;
  /** Selects one commit (or none), as a click on its row does. */
  select: (oid: string | null) => void;
  /**
   * The commit the app chose after the graph dropped the selection (`afterDrop`) and when
   * (`performance.now()`), while it is still what is selected; null otherwise. Shared and
   * mutable: the workspace sets it and forgets it on any other selection, and this hook's
   * status listener forgets it on the next status. That status, if it comes within
   * `DROP_STATUS_MS` and has files or an operation, takes the selection to none, as if the
   * drop had been decided on it; a later one leaves the selection alone.
   */
  dropPick: { current: DropPick | null };
  onError: (e: unknown) => void;
};

/** The app's own choice at a drop: the commit, and when it was chosen. */
export type DropPick = { oid: string; at: number };

/**
 * How long after a drop a status still belongs to the outside change that caused it: a
 * status read after an outside change answers well within this time, so files reported
 * later are the person's own edits, which never move the selection.
 */
export const DROP_STATUS_MS = 5_000;

// The status's facts for the row, as one number of bits: read, files (more than none), an operation.
const READ = 1;
const FILES = 2;
const OPERATION = 4;
const factsOf = (s: Status) => READ | (filesOf(s) > 0 ? FILES : 0) | (s.in_progress !== null ? OPERATION : 0);

type WorkingRowState = {
  /** The row is in the layout now. */
  shown: boolean;
  /** The graph dropped the selected commit: what to select now, given HEAD's commit (null: none). */
  afterDrop: (head: string | null) => string | null;
};

/** Whether the working row is in the layout now, and what the selection becomes when the graph drops it. */
export function useWorkingRow({ repoId, active, selectedOid, menuOpen, refs, select, dropPick, onError }: Options): WorkingRowState {
  // The status, once the view is shown, kept as the row's three facts: a status that changes
  // none of them (3 files to 4) renders nothing here. The status itself is in a ref, for
  // the moments; a drag renders here only when it starts or stops offering the row, and a
  // step not at all.
  const [statusFacts, setStatusFacts] = useState(0);
  const dragOffers = useDragOffers(repoId);
  const facts: RowFacts = {
    statusRead: (statusFacts & READ) !== 0,
    // More than none, or none: all the rule asks.
    files: (statusFacts & FILES) !== 0 ? 1 : 0,
    operation: (statusFacts & OPERATION) !== 0,
    dragOffers,
    nothingSelected: selectedOid === null,
  };
  const live = rowShown(facts);
  // Held under an open menu; brought up to date on the render the menu is closed in.
  const [held, setHeld] = useState(live);
  if (!menuOpen && held !== live) setHeld(live);

  const factsNow = useRef(facts);
  factsNow.current = facts;
  const selectNow = useRef(select);
  selectNow.current = select;
  const errorNow = useRef(onError);
  errorNow.current = onError;

  // HEAD read again for a moment: one read at a time; an answer after unmount is dropped.
  const asking = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const leave = (moment: LeaveMoment) => {
    if (!atRest(factsNow.current) || asking.current) return;
    asking.current = true;
    commands.refsList(repoId).then(
      (now) => {
        asking.current = false;
        const oid = headOid(now);
        if (alive.current && leavesForHead(factsNow.current, moment, oid)) selectNow.current(oid!);
      },
      (e) => {
        asking.current = false;
        if (alive.current) errorNow.current(e);
      },
    );
  };
  const leaveNow = useRef(leave);
  leaveNow.current = leave;

  // The status: its facts set as state (React renders only when they change), the status
  // itself kept here; the first status, and files to none.
  const lastStatus = useRef<Status | null>(null);
  const firstWaits = useRef(false);
  useEffect(() => {
    if (!active) return;
    return subscribeStatus(repoId, {
      status: (status) => {
        const before = lastStatus.current;
        lastStatus.current = status;
        const next = factsOf(status);
        setStatusFacts(next);
        // The moment is decided now, before the render: the facts it reads are the new ones.
        factsNow.current = { ...factsNow.current, statusRead: true, files: next & FILES ? 1 : 0, operation: (next & OPERATION) !== 0 };
        // A commit chosen at a drop on a status that may be older than it: this status, if
        // it belongs to the same change, decides again.
        const pick = dropPick.current;
        dropPick.current = null;
        if (pick !== null && performance.now() - pick.at <= DROP_STATUS_MS && (next & (FILES | OPERATION)) !== 0) selectNow.current(null);
        if (before === null) {
          if (!opened.has(repoId)) {
            opened.add(repoId);
            firstWaits.current = true;
          }
        } else if (filesOf(before) > 0 && filesOf(status) === 0) leaveNow.current("becameClean");
      },
    });
  }, [active, repoId]);
  // The first status waits for the first references read, which says where HEAD is.
  const statusRead = facts.statusRead;
  useEffect(() => {
    if (!firstWaits.current || !statusRead || refs === null) return;
    firstWaits.current = false;
    const oid = headOid(refs);
    if (leavesForHead(factsNow.current, "firstStatus", oid)) selectNow.current(oid!);
  }, [statusRead, refs]);

  // A commit or an amend that succeeded: a newest step newer than the newest seen before.
  // The first list read is where counting starts (0: no step yet). Followed, not rendered.
  const newestSeen = useRef<number | null>(null);
  useEffect(() => {
    if (!active) return;
    return followSteps(repoId, (steps) => {
      const newest = steps.steps[0];
      const before = newestSeen.current;
      newestSeen.current = newest?.number ?? 0;
      if (before === null || newest === undefined || newest.number <= before) return;
      if ((newest.kind === "Commit" || newest.kind === "Amend") && newest.ok) leaveNow.current("committed");
    });
  }, [active, repoId]);

  const afterDrop = useRef((head: string | null) => (leavesForHead({ ...factsNow.current, nothingSelected: true }, "dropped", head) ? head : null)).current;

  return { shown: menuOpen ? held : live, afterDrop };
}
