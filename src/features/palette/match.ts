// The palette's fuzzy matcher. It runs on every keystroke over everything the palette
// lists, so it allocates nothing per item: the text is decoded into typed arrays and the
// scoring table that are reused, and ranges are built only for the rows that are shown.

/** Half-open UTF-16 ranges [start, end) of the text, ascending, adjacent ones merged. */
export type Ranges = ReadonlyArray<readonly [number, number]>;
/**
 * One text's match: `score`, higher is better (only comparable between texts matched with
 * the same query), and `ranges`, the characters matched, for marking.
 */
export type Match = { score: number; ranges: Ranges };
/** The longest query, in code points; the buffers are sized for it. */
export const MAX_QUERY = 64; // code points; a longer query matches nothing
/** One ranked item: `item` as given, and its `match`. */
export type Ranked<T> = { item: T; match: Match };

/** What each matched character adds to the score. */
const MATCHED = 1;
/** What a match on a word's first character adds (the text's first character, one after a separator, or a lower-to-upper case change). */
const WORD_START = 6;
/** What a match right after the previous match adds, beyond having no gap. */
const CONSECUTIVE = 7;
// Each unmatched character between the first and last match costs 1.
/** The table's mark for "no match ends here": far below any score a real match reaches. */
const NONE = -0x3fffffff;

// Per-text buffers, indexed by code point: the folded code point, its UTF-16 offset, its bonus.
let points = new Int32Array(256);
/** Each code point's UTF-16 offset, and one past the last: the text's length. */
let offsets = new Int32Array(257);
/** Each code point's word-start bonus (`WORD_START` or 0). */
let bonuses = new Int8Array(256);
// Best score with query character i matched at text position j, at [i * n + j].
let table = new Int32Array(MAX_QUERY * 256);

/** The lower-cased code point of each non-ASCII code point met, kept for the session. */
const foldCache = new Map<number, number>();
/** The case bits (`UPPER`, `LOWER`) of each non-ASCII code point met, kept for the session. */
const caseCache = new Map<number, number>();
/** Case bit: the code point has a different lower-case form. */
const UPPER = 1;
/** Case bit: the code point has a different upper-case form. */
const LOWER = 2;

/** Lower-cases one code point and keeps the first code point of the result (İ folds to i). */
function fold(cp: number): number {
  if (cp < 128) return cp >= 65 && cp <= 90 ? cp + 32 : cp;
  let folded = foldCache.get(cp);
  if (folded === undefined) {
    folded = String.fromCodePoint(cp).toLowerCase().codePointAt(0)!;
    foldCache.set(cp, folded);
  }
  return folded;
}

/** The case bits of one code point, for finding word starts in camelCase. */
function caseOf(cp: number): number {
  if (cp < 128) return cp >= 65 && cp <= 90 ? UPPER : cp >= 97 && cp <= 122 ? LOWER : 0;
  let c = caseCache.get(cp);
  if (c === undefined) {
    const s = String.fromCodePoint(cp);
    c = (s !== s.toLowerCase() ? UPPER : 0) | (s !== s.toUpperCase() ? LOWER : 0);
    caseCache.set(cp, c);
  }
  return c;
}

/** `/ - _ . : @` and space start a word after them. */
function isSeparator(cp: number): boolean {
  return cp === 47 || cp === 45 || cp === 95 || cp === 46 || cp === 58 || cp === 64 || cp === 32;
}

/** The query as folded code points, or null when it is longer than MAX_QUERY. */
function foldQuery(query: string): Int32Array | null {
  const folded = new Int32Array(MAX_QUERY);
  let m = 0;
  for (const ch of query) {
    if (m === MAX_QUERY) return null;
    folded[m++] = fold(ch.codePointAt(0)!);
  }
  return folded.subarray(0, m);
}

/**
 * Decodes the text into the buffers and returns its length in code points, or -1 when the
 * query is not a subsequence of it (checked in the same pass, before any scoring).
 */
function decode(q: Int32Array, text: string): number {
  const length = text.length;
  if (points.length < length) {
    points = new Int32Array(length * 2);
    offsets = new Int32Array(length * 2 + 1);
    bonuses = new Int8Array(length * 2);
  }
  const m = q.length;
  let next = 0; // query characters found so far, greedily
  let n = 0;
  let prev = -1;
  for (let u = 0; u < length; ) {
    let cp = text.charCodeAt(u);
    let width = 1;
    if (cp >= 0xd800 && cp <= 0xdbff && u + 1 < length) {
      const low = text.charCodeAt(u + 1);
      if (low >= 0xdc00 && low <= 0xdfff) {
        cp = 0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00);
        width = 2;
      }
    }
    const folded = fold(cp);
    points[n] = folded;
    offsets[n] = u;
    const wordStart =
      prev < 0 || isSeparator(prev) || ((caseOf(cp) & UPPER) !== 0 && (caseOf(prev) & LOWER) !== 0);
    bonuses[n] = wordStart ? WORD_START : 0;
    if (next < m && folded === q[next]) next++;
    prev = cp;
    n++;
    u += width;
  }
  offsets[n] = length;
  return next === m ? n : -1;
}

/** Fills the table for a decoded text of n code points and returns the best score. */
function score(q: Int32Array, n: number): number {
  const m = q.length;
  if (table.length < m * n) table = new Int32Array(m * n * 2);
  const q0 = q[0];
  for (let j = 0; j < n; j++) table[j] = points[j] === q0 ? MATCHED + bonuses[j] : NONE;
  for (let i = 1; i < m; i++) {
    const qi = q[i];
    const row = i * n;
    const above = row - n;
    // The best (score + position) of the previous row over positions before j.
    let best = NONE;
    table[row] = NONE;
    for (let j = 1; j < n; j++) {
      const left = table[above + j - 1];
      if (left !== NONE && left + j - 1 > best) best = left + j - 1;
      if (points[j] !== qi || best === NONE) {
        table[row + j] = NONE;
        continue;
      }
      let from = best - j + 1; // the gap from the best earlier match, one point per character
      if (left !== NONE && left + CONSECUTIVE > from) from = left + CONSECUTIVE;
      table[row + j] = from + MATCHED + bonuses[j];
    }
  }
  const last = (m - 1) * n;
  let top = NONE;
  for (let j = 0; j < n; j++) if (table[last + j] > top) top = table[last + j];
  return top;
}

/** Walks the filled table back from the best end and returns the matched ranges. */
function ranges(q: Int32Array, n: number, top: number): Ranges {
  const m = q.length;
  const at = new Int32Array(m);
  let j = 0;
  while (table[(m - 1) * n + j] !== top) j++;
  at[m - 1] = j;
  for (let i = m - 1; i > 0; i--) {
    const above = (i - 1) * n;
    const from = table[i * n + j] - MATCHED - bonuses[j];
    let k = j - 1;
    if (table[above + k] === NONE || table[above + k] + CONSECUTIVE !== from) {
      // Not consecutive: the latest earlier match whose gap gives this score.
      k = j - 2;
      while (table[above + k] === NONE || table[above + k] - (j - k - 1) !== from) k--;
    }
    at[i - 1] = k;
    j = k;
  }
  const out: [number, number][] = [];
  for (let i = 0; i < m; i++) {
    const start = offsets[at[i]];
    const end = offsets[at[i] + 1];
    const tail = out[out.length - 1];
    if (tail !== undefined && tail[1] === start) tail[1] = end;
    else out.push([start, end]);
  }
  return out;
}

/**
 * Matches `query` against `text`, ignoring case: null when the query is longer than
 * `MAX_QUERY` or its characters are not all in the text in order. An empty query matches
 * with score 0 and no ranges.
 */
export function fuzzyMatch(query: string, text: string): Match | null {
  const q = foldQuery(query);
  if (q === null) return null;
  if (q.length === 0) return { score: 0, ranges: [] };
  const n = decode(q, text);
  if (n < 0) return null;
  const top = score(q, n);
  return { score: top, ranges: ranges(q, n, top) };
}

/** At most `limit` matches, by score descending, ties in input order. Empty query: the first `limit`, score 0, no ranges. */
export function rankItems<T>(query: string, items: readonly T[], text: (item: T) => string, limit: number): Ranked<T>[] {
  if (limit <= 0) return [];
  const q = foldQuery(query);
  if (q === null) return [];
  if (q.length === 0) return items.slice(0, limit).map((item) => ({ item, match: { score: 0, ranges: [] } }));
  // The best `limit` so far, by score descending; a later item enters only by scoring higher.
  const kept: number[] = [];
  const scores: number[] = [];
  for (let index = 0; index < items.length; index++) {
    const n = decode(q, text(items[index]));
    if (n < 0) continue;
    const s = score(q, n);
    if (kept.length === limit && s <= scores[limit - 1]) continue;
    let at = kept.length === limit ? limit - 1 : kept.length;
    while (at > 0 && scores[at - 1] < s) {
      kept[at] = kept[at - 1];
      scores[at] = scores[at - 1];
      at--;
    }
    kept[at] = index;
    scores[at] = s;
  }
  return kept.map((index) => ({ item: items[index], match: fuzzyMatch(query, text(items[index]))! }));
}
