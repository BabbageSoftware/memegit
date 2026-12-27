/**
 * Blame laid over a diff document: which commit owns each document line, grouped into the
 * blocks the gutter shows (consecutive document lines of one commit, within one hunk), and
 * the words of a block's entry. Pure arithmetic over arrays, no DOM: the gutter
 * (`blameGutter.ts`) draws only the lines in view from it.
 *
 * A deleted line is not in the version blamed, so it has no owner and ends a block. Every
 * text from the repository (names, subjects) is made safe with `oneLine`.
 */
import type { Blame, BlameCommit } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";
import type { LineMeta } from "./toDocument";

/** One block of the gutter: document lines `first` to `last` (0-based), owned by `commit`. */
export type DocBlock = {
  /** The block's first document line, 0-based. */
  first: number;
  /** The block's last document line, 0-based. */
  last: number;
  /** The commit that owns its lines. */
  commit: BlameCommit;
  /** 0 or 1, alternating block by block: the gutter shades every other block. */
  parity: 0 | 1;
};

/** The blame of a whole document: each line's block (`-1`: none) and the blocks in order. */
export type BlameLayout = {
  /** Per document line, the index of its block in `blocks`, or -1 for a line with no owner. */
  blockOf: Int32Array;
  /** The blocks, in document order. */
  blocks: DocBlock[];
};

/** What the gutter says for lines not committed yet, and the hover card's heading for them. */
export const NOT_COMMITTED = "Not committed yet";

/**
 * Lays `blame` (of the version shown, numbered as `LineMeta.newNo`) over the document of
 * `lineMeta`. Linear in lines plus blocks: both run in line order.
 */
export function layoutBlame(blame: Blame, lineMeta: readonly LineMeta[]): BlameLayout {
  const blockOf = new Int32Array(lineMeta.length).fill(-1);
  const blocks: DocBlock[] = [];
  let at = 0; // the blame block that may hold the next new-side line
  let previous: number | null = null; // the commit index owning the line before, in this block
  for (let i = 0; i < lineMeta.length; i++) {
    const m = lineMeta[i];
    const n = m.newNo;
    if (n === null || m.hunkStart) previous = null;
    if (n === null) continue;
    while (at < blame.blocks.length && blame.blocks[at].start + blame.blocks[at].lines - 1 < n) at++;
    const owner = blame.blocks[at];
    if (!owner || owner.start > n) {
      previous = null;
      continue;
    }
    if (previous !== owner.commit || blocks.length === 0) {
      blocks.push({ first: i, last: i, commit: blame.commits[owner.commit], parity: (blocks.length % 2) as 0 | 1 });
      previous = owner.commit;
    }
    const block = blocks.length - 1;
    blocks[block].last = i;
    blockOf[i] = block;
  }
  return { blockOf, blocks };
}

/** The first seven characters of a commit id. */
export function shortId(oid: string): string {
  return oid.slice(0, 7);
}

/** A name made short for the gutter: the first word and the last word's initial, at most 14 characters. */
export function shortAuthor(name: string): string {
  const words = oneLine(name).trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "";
  const short = words.length > 1 ? `${words[0]} ${[...words[words.length - 1]][0]}.` : words[0];
  const chars = [...short];
  return chars.length > 14 ? `${chars.slice(0, 13).join("")}…` : short;
}

/** A commit's date as the gutter shows it: year, month and day, in the person's time zone. */
export function shortDate(seconds: number): string {
  const d = new Date(seconds * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

/** A commit's date and time as the hover card shows it, as the commit details show it. */
export function longDate(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
}

/** The words of a block's gutter entry: short id, short name and date, or that it is not committed yet. */
export function entryText(commit: BlameCommit): string {
  if (commit.uncommitted) return NOT_COMMITTED;
  return `${shortId(commit.oid)} ${shortAuthor(commit.author)} ${shortDate(commit.time)}`;
}
