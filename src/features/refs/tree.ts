/**
 * The left panel's folders: branches that share a prefix (the text before a `/`) fold
 * away together, under LOCAL and under each remote alike.
 *
 * A folder exists for a prefix when two or more of the branches start with it followed by
 * `/`; a branch alone under its prefix is a plain line with its full name. Inside a folder
 * the rule applies again to what follows the folder's prefix, so a level that only one
 * branch continues stays joined (`release` ▸ `2026/q1`, `hotfix`). At each level the lines
 * keep the list's order (by name), a folder standing where its name sorts. A name with an empty part
 * (`a//b`, `a/`, `/a`), which Git does not allow, is a plain line with its full name.
 *
 * The lines are built in one walk: each name is looked at once per level it sits in, and
 * not at all below a folded folder.
 */

/** A fold's key: the section, the remote (empty under LOCAL) and the folder's full prefix; a remote's own line has an empty prefix. */
export type FoldKey = string;

/** One line of a section in the left panel, in the order shown. */
export type TreeLine =
  /** A branch: its folder depth, its name past its folders' parts (`short`), its `full` name, and `index`, its place in the section's list of names. */
  | { kind: "branch"; depth: number; short: string; full: string; index: number }
  /**
   * A folder: its own part of the names (`name`), the full `prefix` it stands for, its fold
   * `key`, how many branches it holds, whether it is open, and whether it is folded over the
   * current branch.
   */
  | { kind: "folder"; depth: number; name: string; prefix: string; key: FoldKey; count: number; open: boolean; holdsCurrent: boolean }
  /** A remote's own line under REMOTE: its name, its fold key, its number of branches and whether it is open; `foldersOf` never gives one. */
  | { kind: "remote"; name: string; key: FoldKey; count: number; open: boolean };

/** The key of a folder (or, with `prefix` empty, of a remote's own line). */
export function foldKey(section: "Local" | "Remote", remote: string | null, prefix: string): FoldKey {
  return `${section}\n${remote ?? ""}\n${prefix}`;
}

/** Whether `name` has an empty part: it starts or ends with `/`, or holds `//`. */
export function hasEmptyPart(name: string): boolean {
  return name.startsWith("/") || name.endsWith("/") || name.includes("//");
}

/** One entry of a level before it is ordered: a plain name, or a group sharing the next part. */
type Entry = { text: string; plain: number } | { text: string; members: number[] };

/**
 * The core's order of two names: by UTF-8 bytes, which is by code point. UTF-16 units
 * agree except where a surrogate meets a unit at or above U+E000, so those are shifted.
 */
export function byteOrder(a: string, b: string): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    let x = a.charCodeAt(i);
    let y = b.charCodeAt(i);
    if (x === y) continue;
    if (x >= 0xd800) x = x >= 0xe000 ? x - 0x800 : x + 0x2000;
    if (y >= 0xd800) y = y >= 0xe000 ? y - 0x800 : y + 0x2000;
    return x - y;
  }
  return a.length - b.length;
}

/**
 * A level's entries in order: the plain lines (a branch alone under its prefix included)
 * keep the order they came in, by the name they show; each folder is merged in where its
 * name sorts among them. With no folder nothing moves.
 */
function ordered(entries: readonly Entry[], names: readonly string[], offset: number): Entry[] {
  const plain: Entry[] = [];
  const folders: Entry[] = [];
  for (const e of entries) {
    if ("plain" in e) plain.push(e);
    else if (e.members.length === 1) plain.push({ text: names[e.members[0]].slice(offset), plain: e.members[0] });
    else folders.push(e);
  }
  if (folders.length === 0) return plain;
  folders.sort((a, b) => byteOrder(a.text, b.text));
  const out: Entry[] = [];
  let i = 0;
  for (const f of folders) {
    while (i < plain.length && byteOrder(plain[i].text, f.text) <= 0) out.push(plain[i++]);
    out.push(f);
  }
  while (i < plain.length) out.push(plain[i++]);
  return out;
}

/**
 * Folders by the rules of this file's header over `names` (already in display order); a
 * folded folder's lines are left out. `current` is the current branch's name in `names`,
 * if any: the outermost folded folder that holds it says so. `work`, for tests, counts the
 * names looked at.
 */
export function foldersOf(
  names: readonly string[],
  section: "Local" | "Remote",
  remote: string | null,
  folded: ReadonlySet<FoldKey>,
  current: string | null,
  work?: { steps: number },
): TreeLine[] {
  const out: TreeLine[] = [];
  const now = current === null ? -1 : names.indexOf(current);

  /** Emits the lines of `members`, which share their first `offset` characters, at `depth`. */
  function level(members: readonly number[], offset: number, depth: number) {
    if (work) work.steps += members.length;
    const entries: Entry[] = [];
    const groups = new Map<string, number[]>();
    for (const i of members) {
      const name = names[i];
      const slash = depth === 0 && hasEmptyPart(name) ? -1 : name.indexOf("/", offset);
      if (slash < 0) {
        entries.push({ text: name.slice(offset), plain: i });
        continue;
      }
      const part = name.slice(offset, slash);
      const group = groups.get(part);
      if (group) group.push(i);
      else {
        const fresh = [i];
        groups.set(part, fresh);
        entries.push({ text: part, members: fresh });
      }
    }
    for (const e of ordered(entries, names, offset)) {
      if ("plain" in e || e.members.length === 1) {
        const i = "plain" in e ? e.plain : e.members[0];
        out.push({ kind: "branch", depth, short: names[i].slice(offset), full: names[i], index: i });
        continue;
      }
      const prefix = names[e.members[0]].slice(0, offset + e.text.length);
      const key = foldKey(section, remote, prefix);
      const open = !folded.has(key);
      const holdsCurrent = !open && now >= 0 && e.members.includes(now);
      out.push({ kind: "folder", depth, name: e.text, prefix, key, count: e.members.length, open, holdsCurrent });
      if (open) level(e.members, prefix.length + 1, depth + 1);
    }
  }

  level(
    names.map((_, i) => i),
    0,
    0,
  );
  return out;
}

/**
 * Whether the folder of `prefix` exists among `names` (at any depth): two or more names
 * without an empty part start with it followed by `/`. A fold whose folder does not is
 * forgotten.
 */
export function folderExists(names: readonly string[], prefix: string): boolean {
  const start = `${prefix}/`;
  let n = 0;
  for (const name of names) if (name.startsWith(start) && !hasEmptyPart(name) && ++n === 2) return true;
  return false;
}
