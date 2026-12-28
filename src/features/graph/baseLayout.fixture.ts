/**
 * The reference for the local mark's tests: the graph's label layout as it was before the
 * local mark (`placeLabels` of `draw.ts` at `da5e4204`), copied verbatim with the helpers it
 * uses, and exported as `basePlaceLabels`. Test-only: nothing in the app imports it. Do not
 * edit the copied code; a change to the layout belongs in `draw.ts`.
 */
import type { RefLabel } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";
import { PAD, type CurrentBranch, type TextFitter } from "./draw";
import { foldedOnRow, marksOf, marksRoom, REMOTE_ROOM, type BranchMarks, type PillMarks } from "./remoteMarks";

/** `+0`…`+99`, built once: the count of labels left out of the branch column. */
const COUNTS = Array.from({ length: 100 }, (_, n) => `+${n}`);
/** The count's text for `n` labels left out, from `COUNTS`; 100 and more show as `+99`. */
const countText = (n: number) => COUNTS[Math.min(n, 99)];
/**
 * Called for each thing placed: `index` is its index in the row's labels, -1 for a
 * ghost's pill, or -2 for the count of labels left out; `shown` is its text cut to fit;
 * it is drawn at `x`, `w` wide; `ticked` marks the current branch's pill; `marksShown` is
 * how many of its servers' marks it shows (the rest are counted in it).
 */
type Place = (index: number, shown: string, x: number, w: number, ticked: boolean, marksShown: number) => void;
/** The `index` a `Place` callback gets for a ghost's pill. */
const GHOST = -1;
/** The `index` a `Place` callback gets for the count of labels left out. */
const COUNT = -2;

/** Room a worktree's pill keeps before its text for its mark: the mark's 8 px and a 3 px gap. */
const MARK_ROOM = 11;
/** The folder names of worktree labels (whose names are paths), made once per path, not per frame. */
const folderNames = new Map<string, string>();
/** Other labels' names through `oneLine`, made once per name, not per frame. */
const shownNames = new Map<string, string>();

/**
 * The text a label's pill shows, through `oneLine`: a worktree's folder name (its label's name
 * is its path), else the name. Remembered per name: a frame only looks it up.
 */
function labelText(label: RefLabel): string {
  if (label.kind !== "Worktree") {
    let shown = shownNames.get(label.name);
    if (shown === undefined) {
      if (shownNames.size > 1000) shownNames.clear();
      shown = oneLine(label.name);
      shownNames.set(label.name, shown);
    }
    return shown;
  }
  let name = folderNames.get(label.name);
  if (name === undefined) {
    if (folderNames.size > 1000) folderNames.clear();
    // Shown as text with its invisible and direction characters as code points.
    name = oneLine(label.name.slice(label.name.lastIndexOf("/") + 1) || label.name);
    folderNames.set(label.name, name);
  }
  return name;
}


/**
 * The index of the current branch's local label in `refs` when HEAD's label is there too
 * (then its pill is ticked and HEAD's is left out); -1 otherwise. Allocates nothing.
 */
function tickIndex(refs: RefLabel[], current: CurrentBranch | null): number {
  if (current === null) return -1;
  let tick = -1;
  let head = false;
  for (let k = 0; k < refs.length; k++) {
    const kind = refs[k].kind;
    if (kind === "Head") head = true;
    else if (kind === "Local" && refs[k].name === current.name) tick = k;
  }
  return head ? tick : -1;
}

/**
 * The layout of a row's labels in the branch column, shared by the draw loop and
 * `labelAt`. From `PAD` up to `end`, 4 px apart, each its text's width plus 8, plus the room
 * for its marks (a worktree's; a local branch's servers', from `marks`; a remote branch's
 * server's icon before its name, `REMOTE_ROOM`), which a pill cut to fit keeps whole:
 * 1. a ghost's pill (when `ghost` is not null);
 * 2. the row's labels in the core's order, except that when HEAD is on the row with the
 *    current branch's local label, HEAD's is left out and the current branch's comes first,
 *    with the ticked text; and a remote label that folds into a local label on the row
 *    (`foldedOnRow`) is left out, neither placed nor counted;
 * 3. the first pill is always placed, cut to the room (less the count's, when labels
 *    remain after it); each later one only if it fits whole, with the count after it when
 *    labels remain;
 * 4. when labels remain, the count `+N`.
 * A first pill that is a remote branch's and has no room for even its icon is not placed: it
 * is counted. Returns the x after the last thing placed, or `PAD` when nothing was. Allocates
 * nothing.
 */
export function basePlaceLabels(
  refs: RefLabel[],
  ghost: string | null,
  current: CurrentBranch | null,
  end: number,
  text: TextFitter,
  marks: PillMarks | null,
  place: Place,
): number {
  const tick = tickIndex(refs, current);
  // Labels not placed yet; HEAD's is not shown when the current branch's pill is, nor a
  // remote label folded into a local pill on the row.
  let left = tick < 0 ? refs.length : refs.length - 1;
  for (let k = 0; k < refs.length; k++) if (foldedOnRow(refs[k], refs, marks)) left--;
  let x = PAD;
  let last = PAD;
  let first = true;
  // j = -2: the ghost's pill; j = -1: the current branch's; then the labels in order.
  for (let j = -2; j < refs.length; j++) {
    let k = j;
    let name: string;
    let extra = 0;
    // A local branch's servers' marks, and how many of them the pill shows.
    let m: BranchMarks | undefined;
    let n = 0;
    if (j === -2) {
      if (ghost === null) continue;
      k = GHOST;
      name = ghost;
    } else {
      if (j === -1) {
        if (tick < 0) continue;
        k = tick;
        name = current!.text;
      } else {
        if (tick >= 0 && (j === tick || refs[j].kind === "Head")) continue;
        if (foldedOnRow(refs[j], refs, marks)) continue;
        name = labelText(refs[j]);
      }
      m = marksOf(refs[k], marks);
      if (m !== undefined) {
        n = m.kinds.length;
        extra = marksRoom(m, text);
      } else if (refs[k].kind === "Worktree") extra = MARK_ROOM;
      else if (refs[k].kind === "Remote") extra = REMOTE_ROOM;
    }
    const rest = k >= 0 ? left - 1 : left;
    let shown = name;
    let w: number;
    if (first) {
      const counted = rest > 0 ? 4 + text.width(countText(rest)) : 0;
      let room = end - x - 8 - extra - counted;
      // The name is cut first; when even an empty name leaves too little room, marks give way
      // one by one from the last, the pill counting the kinds it no longer shows.
      while (room < 0 && m !== undefined && n > 0) {
        n--;
        extra = marksRoom(m, text, n);
        room = end - x - 8 - extra - counted;
      }
      // A remote pill keeps its icon: with no room for it, the pill is among the hidden.
      if (room < 0 && k >= 0 && refs[k].kind === "Remote") break;
      shown = text.fit(name, room);
      w = text.width(shown) + 8 + extra;
    } else {
      w = text.width(name) + 8 + extra;
      if (x + w > end || (rest > 0 && x + w + 4 + text.width(countText(rest)) > end)) break;
    }
    first = false;
    left = rest;
    place(k, shown, x, w, j === -1, n);
    last = x + w;
    x = last + 4;
  }
  if (left > 0) {
    const shown = countText(left);
    const w = text.width(shown);
    place(COUNT, shown, x, w, false, 0);
    last = x + w;
  }
  return last;
}

