/**
 * The interactive rebase dialog's plan, as pure functions over its lines: the order, an
 * action per line, the messages typed, what joins into what, the count of commits left,
 * why `Rebase` is disabled, and the plan sent to the core.
 *
 * Lines are newest first, as the graph shows them. `Squash` and `Fixup` join a line into
 * the nearest line below it that is kept (not dropped and not itself joined), as Git
 * joins a `squash` or `fixup` into the commit before it in its own, oldest-first list.
 */
import type { RebaseAction, RebaseFrom, RebaseList_Serialize as RebaseList, RebasePlan_Deserialize as RebasePlan } from "../../ipc/bindings";

/** A typed message, kept with what it was typed for. */
type Typed = { text: string; key: string };

/** One line of the dialog: a commit as `rebase_list` read it, with the action and message the person chose. */
export type Line = {
  /** The commit's full id; sent back in the plan. */
  id: string;
  /** Its short id, as Git abbreviated it. */
  shortId: string;
  /** Its subject; repository text, shown through `oneLine`. */
  subject: string;
  /** The commit's own message. */
  message: string;
  /** Whether the commit's message as stored is UTF-8 (`message` is then its bytes). */
  utf8: boolean;
  /** What happens to the commit; `Pick` when read. */
  action: RebaseAction;
  /** The message typed in this line's field: a reword's, or a joined one's (`key` says which joining). */
  typed: Typed | null;
};

/** What a line is to the others. */
export type Info = {
  /** The line this one joins into (Squash, Fixup), or null (none below to join into, or not joined). */
  joinsInto: number | null;
  /** The lines joined into this one, oldest first. */
  joined: number[];
};

/** The actions in the order the line's menu lists them. */
export const ACTIONS: RebaseAction[] = ["Pick", "Reword", "Squash", "Fixup", "Drop"];

/** Why `Rebase` is disabled when every line is dropped or joined (the core refuses such a plan too). */
export const NOTHING_LEFT = "Nothing would be left.";
/** Why `Rebase` is disabled when a message field is empty or white space (the core refuses an empty new message too). */
export const EMPTY_MESSAGE = "A reworded or squashed commit needs a message.";
/** Why `Rebase` is disabled when the plan would leave the branch as it is. */
export const UNCHANGED = "Nothing would change: choose an action or move a line first.";

/** The list's commits as lines, newest first, each a `Pick` with nothing typed. */
export function initialLines(list: RebaseList): Line[] {
  return list.commits.map((c) => ({ id: c.id, shortId: c.short_id, subject: c.subject, message: c.message, utf8: c.utf8, action: "Pick", typed: null }));
}

/** Actions set on lines before the dialog shows them: the run menu's squash or drop. */
export type RebasePreset = { action: "Squash" | "Drop"; ids: string[] };

/**
 * `lines` with `preset`'s action on each line whose id it lists, the others left as they
 * are; never `Squash` on the last (oldest) line, which has nothing below to join into.
 * The same array with no preset.
 */
export function presetLines(lines: Line[], preset: RebasePreset | undefined): Line[] {
  if (preset === undefined) return lines;
  const ids = new Set(preset.ids);
  const last = lines.length - 1;
  return lines.map((l, i) => (ids.has(l.id) && !(preset.action === "Squash" && i === last) ? { ...l, action: preset.action } : l));
}

/** Shown in place of the list when a preset names a commit the list does not hold. */
export const NOT_ALL_ON_BRANCH = "These commits are not all on the current branch.";

/**
 * Whether the list holds every commit `preset` names: a run whose newer commits are off
 * the current branch, or that reaches above its tip, does not fit. True with no preset.
 */
export function presetFits(lines: Line[], preset: RebasePreset | undefined): boolean {
  if (preset === undefined) return true;
  const ids = new Set(lines.map((l) => l.id));
  return preset.ids.every((id) => ids.has(id));
}

/** `lines` with line `i` moved one place up (`-1`) or down (`1`); the same array when it cannot move. */
export function move(lines: Line[], i: number, by: -1 | 1): Line[] {
  const to = i + by;
  if (to < 0 || to >= lines.length) return lines;
  return moveTo(lines, i, to);
}

/** `lines` with line `from` taken out and put back at `to`. */
export function moveTo(lines: Line[], from: number, to: number): Line[] {
  if (from === to || to < 0 || to >= lines.length) return lines;
  const next = [...lines];
  const [line] = next.splice(from, 1);
  next.splice(to, 0, line);
  return next;
}

/** `lines` with line `i`'s action set to `action`; what is allowed is checked by the caller (`actionBlock`). */
export function setAction(lines: Line[], i: number, action: RebaseAction): Line[] {
  return lines.map((l, j) => (j === i ? { ...l, action } : l));
}

/** `lines` with `text` typed in line `i`'s message field (its reword or its joined message, whichever it shows). */
export function setMessage(lines: Line[], i: number, text: string): Line[] {
  const key = fieldKey(lines, i);
  return lines.map((l, j) => (j === i ? { ...l, typed: { text, key } } : l));
}

/** What each line is to the others; walked oldest first, as Git reads its list. */
export function lineInfo(lines: Line[]): Info[] {
  const info: Info[] = lines.map(() => ({ joinsInto: null, joined: [] }));
  let target: number | null = null;
  for (let i = lines.length - 1; i >= 0; i--) {
    const action = lines[i].action;
    if (action === "Drop") continue;
    if (action === "Pick" || action === "Reword") {
      target = i;
      continue;
    }
    if (target !== null) {
      info[i].joinsInto = target;
      info[target].joined.push(i);
    }
  }
  return info;
}

/** Whether lines are squashed into line `i`: its field then holds the joined message. */
function squashedInto(lines: Line[], info: Info[], i: number): boolean {
  return info[i].joined.some((j) => lines[j].action === "Squash");
}

/** Which message line `i`'s field is for: a joined one (who joins), a reword, or none. */
function fieldKey(lines: Line[], i: number, info = lineInfo(lines)): string {
  if (lines[i].action === "Drop" || info[i].joinsInto !== null || lines[i].action === "Squash" || lines[i].action === "Fixup") return "";
  if (squashedInto(lines, info, i)) return `join:${info[i].joined.filter((j) => lines[j].action === "Squash").map((j) => lines[j].id).join(",")}`;
  return lines[i].action === "Reword" ? "reword" : "";
}

// Lines holding nothing but white space at the start of a message, and white space at its
// end: the same characters the core takes out of a joined message.
const LEADING_BLANK_LINES = /^(?:[ \t\r\f]*\n)+/;
/** White space at the end of a message. */
const TRAILING_SPACE = /[ \t\n\r\f]+$/;

/** The lines whose messages make up line `i`'s field: it, then the lines squashed into it, oldest first. */
function sources(lines: Line[], i: number, info: Info[]): number[] {
  return [i, ...info[i].joined.filter((j) => lines[j].action === "Squash")];
}

/**
 * Git's own joining of the messages of line `i` and the lines squashed into it (fixups
 * left out), oldest first: each without its leading blank lines and trailing white space,
 * a blank line between two. The core joins the commits' stored bytes the same way when
 * this is left as it is.
 */
export function joinedDefault(lines: Line[], i: number, info = lineInfo(lines)): string {
  const parts = sources(lines, i, info).map((j) => lines[j].message.replace(LEADING_BLANK_LINES, "").replace(TRAILING_SPACE, ""));
  return `${parts.join("\n\n")}\n`;
}

/** What line `i`'s field started with: its own message for a reword, else the joined one. */
function startingText(lines: Line[], i: number, key: string, info: Info[]): string {
  return key === "reword" ? lines[i].message : joinedDefault(lines, i, info);
}

/**
 * The message line `i` gets, as its field shows it and as it is sent, byte for byte: the
 * joined message when lines are squashed into it, a reword's message, or null when it
 * keeps its own. The one place that decides those bytes: a message others are joined
 * into (by `Squash` or `Fixup`) has no leading blank lines, as Git keeps none there,
 * whatever order the person's steps came in.
 */
export function messageOf(lines: Line[], i: number, info = lineInfo(lines)): string | null {
  const key = fieldKey(lines, i, info);
  if (key === "") return null;
  const typed = lines[i].typed;
  const text = typed && typed.key === key ? typed.text : startingText(lines, i, key, info);
  return info[i].joined.length > 0 ? text.replace(LEADING_BLANK_LINES, "") : text;
}

/** Whether line `i`'s field shows text that differs from what it started with. */
function editedAt(lines: Line[], i: number, info: Info[]): boolean {
  const key = fieldKey(lines, i, info);
  return key !== "" && messageOf(lines, i, info) !== startingText(lines, i, key, info);
}

/** Whether a message was typed and differs from what the field started with. */
export function edited(lines: Line[]): boolean {
  const info = lineInfo(lines);
  return lines.some((_, i) => editedAt(lines, i, info));
}

/**
 * Whether the person typed a message that differs from what its field started with: what
 * Escape asks about. (A field can show other text than it started with untyped: a stored
 * message's leading blank lines leave it once a line is joined into it.)
 */
export function typed(lines: Line[]): boolean {
  const info = lineInfo(lines);
  return lines.some((l, i) => {
    const key = fieldKey(lines, i, info);
    return key !== "" && l.typed !== null && l.typed.key === key && l.typed.text !== startingText(lines, i, key, info);
  });
}

/** The dialog's lines, and whether they are locked while the core works on them. */
export type PlanState = { lines: Line[]; locked: boolean };

/** A change of the dialog's state: lines read, an edit of the lines, the lock taken or released. */
export type PlanChange = { kind: "load"; lines: Line[] } | { kind: "edit"; edit: (lines: Line[]) => Line[] } | { kind: "lock" } | { kind: "unlock" };

/**
 * The dialog's state after `change`. A locked plan ignores every change but `unlock`,
 * whatever event asked for it: what the core was sent is what the dialog shows.
 */
export function reducePlan(state: PlanState, change: PlanChange): PlanState {
  if (change.kind === "unlock") return state.locked ? { ...state, locked: false } : state;
  if (state.locked) return state;
  if (change.kind === "lock") return { ...state, locked: true };
  const lines = change.kind === "load" ? change.lines : change.edit(state.lines);
  return lines === state.lines ? state : { ...state, lines };
}

/** Why a commit whose message is not stored as UTF-8 cannot be reworded or joined. */
export const NOT_UTF8 = "This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.";

/** The kept line a `Squash` on line `i` would join into: the nearest `Pick` or `Reword` below it. */
function targetBelow(lines: Line[], i: number): number | null {
  for (let j = i + 1; j < lines.length; j++) if (lines[j].action === "Pick" || lines[j].action === "Reword") return j;
  return null;
}

/**
 * Why line `i` may not take `action`, or null: a commit whose message is not stored as
 * UTF-8 is never reworded, squashed, or squashed into.
 */
export function actionBlock(lines: Line[], i: number, action: RebaseAction): string | null {
  if ((action === "Reword" || action === "Squash") && !lines[i].utf8) return NOT_UTF8;
  if (action === "Squash") {
    const target = targetBelow(lines, i);
    if (target !== null && !lines[target].utf8) return NOT_UTF8;
  }
  return null;
}

/**
 * Whether line `i` shows `Git saves this message as UTF-8 when it rewrites the commit.`:
 * its message is not stored as UTF-8, it keeps its message (Pick), and Git replays it (it
 * is at or above the oldest line that changes, or the list goes onto another commit).
 */
export function utf8Note(list: RebaseList, lines: Line[], i: number, onto: boolean): boolean {
  if (lines[i].utf8 || lines[i].action !== "Pick") return false;
  if (onto) return true;
  const info = lineInfo(lines);
  for (let k = lines.length - 1; k >= i; k--) {
    if (lines[k].id !== list.commits[k].id || sent(lines, k, info).action !== "Pick") return true;
  }
  return false;
}

/** The action and message line `i` sends: a reword left as it was is a pick, a joined message left as it was is the core's to join. */
function sent(lines: Line[], i: number, info: Info[]): { action: RebaseAction; message: string | null } {
  const line = lines[i];
  if (!editedAt(lines, i, info)) return { action: line.action === "Reword" ? "Pick" : line.action, message: null };
  return { action: line.action, message: messageOf(lines, i, info) };
}

/** How many commits there will be afterwards. */
export function resultCount(lines: Line[]): number {
  return lines.filter((l) => l.action === "Pick" || l.action === "Reword").length;
}

/** The line under the list: `Result: N commits.`, or `NOTHING_LEFT`. */
export function resultText(lines: Line[]): string {
  const n = resultCount(lines);
  if (n === 0) return NOTHING_LEFT;
  return `Result: ${n} ${n === 1 ? "commit" : "commits"}.`;
}

/** Whether `lines` differ from the list as read; replaying onto a reference is a change by itself. */
export function changed(list: RebaseList, lines: Line[], onto: boolean): boolean {
  if (onto) return true;
  const info = lineInfo(lines);
  return lines.some((l, i) => l.id !== list.commits[i].id || sent(lines, i, info).action !== "Pick");
}

/** Why `Rebase` is disabled, or null. */
export function blocker(list: RebaseList, lines: Line[], onto: boolean): string | null {
  if (resultCount(lines) === 0) return NOTHING_LEFT;
  const info = lineInfo(lines);
  for (let i = lines.length - 1; i >= 0; i--) {
    const l = lines[i];
    if ((l.action === "Squash" || l.action === "Fixup") && info[i].joinsInto === null) return `Commit ${l.shortId} has nothing below it to join into.`;
  }
  for (let i = 0; i < lines.length; i++) {
    const m = messageOf(lines, i, info);
    if (m !== null && m.trim() === "") return EMPTY_MESSAGE;
  }
  if (lines.some((l, i) => actionBlock(lines, i, l.action) !== null)) return NOT_UTF8;
  if (!changed(list, lines, onto)) return UNCHANGED;
  return null;
}

/**
 * What `Rebase` sends: the lines newest first, each edited message as typed, byte for
 * byte. Nothing is sent that was not edited: a reword left as it was is a pick, and a
 * joined message left as it was is joined by the core from the commits' stored bytes.
 */
export function toPlan(list: RebaseList, from: RebaseFrom, lines: Line[]): RebasePlan {
  const info = lineInfo(lines);
  return {
    from,
    branch: list.branch,
    tip: list.tip,
    base: list.base,
    lines: lines.map((l, i) => ({ id: l.id, ...sent(lines, i, info) })),
  };
}

/** The warning line: how many listed commits a remote-tracking branch already has, and the first such branch. */
export function warningText(list: RebaseList): string | null {
  const n = list.commits.filter((c) => (c.remote ?? null) !== null).length;
  const name = list.published_on ?? null;
  if (n === 0 || name === null) return null;
  return n === 1
    ? `1 of these commits is already on ${name}. Rewriting it means a force push.`
    : `${n} of these commits are already on ${name}. Rewriting them means a force push.`;
}
