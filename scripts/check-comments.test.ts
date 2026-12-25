/**
 * Tests for `scripts/check-comments.mjs`, the check that every declaration the comment rule
 * names has a comment. Each test writes small source files under a temporary `src/`, runs
 * the script on that folder as plain node would, and reads its lines and its exit status.
 */
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";

const script = join(import.meta.dirname, "check-comments.mjs");
// Each run starts node and the TypeScript parser: more than vitest's 5 s default when the
// rest of the suite runs beside it.
const TIMEOUT_MS = 30_000;
const roots: string[] = [];

/** Writes `files` (path under the root: text) under a new temporary root and returns it. */
function tree(files: Record<string, string>): string {
  const root = mkdtempSync(join(tmpdir(), "memegit-comments-"));
  roots.push(root);
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return root;
}

/** Runs the script on `root`: its exit status and its output lines. */
function run(root: string): { status: number | null; lines: string[]; stderr: string } {
  const r = spawnSync(process.execPath, [script, root], { encoding: "utf8" });
  return { status: r.status, lines: r.stdout.split("\n").filter(Boolean), stderr: r.stderr };
}

const H = "/** A file header. */\n\n";

// One tree for the cases that read the report: every file below is checked in one run.
const cases: Record<string, string> = {
  // Each kind of top-level declaration, without a comment.
  "src/bare.ts":
    H +
    "export function f(): void {}\n" +
    "class C {}\n" +
    "const k = 1;\n" +
    "type T = string;\n" +
    "interface I { a: string }\n" +
    "enum E { A }\n" +
    "export default function () {}\n" +
    "export { C, k };\n" +
    "export type { T, I };\n" +
    "export { E };\n",
  // The same kinds, each with a comment of either form.
  "src/documented.ts":
    H +
    "/** For f. */\nexport function f(): void {}\n" +
    "// For C.\nclass C {}\n" +
    "/* For k. */\nconst k = 1;\n" +
    "/** For T. */\ntype T = string;\n" +
    "// For I.\ninterface I { a: string }\n" +
    "/** For E. */\nenum E { A }\n" +
    "export { C, k };\nexport type { T, I };\nexport { E };\n",
  // A comment with a blank line before the declaration is not its comment.
  "src/blank.ts": H + "/** Floating. */\n\nexport const far = 1;\n",
  // `let` and `var` are not constants; statements that declare nothing are not checked.
  "src/notDeclarations.ts": H + "let state = 0;\nvar old = 1;\nstate += old;\n",
  // Members of exported interfaces, type literals and classes; a member that shares its
  // line with code before it is covered by the declaration's comment.
  "src/members.ts":
    H +
    "/** An exported interface. */\n" +
    "export interface Shape {\n  /** Documented. */\n  ok: string;\n  bare: number;\n  method(): void;\n}\n" +
    "/** An exported object type. */\n" +
    "export type Props = {\n  /** Documented. */\n  ok: string;\n  plain: boolean;\n  /** Documented. */\n  nested: {\n    /** Documented. */\n    deep: string;\n    deeper: number;\n  };\n};\n" +
    "/** A union of one-line literals: their fields are described here. */\n" +
    "export type Kind = { kind: \"a\"; x: number } | { kind: \"b\" };\n" +
    "/** An exported class. */\n" +
    "export class Store {\n  /** Documented. */\n  count = 0;\n  size = 1;\n  constructor() {}\n  read(): number {\n    return this.count;\n  }\n}\n" +
    "/** Not exported: its members need no comment. */\n" +
    "interface Inner {\n  free: string;\n}\n" +
    "/** Not exported. */\n" +
    "type Local = {\n  free: string;\n};\n" +
    "/** Exported by a list. */\n" +
    "interface Listed {\n  listed: string;\n}\n" +
    "export type { Listed };\n",
  // A file with no header; its first declaration's own comment is not taken as one when a
  // blank line or an import comes first.
  "src/noHeader.ts": 'import { x } from "./x";\n\n/** For y. */\nexport const y = x;\n',
  // A file without imports whose one comment opens the file and documents its declaration.
  "src/single.ts": "/** The file and its one function. */\nexport function only(): void {}\n",
  // `//` lines count as a header.
  "src/lineHeader.ts": "// A header in line comments,\n// two lines long.\n\n/** For z. */\nexport const z = 1;\n",
  // Test files and helpers under src/test: only the header is checked.
  "src/thing.test.ts": "const bare = 1;\nexport function helper(): void {}\n",
  "src/thing.test.tsx": H + "const bare = 1;\nexport function helper(): void {}\n",
  "src/test/helper.ts": H + "export function helper(): void {}\n",
  // Generated and declaration files are skipped whole.
  "src/ipc/bindings.ts": "export function generated(): void {}\n",
  "src/env.d.ts": "declare const flag: boolean;\n",
  // A component in a .tsx file.
  "src/View.tsx": H + "export function View() {\n  return <div />;\n}\n",
};

let report: ReturnType<typeof run>;

beforeAll(() => {
  report = run(tree(cases));
}, TIMEOUT_MS);

afterAll(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

/** The report's findings for one file; fails when the run did not end with its count. */
const of = (path: string) => {
  expect(report.lines.at(-1)).toMatch(/^check-comments: \d+ declarations? without a comment$/);
  return report.lines.filter((l) => l.startsWith(`${path}:`));
};

test("each kind of top-level declaration without a comment is reported, by line, kind and name", () => {
  expect(of("src/bare.ts")).toEqual([
    "src/bare.ts:3: function f has no comment",
    "src/bare.ts:4: class C has no comment",
    "src/bare.ts:5: const k has no comment",
    "src/bare.ts:6: type T has no comment",
    "src/bare.ts:7: interface I has no comment",
    "src/bare.ts:8: enum E has no comment",
    "src/bare.ts:9: function default has no comment",
  ]);
});

test("a declaration with a comment of any form is not reported", () => {
  expect(of("src/documented.ts")).toEqual([]);
});

test("a comment with a blank line before the declaration does not count", () => {
  expect(of("src/blank.ts")).toEqual(["src/blank.ts:5: const far has no comment"]);
});

test("let, var and statements that declare nothing are not checked", () => {
  expect(of("src/notDeclarations.ts")).toEqual([]);
});

test("members of exported interfaces, object types and classes on lines of their own need a comment", () => {
  expect(of("src/members.ts")).toEqual([
    "src/members.ts:7: field Shape.bare has no comment",
    "src/members.ts:8: method Shape.method has no comment",
    "src/members.ts:14: field Props.plain has no comment",
    "src/members.ts:19: field Props.nested.deeper has no comment",
    "src/members.ts:28: field Store.size has no comment",
    "src/members.ts:29: constructor Store.constructor has no comment",
    "src/members.ts:30: method Store.read has no comment",
    "src/members.ts:44: field Listed.listed has no comment",
  ]);
});

test("a file that does not open with a comment is reported", () => {
  expect(of("src/noHeader.ts")).toEqual(["src/noHeader.ts:1: file header has no comment"]);
});

test("one comment may open the file and document its first declaration; // lines are a header", () => {
  expect(of("src/single.ts")).toEqual([]);
  expect(of("src/lineHeader.ts")).toEqual([]);
});

test("test files and src/test are checked for their header only", () => {
  expect(of("src/thing.test.ts")).toEqual(["src/thing.test.ts:1: file header has no comment"]);
  expect(of("src/thing.test.tsx")).toEqual([]);
  expect(of("src/test/helper.ts")).toEqual([]);
});

test("the generated bindings and .d.ts files are skipped", () => {
  expect(of("src/ipc/bindings.ts")).toEqual([]);
  expect(of("src/env.d.ts")).toEqual([]);
});

test("a .tsx component without a comment is reported", () => {
  expect(of("src/View.tsx")).toEqual(["src/View.tsx:3: function View has no comment"]);
});

test("the findings are sorted, followed by their count, and the exit status is 1", () => {
  const findings = report.lines.slice(0, -1);
  const byPlace = (l: string) => {
    const [path, line] = l.split(":");
    return [path, Number(line)] as const;
  };
  const sorted = [...findings].sort((a, b) => {
    const [pa, la] = byPlace(a);
    const [pb, lb] = byPlace(b);
    return pa < pb ? -1 : pa > pb ? 1 : la - lb;
  });
  expect(findings).toEqual(sorted);
  expect(findings.length).toBe(19);
  expect(report.lines.at(-1)).toBe("check-comments: 19 declarations without a comment");
  expect(report.stderr).toBe("");
  expect(report.status).toBe(1);
});

test(
  "a tree where everything has its comment exits 0 and says so",
  () => {
    const r = run(tree({ "src/ok.ts": "/** The file. */\n\n/** For a. */\nexport const a = 1;\n" }));
    expect(r.lines).toEqual(["check-comments: 0 declarations without a comment"]);
    expect(r.status).toBe(0);
  },
  TIMEOUT_MS,
);

test(
  "one finding is counted in the singular",
  () => {
    const r = run(tree({ "src/one.ts": "/** The file. */\n\nexport const a = 1;\n" }));
    expect(r.lines).toEqual(["src/one.ts:3: const a has no comment", "check-comments: 1 declaration without a comment"]);
    expect(r.status).toBe(1);
  },
  TIMEOUT_MS,
);
