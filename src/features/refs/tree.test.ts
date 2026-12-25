/**
 * Tests of the sidebar's folders (`tree.ts`): where folders stand and how they sort (by
 * bytes), empty parts, folds, the current branch inside a folded folder, and one pass over
 * many names.
 */
import { describe, expect, test } from "vitest";
import { foldersOf, type FoldKey, type TreeLine } from "./tree";

const NONE: ReadonlySet<FoldKey> = new Set();
const key = (prefix: string, remote: string | null = null, section: "Local" | "Remote" = "Local"): FoldKey => `${section}\n${remote ?? ""}\n${prefix}`;

/** Each line as a short text: `▸`/`▾` for a folder (with its count), indented two spaces per depth. */
function shape(lines: TreeLine[]): string[] {
  return lines.map((l) => {
    if (l.kind === "remote") return `remote ${l.name}`;
    const pad = "  ".repeat(l.depth);
    return l.kind === "folder" ? `${pad}${l.open ? "▾" : "▸"} ${l.name} (${l.count})` : `${pad}${l.short}`;
  });
}

describe("foldersOf", () => {
  test("a_folder_needs_two_branches", () => {
    const names = ["features/login", "features/search", "hotfix-1", "sdd/mem-probe"];
    const lines = foldersOf(names, "Local", null, NONE, null);
    expect(shape(lines)).toEqual(["▾ features (2)", "  login", "  search", "hotfix-1", "sdd/mem-probe"]);
    // A branch's line keeps its full name and its place in the list it came from.
    expect(lines[1]).toEqual({ kind: "branch", depth: 1, short: "login", full: "features/login", index: 0 });
    expect(lines[4]).toEqual({ kind: "branch", depth: 0, short: "sdd/mem-probe", full: "sdd/mem-probe", index: 3 });
    expect(lines[0]).toEqual({ kind: "folder", depth: 0, name: "features", prefix: "features", key: key("features"), count: 2, open: true, holdsCurrent: false });
  });

  test("deeper_levels_and_joined_levels", () => {
    expect(shape(foldersOf(["release/2026/q1", "release/2026/q2"], "Local", null, NONE, null))).toEqual([
      "▾ release (2)",
      "  ▾ 2026 (2)",
      "    q1",
      "    q2",
    ]);
    const joined = foldersOf(["release/2026/q1", "release/hotfix"], "Local", null, NONE, null);
    expect(shape(joined)).toEqual(["▾ release (2)", "  2026/q1", "  hotfix"]);
    expect(joined[1]).toMatchObject({ short: "2026/q1", full: "release/2026/q1" });
    // A deeper folder's key holds its full prefix.
    const deep = foldersOf(["release/2026/q1", "release/2026/q2"], "Remote", "origin", NONE, null);
    expect(deep[1]).toMatchObject({ kind: "folder", name: "2026", prefix: "release/2026", key: key("release/2026", "origin", "Remote") });
  });

  test("a_folder_stands_where_its_name_sorts", () => {
    // In the list's order `features-x` comes before `features/a` ('-' sorts before '/'),
    // but the folder's name, `features`, sorts before `features-x`.
    const names = ["a", "features-x", "features/a", "features/b", "g", "z/1", "z/2"];
    expect(shape(foldersOf(names, "Local", null, NONE, null))).toEqual(["a", "▾ features (2)", "  a", "  b", "features-x", "g", "▾ z (2)", "  1", "  2"]);
    // Inside a folder too.
    const inner = ["r/b", "r/c/1", "r/c/2", "r/d"];
    expect(shape(foldersOf(inner, "Local", null, NONE, null))).toEqual(["▾ r (4)", "  b", "  ▾ c (2)", "    1", "    2", "  d"]);
  });

  test("a_branch_alone_under_its_prefix_sorts_by_its_full_name", () => {
    // The core's order: '-' sorts before '/'. A branch alone under its prefix is a plain
    // line and keeps its place by its whole name, not by its first part.
    expect(shape(foldersOf(["fix-1", "fix/a"], "Local", null, NONE, null))).toEqual(["fix-1", "fix/a"]);
    expect(shape(foldersOf(["hotfix-1", "sdd-old", "sdd/mem-probe"], "Local", null, NONE, null))).toEqual(["hotfix-1", "sdd-old", "sdd/mem-probe"]);
    // Inside a folder too.
    expect(shape(foldersOf(["r/fix-1", "r/fix/a"], "Local", null, NONE, null))).toEqual(["▾ r (2)", "  fix-1", "  fix/a"]);
  });

  test("a_list_with_no_folders_keeps_the_order_it_came_in", () => {
    const names = ["a-b", "a/b", "a.c", "b/x", "b0", "c//d", "c/", "d/e/f", "z"];
    expect(shape(foldersOf(names, "Local", null, NONE, null))).toEqual(names);
    // Even an order that is not code-unit order: no folder, nothing moves.
    const odd = ["z/1", "a/1", "m"];
    expect(shape(foldersOf(odd, "Local", null, NONE, null))).toEqual(odd);
  });

  test("folders_sort_by_their_names_among_themselves", () => {
    // In the core's order `x-1/…` comes before `x/…`; by name the folder `x` comes first.
    expect(shape(foldersOf(["x-1/a", "x-1/b", "x/a", "x/b"], "Local", null, NONE, null))).toEqual(["▾ x (2)", "  a", "  b", "▾ x-1 (2)", "  a", "  b"]);
    expect(shape(foldersOf(["x-0", "x-1/a", "x-1/b", "x/a", "x/b"], "Local", null, NONE, null))).toEqual(["▾ x (2)", "  a", "  b", "x-0", "▾ x-1 (2)", "  a", "  b"]);
    // The same one level down.
    expect(shape(foldersOf(["r/x-0", "r/x-1/a", "r/x-1/b", "r/x/a", "r/x/b"], "Local", null, NONE, null))).toEqual([
      "▾ r (5)",
      "  ▾ x (2)",
      "    a",
      "    b",
      "  x-0",
      "  ▾ x-1 (2)",
      "    a",
      "    b",
    ]);
  });

  test("byte_order_not_code_unit_order", () => {
    // U+FF21 is before U+1F600 by code point (the core's UTF-8 byte order), after it by UTF-16 unit.
    const wide = "\uFF21";
    const astral = "\u{1F600}";
    expect(shape(foldersOf([`${astral}/a`, `${astral}/b`, `${wide}/a`, `${wide}/b`], "Local", null, NONE, null)).filter((l) => !l.startsWith(" "))).toEqual([
      `▾ ${wide} (2)`,
      `▾ ${astral} (2)`,
    ]);
  });

  test("a_folded_folder_hides_its_lines_and_keeps_its_count", () => {
    const names = ["a/b/1", "a/b/2", "a/c", "z"];
    const folded = new Set([key("a")]);
    expect(shape(foldersOf(names, "Local", null, folded, null))).toEqual(["▸ a (3)", "z"]);
    // The current branch inside: the outermost folded folder holds it.
    const outer = foldersOf(names, "Local", null, folded, "a/b/2");
    expect(outer[0]).toMatchObject({ kind: "folder", open: false, holdsCurrent: true });
    // An inner fold under an open folder: only the inner one is marked.
    const inner = foldersOf(names, "Local", null, new Set([key("a/b")]), "a/b/2");
    expect(shape(inner)).toEqual(["▾ a (3)", "  ▸ b (2)", "  c", "z"]);
    expect(inner.filter((l) => l.kind === "folder").map((l) => l.kind === "folder" && l.holdsCurrent)).toEqual([false, true]);
    // Both folded: the outer one stands for it; the inner one is not a line.
    const both = foldersOf(names, "Local", null, new Set([key("a"), key("a/b")]), "a/b/2");
    expect(shape(both)).toEqual(["▸ a (3)", "z"]);
    expect(both[0]).toMatchObject({ holdsCurrent: true });
    // Open folders holding it are not marked; nor is a folded one not holding it.
    expect(foldersOf(names, "Local", null, NONE, "a/b/2").some((l) => l.kind === "folder" && l.holdsCurrent)).toBe(false);
    expect(foldersOf(names, "Local", null, folded, "z")[0]).toMatchObject({ holdsCurrent: false });
    // A fold of the same prefix under another remote or under Local does not apply.
    expect(shape(foldersOf(names, "Remote", "origin", folded, null))[0]).toBe("▾ a (3)");
  });

  test("an_empty_part_is_a_plain_line", () => {
    // In the core's order.
    const names = ["/c", "a/", "a//b", "a/x", "a/y"];
    const lines = foldersOf(names, "Local", null, NONE, null);
    expect(shape(lines)).toEqual(["/c", "▾ a (2)", "  x", "  y", "a/", "a//b"]);
    expect(lines.find((l) => l.kind === "branch" && l.full === "a//b")).toMatchObject({ depth: 0, short: "a//b" });
    // Two names with an empty part make no folder of their own.
    expect(shape(foldersOf(["b//1", "b//2"], "Local", null, NONE, null))).toEqual(["b//1", "b//2"]);
  });

  test("same_name_and_letter_case", () => {
    // A branch and a folder of the same name: each is its own line.
    const both = foldersOf(["release", "release/1.0", "release/2.0"], "Remote", "origin", NONE, null);
    expect(shape(both)).toEqual(["release", "▾ release (2)", "  1.0", "  2.0"]);
    expect(both[0]).toMatchObject({ kind: "branch", full: "release", index: 0 });
    // Names that differ only in letter case are not merged.
    expect(shape(foldersOf(["Feature/a", "feature/b"], "Local", null, NONE, null))).toEqual(["Feature/a", "feature/b"]);
    const two = foldersOf(["Feature/a", "Feature/b", "feature/c", "feature/d"], "Local", null, new Set([key("feature")]), null);
    expect(shape(two)).toEqual(["▾ Feature (2)", "  a", "  b", "▸ feature (2)"]);
    // Every name is on exactly one line or inside one folded folder.
    const branches = two.filter((l) => l.kind === "branch").length;
    const hidden = two.reduce((n, l) => n + (l.kind === "folder" && !l.open ? l.count : 0), 0);
    expect(branches + hidden).toBe(4);
  });

  test("one_pass_for_many_names", () => {
    // 7,000 names in deep folders: each name is looked at once per level it sits in, so
    // the work is bounded by the number of name parts (a counter the function accepts).
    const names: string[] = [];
    for (let i = 0; i < 2000; i++) names.push(`team-${i % 20}/user-${i % 200}/topic-${String(i).padStart(4, "0")}`);
    for (let i = 0; i < 5000; i++) names.push(`deep/a${i % 5}/b${i % 25}/c${i % 125}/leaf-${String(i).padStart(4, "0")}`);
    names.sort();
    const parts = names.reduce((n, s) => n + s.split("/").length, 0);
    const work = { steps: 0 };
    const lines = foldersOf(names, "Local", null, NONE, null, work);
    expect(lines.filter((l) => l.kind === "branch")).toHaveLength(7000);
    expect(work.steps).toBeGreaterThan(0);
    expect(work.steps).toBeLessThanOrEqual(parts);
    // Folded at the top, nothing below is walked.
    const folded = new Set([key("deep"), ...Array.from({ length: 20 }, (_, i) => key(`team-${i}`))]);
    const few = { steps: 0 };
    expect(foldersOf(names, "Local", null, folded, null, few)).toHaveLength(21);
    expect(few.steps).toBe(7000);
  });
});
