/**
 * The workspace's side of the working row: whether the row is in the layout,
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
 *   on every return to its tab), with HEAD as the first references read gives it; a tab left
 *   before that read gets the move when it is shown again;
 * - the status going from files to none;
 * - a commit or an amend from the commit box succeeding, with HEAD's id from the core's
 *   answer to it (`committed.ts`): no references are read for it.
 * - the graph dropping the selected commit, no longer in the history (`afterDrop`, which the
 *   workspace calls with HEAD as the references just read give it): HEAD's commit on a
 *   clean, idle tree, else none. That status may be older than the drop (a `reset --soft`
 *   whose status has not arrived): a status within `DROP_STATUS_MS` of the choice undoes it
 *   if it has files or an operation, unless the person has selected something meanwhile
 *   (`dropPick`). A drop before the first status selects none, and the first status decides
 *   as a first status does.
 * For the status going clean HEAD is read again from the core when the moment comes, so a commit made
 * just before is never missed for a references read still on its way. One read at a time
 * (one unanswered for `LOST_READ_MS` is taken as lost); its answer moves the selection only
 * if the tree is still clean and idle with nothing selected, so a status that flips many
 * times a second moves it at most once. A moment that comes, or whose read answers, while a
 * menu is open is decided when the menu closes: the selection never moves under a menu. One
 * still held when the tab is left is decided when the tab is shown again, as a first status.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type RepoId, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { subscribeStatus } from "../changes/statusStore";
import { useDragOffers } from "../drag/drag";
import { headOid } from "../refs/actions";
import { followCommitted } from "./committed";
import { atRest, leavesForHead, rowShown, type LeaveMoment, type RowFacts } from "./shown";

/** Repositories whose first status has been taken while the app runs (a repository id is never reused). */
const opened = new Set<RepoId>();
/**
 * Repositories whose first status waits for a references read to decide the first move. Kept
 * here, not with the component, so a tab left before that read gets the move when shown again.
 */
const firstPending = new Set<RepoId>();

/** Tests only: every repository counts as not yet opened. */
export function forgetOpenedForTests(): void {
  opened.clear();
  firstPending.clear();
}

/** The status's entries, staged, unstaged (untracked included) and conflicted, together. */
const filesOf = (s: Status) => s.staged.length + s.unstaged.length + s.conflicted.length;

/** What the workspace hands the hook. */
type Options = {
  /** The repository whose working row this is. */
  repoId: RepoId;
  /** The repository's own view is shown: nothing is read before. */
  active: boolean;
  /** The selected commit; null when none (the working changes are shown). */
  selectedOid: string | null;
  /** A reference's, commit's, run's or the drop menu is open. */
  menuOpen: boolean;
  /** The references as last read; null before the first read. */
  refs: Refs_Serialize | null;
  /** Selects one commit (or none), as a click on its row does. */
  select: (oid: string | null) => void;
  /**
   * The commit the app chose after the graph dropped the selection (`afterDrop`) and when
   * (`Date.now()`: the wall clock, which goes on through sleep), while it is still what is selected; null otherwise. Shared and
   * mutable: the workspace sets it and forgets it on any other selection, and this hook's
   * status listener forgets it on the next status. That status, if it comes within
   * `DROP_STATUS_MS` and has files or an operation, takes the selection to none, as if the
   * drop had been decided on it; a later one leaves the selection alone.
   */
  dropPick: { current: DropPick | null };
  /** Reading HEAD for a moment failed. */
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

/**
 * How long a read of HEAD for a moment may stay unanswered before it is taken as lost: a later
 * moment then reads again, so one read that never answers does not stop the moments for good.
 */
const LOST_READ_MS = 30_000;

// The status's facts for the row, as one number of bits: read, files (more than none), an operation.
const READ = 1;
/** The status has one entry or more. */
const FILES = 2;
/** A merge, rebase, cherry-pick or revert has stopped. */
const OPERATION = 4;
/** A status's facts for the row, as bits: a status that changes none of them is the same number. */
const factsOf = (s: Status) => READ | (filesOf(s) > 0 ? FILES : 0) | (s.in_progress !== null ? OPERATION : 0);

/** What the hook answers. */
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
  const menuNow = useRef(menuOpen);
  menuNow.current = menuOpen;

  // HEAD read again for a moment: one read at a time (when it started, on the wall clock;
  // null: none), and only the newest read's answer is used; an answer after unmount is dropped.
  const asking = useRef<number | null>(null);
  const askNumber = useRef(0);
  // A moment that came, or whose read answered, while a menu was open: it is decided when the
  // menu closes, so the selection never moves under a menu.
  const heldMoment = useRef<{ moment: LeaveMoment; head?: string } | null>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      // A moment held under a menu that goes with the tab: decided when the tab is shown again.
      if (heldMoment.current !== null) firstPending.add(repoId);
    };
  }, []);
  // `head`: HEAD's id when the moment brings it (a commit's answer): nothing is read then.
  const leave = (moment: LeaveMoment, head?: string) => {
    if (menuNow.current) {
      heldMoment.current = { moment, head };
      return;
    }
    if (!atRest(factsNow.current)) return;
    if (head !== undefined) {
      if (leavesForHead(factsNow.current, moment, head)) selectNow.current(head);
      return;
    }
    if (asking.current !== null && Date.now() - asking.current < LOST_READ_MS) return;
    asking.current = Date.now();
    const mine = ++askNumber.current;
    // HEAD's commit id only (null: its branch has no commits yet), not every reference.
    commands.headOid(repoId).then(
      (oid) => {
        if (mine !== askNumber.current) return;
        asking.current = null;
        if (!alive.current) return;
        if (menuNow.current) {
          heldMoment.current = { moment };
          return;
        }
        if (leavesForHead(factsNow.current, moment, oid)) selectNow.current(oid!);
      },
      (e) => {
        if (mine !== askNumber.current) return;
        asking.current = null;
        if (alive.current) errorNow.current(e);
      },
    );
  };
  const leaveNow = useRef(leave);
  leaveNow.current = leave;
  // The menu closed: a moment held under it is decided now.
  useEffect(() => {
    if (menuOpen || heldMoment.current === null) return;
    const { moment, head } = heldMoment.current;
    heldMoment.current = null;
    leaveNow.current(moment, head);
  }, [menuOpen]);

  // The status: its facts set as state (React renders only when they change), the status
  // itself kept here; the first status, and files to none.
  const lastStatus = useRef<Status | null>(null);
  // The graph dropped the selection before the first status (`afterDrop`): the first status
  // decides it, as a first status does.
  const dropWaits = useRef(false);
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
        const since = pick === null ? 0 : Date.now() - pick.at;
        if (pick !== null && since >= 0 && since <= DROP_STATUS_MS && (next & (FILES | OPERATION)) !== 0) selectNow.current(null);
        if (before === null) {
          if (!opened.has(repoId)) {
            opened.add(repoId);
            firstPending.add(repoId);
          }
        } else if (filesOf(before) > 0 && filesOf(status) === 0) leaveNow.current("becameClean");
      },
    });
  }, [active, repoId]);
  // The first status waits for the first references read, which says where HEAD is, and for
  // any open menu to close.
  const statusRead = facts.statusRead;
  useEffect(() => {
    if (!(firstPending.has(repoId) || dropWaits.current) || !statusRead || refs === null || menuOpen) return;
    firstPending.delete(repoId);
    dropWaits.current = false;
    const oid = headOid(refs);
    if (leavesForHead(factsNow.current, "firstStatus", oid)) selectNow.current(oid!);
  }, [statusRead, refs, menuOpen, repoId]);

  // A commit or an amend from the box that succeeded: HEAD's id comes with it.
  useEffect(() => {
    if (!active) return;
    return followCommitted(repoId, (oid) => leaveNow.current("committed", oid));
  }, [active, repoId]);

  const afterDrop = useRef((head: string | null) => {
    // Before the first status nothing can be decided: the first status decides, as a first status does.
    if (!factsNow.current.statusRead) {
      dropWaits.current = true;
      return null;
    }
    return leavesForHead({ ...factsNow.current, nothingSelected: true }, "dropped", head) ? head : null;
  }).current;

  return { shown: menuOpen ? held : live, afterDrop };
}
