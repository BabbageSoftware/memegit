/**
 * The workspace's side of the working row (spec, Part 4): whether the row is in the layout,
 * and the selection leaving the working changes for HEAD's commit by itself.
 *
 * Shown is `rowShown` of the status, the drag and the selection. While a menu is open (a
 * reference's, a commit's, a run's or the drop menu) the answer is held as it was when the
 * menu opened and brought up to date when it closes, so no row appears or disappears under
 * a menu; a drag's row therefore stays through its drop menu.
 *
 * The selection moves to HEAD's commit, by id and with no scroll, only at three moments and
 * only when `leavesForHead` says so:
 * - the first status of an opened repository (once per repository while the app runs, not
 *   on every return to its tab), with HEAD as the first references read gives it;
 * - the status going from files to none;
 * - a commit or an amend succeeding, as the core's timeline says (its newest step a
 *   `Commit` or `Amend` that succeeded).
 * For the last two HEAD is read again from the core when the moment comes, so a commit made
 * just before is never missed for a references read still on its way. One read at a time;
 * its answer moves the selection only if the tree is still clean and idle with nothing
 * selected, so a status that flips many times a second moves it at most once.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type RepoId, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { subscribeStatus } from "../changes/statusStore";
import { useDrag } from "../drag/drag";
import { headOid } from "../refs/actions";
import { useSteps } from "../steps/store";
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
  /** Selects one commit, as a click on its row does. */
  select: (oid: string) => void;
  onError: (e: unknown) => void;
};

/** Whether the working row is in the layout now. */
export function useWorkingRow({ repoId, active, selectedOid, menuOpen, refs, select, onError }: Options): boolean {
  // As `useStatus`, once the view is shown.
  const [status, setStatus] = useState<Status | null>(null);
  useEffect(() => {
    if (!active) return;
    return subscribeStatus(repoId, { status: setStatus });
  }, [active, repoId]);
  const drag = useDrag(repoId);
  const steps = useSteps(active ? repoId : null);
  const facts: RowFacts = {
    statusRead: status !== null,
    files: status === null ? 0 : filesOf(status),
    operation: status !== null && status.in_progress !== null,
    dragOffers: drag?.offered ?? false,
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

  // The first status, and files to none.
  const lastStatus = useRef<Status | null>(null);
  const firstWaits = useRef(false);
  useEffect(() => {
    const before = lastStatus.current;
    lastStatus.current = status;
    if (status === null) return;
    if (before === null) {
      if (!opened.has(repoId)) {
        opened.add(repoId);
        firstWaits.current = true;
      }
    } else if (filesOf(before) > 0 && filesOf(status) === 0) leave("becameClean");
  }, [status]);
  // The first status waits for the first references read, which says where HEAD is.
  useEffect(() => {
    if (!firstWaits.current || status === null || refs === null) return;
    firstWaits.current = false;
    const oid = headOid(refs);
    if (leavesForHead(factsNow.current, "firstStatus", oid)) selectNow.current(oid!);
  }, [status, refs]);

  // A commit or an amend that succeeded: a newest step newer than the newest seen before.
  // The first list read is where counting starts (0: no step yet).
  const newestSeen = useRef<number | null>(null);
  useEffect(() => {
    if (steps === null) return;
    const newest = steps.steps[0];
    const before = newestSeen.current;
    newestSeen.current = newest?.number ?? 0;
    if (before === null || newest === undefined || newest.number <= before) return;
    if ((newest.kind === "Commit" || newest.kind === "Amend") && newest.ok) leave("committed");
  }, [steps]);

  return menuOpen ? held : live;
}
