/**
 * What the palette lists for a query: its sections in order (actions, references,
 * changed files, repositories, commits), each ranked by the fuzzy matcher over what
 * the interface already holds, at most `PER_SECTION` rows each and `IN_ALL` in all.
 * Every string shown is made safe with `oneLine`, and matched on as shown, so the
 * marked ranges fall on the characters drawn. And step two: the references a picker
 * accepts, or one reference's menu items.
 *
 * The last ranking of each list is kept, keyed by the query and the list, so a render
 * that changes neither (an arrow key, the pointer, the count announcement, a write
 * starting) does not run the matcher again.
 */
import type { RefTarget_Serialize as CoreRef, RebaseStart, RepoId, Refs_Serialize, Status } from "../../ipc/bindings";
import type { AppContext, WorkspaceContext } from "../actions/context";
import { paletteActions } from "../actions/paletteActions";
import { refMenuEntries } from "../actions/refActions";
import type { Action, CommitPicker, PaletteEntry, RefPicker } from "../actions/types";
import { oneLine } from "../oplog/text";
import type { RefTarget } from "../refs/target";
import type { CommitSearch } from "./commitSearch";
import { rankItems, type Ranges } from "./match";

/** The most rows one section of step one shows. */
export const PER_SECTION = 8;
/** The most rows step one shows in all, and step two's limit. */
export const IN_ALL = 50;

/** What every row has: a `key` unique in the list, the `text` shown (through `oneLine`), and the matched `ranges` of that text. */
type Base = { key: string; text: string; ranges: Ranges };
/**
 * One palette row. `action`: an action or picker of the action list; `ref`: a reference,
 * with why its default (Switch) is disabled; `file`: a changed file and its side; `tab`: an
 * open tab; `recent`: an entry of the recent list by index; `commit`: a commit the core's
 * search found.
 */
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

/** One group of rows under a `heading`; `id` names the kind, and step two shows its rows under `refs`. */
export type Section = { id: "actions" | "refs" | "files" | "repos" | "commits"; heading: string; rows: Row[] };

/** A searchable entry: its `key`, the `text` matched and shown, and the `value` a row is made from. */
type Item<T> = { key: string; text: string; value: T };

/**
 * Which list a ranking is of: the list itself where it is kept between reads (references,
 * files), otherwise its keys and texts (`contentId`), which are all the ranking depends on.
 */
type ListId = object | string;
/** One kept ranking: what it is of (`list`, `query`, `limit`) and the items in order with their ranges. */
type Ranking = { list: ListId; query: string; limit: number; order: { item: Item<unknown>; ranges: Ranges }[] };
/** Per kind of list (`slot`), its last ranking. */
const lastRanking = new Map<string, Ranking>();

/** The identity of a list rebuilt on each render: its keys and texts. */
function contentId(items: readonly Item<unknown>[]): string {
  return items.map((i) => `${i.key}\u0000${i.text}`).join("\n");
}

/**
 * Ranks `items` by `query`, keeping at most `limit`. The ranking of `slot` is reused while
 * its `list` (`items` unless given) and the query are unchanged; a list rebuilt on each
 * render then takes its items as they are now, by key, so what an item holds besides its
 * text (an action's availability) is always current.
 */
function ranked<T>(
  slot: string,
  query: string,
  items: readonly Item<T>[],
  limit: number,
  list: ListId = items,
): (Item<T> & { ranges: Ranges })[] {
  const last = lastRanking.get(slot);
  if (last && last.list === list && last.query === query && last.limit === limit) {
    if (typeof list !== "string") return last.order.map(({ item, ranges }) => ({ ...(item as Item<T>), ranges }));
    const byKey = new Map(items.map((i) => [i.key, i]));
    return last.order.map(({ item, ranges }) => ({ ...byKey.get(item.key)!, ranges }));
  }
  const order = rankItems(query, items, (i) => i.text, limit).map(({ item, match }) => ({ item, ranges: match.ranges }));
  lastRanking.set(slot, { list, query, limit, order });
  return order.map(({ item, ranges }) => ({ ...item, ranges }));
}

// The searchable lists, built once per references read and per status read (the same
// objects are kept until the next read), so a keystroke only runs the matcher.
const refLists = new WeakMap<Refs_Serialize, Item<RefTarget>[]>();
/** The configured remotes as items, per references read. */
const remoteLists = new WeakMap<Refs_Serialize, Item<RefTarget>[]>();
/** The changed files as items, per status read. */
const fileLists = new WeakMap<Status, Item<{ side: "Unstaged" | "Staged"; path: string }>[]>();

/**
 * Locals, remotes, tags, then stashes, as `RefTarget`s with the text shown. A remote
 * branch or tag with no commit (a tag on a blob or tree, a reference that cannot be read)
 * is left out, as the sidebar gives it no click and no menu.
 */
export function refItems(refs: Refs_Serialize | null): Item<RefTarget>[] {
  if (!refs) return [];
  let list = refLists.get(refs);
  if (!list) {
    const named = (prefix: string, kind: "Remote" | "Tag") => (r: CoreRef): Item<RefTarget>[] =>
      r.oid === null ? [] : [{ key: `${prefix}:${r.name}`, text: oneLine(r.name), value: { kind, name: r.name, oid: r.oid } }];
    list = [
      ...refs.locals.map((b): Item<RefTarget> => ({
        key: `l:${b.name}`,
        text: oneLine(b.name),
        value: { kind: "Local", name: b.name, oid: b.oid, isHead: b.is_head },
      })),
      ...refs.remotes.flatMap(named("r", "Remote")),
      ...refs.tags.flatMap(named("t", "Tag")),
      ...refs.stashes.map((s): Item<RefTarget> => ({
        key: `s:${s.index}:${s.oid}`,
        text: oneLine(`Stash ${s.index}: ${s.message}`),
        value: { kind: "Stash", index: s.index, oid: s.oid, message: s.message },
      })),
    ];
    refLists.set(refs, list);
  }
  return list;
}

/** The configured remotes, in the order the core gives them: what `Set the active remote…` picks from. */
function remoteItems(refs: Refs_Serialize | null): Item<RefTarget>[] {
  if (!refs) return [];
  let list = remoteLists.get(refs);
  if (!list) {
    list = refs.remote_names.map((name): Item<RefTarget> => ({ key: `remote:${name}`, text: oneLine(name), value: { kind: "RemoteRepo", name } }));
    remoteLists.set(refs, list);
  }
  return list;
}

/** The changed files of `status`, staged then unstaged, as items with the path shown through `oneLine`; built once per status read. */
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

/**
 * Enter's choice for `target`: a tag is revealed in the graph; a stash or the current
 * branch opens its menu; any other reference runs its menu's Switch when the menu has one,
 * else opens the menu.
 */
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
    ranked("actions", query, actions, PER_SECTION, contentId(actions)).map(({ key, text, ranges, value }) => ({ type: "action", key, text, ranges, entry: value })),
  );

  if (ws) {
    add(
      "refs",
      "Branches and tags",
      ranked("refs", query, refItems(ws.bench.refs()), PER_SECTION).map(({ key, text, ranges, value }) => {
        const d = refDefault(ws, value, busy);
        return { type: "ref", key, text, ranges, target: value, disabled: d.kind === "run" ? d.action.disabled : null };
      }),
    );
    add(
      "files",
      "Changed files",
      ranked("files", query, fileItems(ws.status()), PER_SECTION).map(({ key, text, ranges, value }) => ({ type: "file", key, text, ranges, ...value })),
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
      ranked("repos", query, repos, PER_SECTION, contentId(repos)).map(({ key, text, ranges, value }) => ({ key, text, ranges, ...value })),
    );
  }

  if (commits) {
    add(
      "commits",
      commits.heading,
      // No marks: the core found these by summary, author or id, not by the fuzzy matcher.
      commits.rows.slice(0, PER_SECTION).map((c) => ({ type: "commit", key: `c:${c.oid}`, text: oneLine(c.summary), ranges: [], oid: c.oid })),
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

/** Step two of a picker: the references (or the remotes) it accepts, each with the menu's item for it. */
export function pickerRows(query: string, ws: WorkspaceContext, picker: RefPicker): Row[] {
  const all = picker.over === "remotes" ? remoteItems(ws.bench.refs()) : refItems(ws.bench.refs());
  // What a picker accepts depends on HEAD, which is in the same references read as `all`.
  const accepted = all.filter((i) => picker.accepts(i.value));
  return ranked(`pick:${picker.id}`, query, accepted, IN_ALL, all).map(({ key, text, ranges, value }) => ({ type: "run", key, text, ranges, action: picker.forTarget(value) }));
}

/** Step two of a commit picker: the commits it can start from (`starts`, as the core listed them), newest first. */
export function commitPickerRows(query: string, picker: CommitPicker, starts: readonly RebaseStart[]): Row[] {
  const items = starts.map((c) => ({ key: `start:${c.id}`, text: oneLine(`${c.short_id} ${c.subject}`), value: c }));
  return ranked(`pick:${picker.id}`, query, items, IN_ALL, contentId(items)).map(({ key, text, ranges, value }) => ({ type: "run", key, text, ranges, action: picker.forCommit(value) }));
}

/** Step two of a reference: its menu's items, separators dropped. */
export function menuRows(query: string, ws: WorkspaceContext, target: RefTarget, busy: string | null): Row[] {
  const items = refMenuEntries(ws.bench, target, busy)
    .filter((e): e is Action => e !== "separator")
    .map((a) => ({ key: `m:${a.id}`, text: oneLine(a.label), value: a }));
  return ranked("menu", query, items, IN_ALL, contentId(items)).map(({ key, text, ranges, value }) => ({ type: "run", key, text, ranges, action: value }));
}
