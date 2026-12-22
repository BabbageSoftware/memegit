/**
 * What the palette lists for a query: its sections in order (actions, references,
 * changed files, repositories, commits), each ranked by the fuzzy matcher over what
 * the interface already holds, at most `PER_SECTION` rows each and `IN_ALL` in all.
 * Every string shown is made safe with `oneLine`, and matched on as shown, so the
 * marked ranges fall on the characters drawn. And step two: the references a picker
 * accepts, or one reference's menu items.
 */
import type { RefTarget_Serialize as CoreRef, RepoId, Refs_Serialize, Status } from "../../ipc/bindings";
import type { AppContext, WorkspaceContext } from "../actions/context";
import { paletteActions } from "../actions/paletteActions";
import { refMenuEntries } from "../actions/refActions";
import type { Action, PaletteEntry, RefPicker } from "../actions/types";
import { oneLine } from "../oplog/text";
import type { RefTarget } from "../refs/RefMenu";
import type { CommitSearch } from "./commitSearch";
import { fuzzyMatch, rankItems, type Ranges } from "./match";

export const PER_SECTION = 8;
export const IN_ALL = 50;

type Base = { key: string; text: string; ranges: Ranges };
export type Row = Base &
  (
    | { type: "action"; entry: PaletteEntry }
    | { type: "ref"; target: RefTarget; disabled: string | null }
    | { type: "file"; side: "Unstaged" | "Staged"; path: string }
    | { type: "tab"; id: RepoId }
    | { type: "recent"; index: number }
    | { type: "commit"; oid: string }
    /** A step-two row: runs `action`. */
    | { type: "run"; action: Action }
  );

export type Section = { id: "actions" | "refs" | "files" | "repos" | "commits"; heading: string; rows: Row[] };

type Item<T> = { key: string; text: string; value: T };

/** Ranks `items` by `query`, keeping at most `limit`. */
function ranked<T>(query: string, items: readonly Item<T>[], limit: number): (Item<T> & { ranges: Ranges })[] {
  return rankItems(query, items, (i) => i.text, limit).map(({ item, match }) => ({ ...item, ranges: match.ranges }));
}

// The searchable lists, built once per references read and per status read (the same
// objects are kept until the next read), so a keystroke only runs the matcher.
const refLists = new WeakMap<Refs_Serialize, Item<RefTarget>[]>();
const fileLists = new WeakMap<Status, Item<{ side: "Unstaged" | "Staged"; path: string }>[]>();

/** Locals, remotes, tags, then stashes, as `RefTarget`s with the text shown. */
export function refItems(refs: Refs_Serialize | null): Item<RefTarget>[] {
  if (!refs) return [];
  let list = refLists.get(refs);
  if (!list) {
    const named = (prefix: string, kind: "Remote" | "Tag") => (r: CoreRef) => ({
      key: `${prefix}:${r.name}`,
      text: oneLine(r.name),
      value: { kind, name: r.name, oid: r.oid } as RefTarget,
    });
    list = [
      ...refs.locals.map((b) => ({
        key: `l:${b.name}`,
        text: oneLine(b.name),
        value: { kind: "Local", name: b.name, oid: b.oid, isHead: b.is_head } as RefTarget,
      })),
      ...refs.remotes.map(named("r", "Remote")),
      ...refs.tags.map(named("t", "Tag")),
      ...refs.stashes.map((s) => ({
        key: `s:${s.index}:${s.oid}`,
        text: oneLine(`Stash ${s.index}: ${s.message}`),
        value: { kind: "Stash", index: s.index, oid: s.oid, message: s.message } as RefTarget,
      })),
    ];
    refLists.set(refs, list);
  }
  return list;
}

function fileItems(status: Status | null) {
  if (!status) return [];
  let list = fileLists.get(status);
  if (!list) {
    const of = (side: "Unstaged" | "Staged") => (f: { path: string }) => ({
      key: `${side}:${f.path}`,
      text: oneLine(f.path),
      value: { side, path: f.path },
    });
    list = [...status.staged.map(of("Staged")), ...status.unstaged.map(of("Unstaged"))];
    fileLists.set(status, list);
  }
  return list;
}

/** What Enter on a reference row does: run the menu's Switch, open its menu, or reveal it. */
export type RefDefault = { kind: "run"; action: Action } | { kind: "menu" } | { kind: "reveal"; oid: string };

export function refDefault(ws: WorkspaceContext, target: RefTarget, busy: string | null): RefDefault {
  if (target.kind === "Tag") return { kind: "reveal", oid: target.oid };
  if (target.kind === "Stash" || (target.kind === "Local" && target.isHead)) return { kind: "menu" };
  const switchTo = refMenuEntries(ws.bench, target, busy).find((e): e is Action => e !== "separator" && e.id === "ref.switch");
  return switchTo ? { kind: "run", action: switchTo } : { kind: "menu" };
}

/** Step one: the sections for `query`, empty ones dropped. */
export function buildSections(
  query: string,
  app: AppContext | null,
  ws: WorkspaceContext | null,
  busy: string | null,
  commits: CommitSearch | null = null,
): Section[] {
  const sections: Section[] = [];
  const add = (id: Section["id"], heading: string, rows: Row[]) => {
    if (rows.length > 0) sections.push({ id, heading, rows });
  };

  const actions = paletteActions(app, ws).map((entry) => ({ key: `a:${entry.id}:${entry.label}`, text: oneLine(entry.label), value: entry }));
  add(
    "actions",
    "Actions",
    ranked(query, actions, PER_SECTION).map(({ key, text, ranges, value }) => ({ type: "action", key, text, ranges, entry: value })),
  );

  if (ws) {
    add(
      "refs",
      "Branches and tags",
      ranked(query, refItems(ws.bench.refs()), PER_SECTION).map(({ key, text, ranges, value }) => {
        const d = refDefault(ws, value, busy);
        return { type: "ref", key, text, ranges, target: value, disabled: d.kind === "run" ? d.action.disabled : null };
      }),
    );
    add(
      "files",
      "Changed files",
      ranked(query, fileItems(ws.status()), PER_SECTION).map(({ key, text, ranges, value }) => ({ type: "file", key, text, ranges, ...value })),
    );
  }

  if (app) {
    const repos: Item<{ type: "tab"; id: RepoId } | { type: "recent"; index: number }>[] = [
      ...app.tabs.map((t) => ({ key: `tab:${t.id}`, text: oneLine(t.name), value: { type: "tab" as const, id: t.id } })),
      ...app.recent.map((path, index) => ({ key: `recent:${index}`, text: oneLine(path), value: { type: "recent" as const, index } })),
    ];
    add(
      "repos",
      "Repositories",
      ranked(query, repos, PER_SECTION).map(({ key, text, ranges, value }) => ({ key, text, ranges, ...value })),
    );
  }

  if (commits) {
    add(
      "commits",
      commits.heading,
      commits.rows.slice(0, PER_SECTION).map((c) => {
        const text = oneLine(c.summary);
        return { type: "commit", key: `c:${c.oid}`, text, ranges: fuzzyMatch(query, text)?.ranges ?? [], oid: c.oid };
      }),
    );
  }

  // At most IN_ALL rows, taken in section order.
  let room = IN_ALL;
  return sections.flatMap((s) => {
    const rows = s.rows.slice(0, room);
    room -= rows.length;
    return rows.length > 0 ? [{ ...s, rows }] : [];
  });
}

/** Step two of a picker: the references it accepts, each with the menu's item for it. */
export function pickerRows(query: string, ws: WorkspaceContext, picker: RefPicker): Row[] {
  const accepted = refItems(ws.bench.refs()).filter((i) => picker.accepts(i.value));
  return ranked(query, accepted, IN_ALL).map(({ key, text, ranges, value }) => ({ type: "run", key, text, ranges, action: picker.forTarget(value) }));
}

/** Step two of a reference: its menu's items, separators dropped. */
export function menuRows(query: string, ws: WorkspaceContext, target: RefTarget, busy: string | null): Row[] {
  const items = refMenuEntries(ws.bench, target, busy)
    .filter((e): e is Action => e !== "separator")
    .map((a) => ({ key: `m:${a.id}`, text: oneLine(a.label), value: a }));
  return ranked(query, items, IN_ALL).map(({ key, text, ranges, value }) => ({ type: "run", key, text, ranges, action: value }));
}
