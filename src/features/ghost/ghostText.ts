/**
 * What a ghost says and what it marks, mapped from the core's forecast and nothing else:
 * the sentence the working row shows, and the commits the graph marks. `B` is the
 * current branch and `X` what the action is about, both shown on one line.
 */
import type { Forecast, ForecastKind } from "../../ipc/bindings";
import { commitCount } from "../graph/limitText";
import { oneLine } from "../oplog/text";
import type { Ghost } from "./ghostStore";

/** Each action's verb, for the sentence of a forecast that gives no preview. */
const VERB: Record<ForecastKind, string> = {
  Merge: "Merge",
  Rebase: "Rebase",
  CherryPick: "Cherry-pick",
  Revert: "Revert",
  Reset: "Reset",
};

/** "1 commit", "2 commits", "1,200 commits". */
function commits(n: number): string {
  return n === 1 ? "1 commit" : `${commitCount(n)} commits`;
}

/**
 * A forecast's outcome with its data, as the core sends it, at most one key set: `Moves` (the
 * branch would point `to` a commit; `leaves` and `joins` count the commits it would lose and
 * gain), `Adds` (a new commit with these `parents`, bringing in `joins` commits), `Copies`
 * (up to `commits` commits copied `onto` a commit).
 */
type Parts = { Moves?: { to: string; leaves: number; joins: number }; Adds?: { parents: string[]; joins: number }; Copies?: { onto: string; commits: number } };

/** The outcome's parts: at most one of them is set; none for Nothing, Moot and Unknown. */
function parts(forecast: Forecast): Parts {
  return typeof forecast === "object" ? forecast : {};
}

/** The sentence the working row shows while `ghost` is current. */
export function ghostSentence(ghost: Ghost): string {
  const { ask, forecast } = ghost;
  const b = oneLine(ask.branch);
  const x = oneLine(ask.name);
  const { Moves: moves, Adds: adds, Copies: copies } = parts(forecast);
  switch (ask.kind) {
    case "Merge":
      if (forecast === "Nothing") return `Merge: ${b} already contains ${x}. Nothing would change.`;
      if (moves) return `Merge: ${b} would move forward ${commits(moves.joins)} to ${x}, with no merge commit.`;
      if (adds) return `Merge: a new merge commit would join ${x} into ${b}, bringing in ${commits(adds.joins)}.`;
      break;
    case "Rebase":
      if (forecast === "Nothing") return `Rebase: ${b} is already on top of ${x}. Nothing would change.`;
      if (moves) return `Rebase: ${b} would move forward ${commits(moves.joins)} to ${x}.`;
      if (copies) return `Rebase: up to ${commits(copies.commits)} of ${b} would be copied onto ${x}.`;
      break;
    case "CherryPick":
      if (forecast === "Moot") return `Cherry-pick: ${b} already contains ${x}, so there may be nothing to copy.`;
      if (adds) return `Cherry-pick: a copy of ${x} would be added on top of ${b}.`;
      break;
    case "Revert":
      if (forecast === "Moot") return `Revert: ${b} does not contain ${x}, so there may be nothing to undo.`;
      if (adds) return `Revert: a new commit undoing ${x} would be added on top of ${b}.`;
      break;
    case "Reset":
      if (forecast === "Nothing") return `Reset: ${b} is already at ${x}. Nothing would change.`;
      if (moves && moves.leaves === 0) return `Reset: ${b} would move forward ${commits(moves.joins)} to ${x}.`;
      if (moves && moves.joins === 0) return `Reset: ${b} would move back to ${x}; ${commits(moves.leaves)} would leave it.`;
      if (moves) return `Reset: ${b} would move to ${x}; ${commits(moves.leaves)} would leave it and ${commitCount(moves.joins)} would join it.`;
      break;
  }
  // Unknown, and any outcome the core does not give for this kind.
  return `${VERB[ask.kind]}: no preview for this one.`;
}

/** What the graph marks for a ghost: a pill before one commit's labels, or rings around parents. */
export type GhostMarks = { label: { oid: string; text: string } | null; parents: string[] };

/** What the graph draws; null when the outcome has no marks (Nothing, Moot, Unknown). */
export function ghostMarks(ghost: Ghost): GhostMarks | null {
  const { Moves: moves, Adds: adds, Copies: copies } = parts(ghost.forecast);
  const b = oneLine(ghost.ask.branch);
  if (moves) return { label: { oid: moves.to, text: b }, parents: [] };
  if (copies) return { label: { oid: copies.onto, text: `${b} +${commitCount(copies.commits)}` }, parents: [] };
  if (adds) return { label: null, parents: adds.parents };
  return null;
}
