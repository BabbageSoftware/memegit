/**
 * Tests for `scripts/check-comments.mjs`, the check that every declaration the comment rule
 * names has a comment. Each test writes small source files under a temporary `src/`, runs
 * the script on that folder as plain node would, and reads its lines and its exit status.
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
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

/** The result of one run of the script. */
type Run = { status: number | null; lines: string[]; stderr: string };

/**
 * Runs the script on `root` (or, with `root` null, on the repository the script sits in):
 * its exit status and its output lines. `skip` replaces the script's list of files not yet
 * documented (whose paths belong to the repository, not to the test's trees).
 */
function run(root: string | null, skip: string[] = [], file = script): Run {
  const env = { ...process.env, CHECK_COMMENTS_SKIP: JSON.stringify(skip) };
  const r = spawnSync(process.execPath, root === null ? [file] : [file, root], { encoding: "utf8", env });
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
  // The generated bindings are skipped whole; a .d.ts file is checked like any other, and
  // so is a folder named like a generated one.
  "src/ipc/bindings.ts": "export function generated(): void {}\n",
  "src/env.d.ts": "declare const flag: boolean;\n",
  "src/features/target/gen.ts": H + "export const inTarget = 1;\n",
  // Comments that say nothing: directives, empty comments and dividers.
  "src/directives.ts":
    "/* eslint-disable */\n" +
    'import { x } from "./x";\n\n' +
    "// eslint-disable-next-line no-console\nexport const a = x;\n" +
    "// @ts-expect-error\nconst b: number = \"b\";\n" +
    "//\nconst c = 1;\n" +
    "/* */\nconst d = 1;\n" +
    "/** */\nconst e = 1;\n" +
    "// -----\nconst f = 1;\n" +
    "/** For g. */\n// eslint-disable-next-line no-console\nconst g = 1;\n" +
    "/// <reference types=\"node\" />\nconst h = 1;\n",
  // A directive before a header is not the header; the header after it is.
  "src/directiveFirst.test.ts": "// @vitest-environment jsdom\n/** The header. */\nimport { x } from \"./x\";\n",
  "src/directiveOnly.test.ts": "// @vitest-environment jsdom\nimport { x } from \"./x\";\n",
  // A default export of an expression is a declaration; of a name, it is not.
  "src/defaults.tsx": H + "export default () => <div />;\n",
  "src/defaultDocumented.tsx": H + "/** The view. */\nexport default () => <div />;\n",
  "src/defaultName.ts": H + "/** For n. */\nconst n = 1;\nexport default n;\n",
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
  expect(report.lines.at(-1)).toMatch(/^check-comments: \d+ findings? in \d+ files? read$/);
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

test("the generated bindings are skipped; .d.ts files and folders named target are checked", () => {
  expect(of("src/ipc/bindings.ts")).toEqual([]);
  expect(of("src/env.d.ts")).toEqual(["src/env.d.ts:1: file header has no comment", "src/env.d.ts:1: const flag has no comment"]);
  expect(of("src/features/target/gen.ts")).toEqual(["src/features/target/gen.ts:3: const inTarget has no comment"]);
});

test("directives, empty comments and dividers are not comments, as a header or a declaration's", () => {
  expect(of("src/directives.ts")).toEqual([
    "src/directives.ts:1: file header has no comment",
    "src/directives.ts:5: const a has no comment",
    "src/directives.ts:7: const b has no comment",
    "src/directives.ts:9: const c has no comment",
    "src/directives.ts:11: const d has no comment",
    "src/directives.ts:13: const e has no comment",
    "src/directives.ts:15: const f has no comment",
    "src/directives.ts:20: const h has no comment",
  ]);
  expect(of("src/directiveFirst.test.ts")).toEqual([]);
  expect(of("src/directiveOnly.test.ts")).toEqual(["src/directiveOnly.test.ts:1: file header has no comment"]);
});

test("export default of an expression needs a comment; of a name declared above, it does not", () => {
  expect(of("src/defaults.tsx")).toEqual(["src/defaults.tsx:3: export default has no comment"]);
  expect(of("src/defaultDocumented.tsx")).toEqual([]);
  expect(of("src/defaultName.ts")).toEqual([]);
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
  expect(findings.length).toBe(32);
  expect(report.lines.at(-1)).toBe(`check-comments: 32 findings in ${Object.keys(cases).length - 1} files read`);
  expect(report.stderr).toBe("");
  expect(report.status).toBe(1);
});

test(
  "a tree where everything has its comment exits 0 and says so",
  () => {
    const r = run(tree({ "src/ok.ts": "/** The file. */\n\n/** For a. */\nexport const a = 1;\n" }));
    expect(r.lines).toEqual(["check-comments: 0 findings in 1 file read"]);
    expect(r.status).toBe(0);
  },
  TIMEOUT_MS,
);

test(
  "one finding is counted in the singular",
  () => {
    const r = run(tree({ "src/one.ts": "/** The file. */\n\nexport const a = 1;\n" }));
    expect(r.lines).toEqual(["src/one.ts:3: const a has no comment", "check-comments: 1 finding in 1 file read"]);
    expect(r.status).toBe(1);
  },
  TIMEOUT_MS,
);

test(
  "the list of files not yet documented hides their findings, and an entry that is gone or done is reported",
  () => {
    const root = tree({
      "src/todo.ts": "export const later = 1;\n",
      "src/done.ts": H + "/** For d. */\nexport const d = 1;\n",
    });
    const r = run(root, ["src/todo.ts", "src/done.ts", "src/gone.ts"]);
    expect(r.lines).toEqual([
      "src/done.ts: listed as not yet documented, but it has no finding",
      "src/gone.ts: listed as not yet documented, but it does not exist",
      "check-comments: 2 findings in 2 files read",
    ]);
    expect(r.status).toBe(1);
    const clean = run(root, ["src/todo.ts"]);
    expect(clean.lines).toEqual(["check-comments: 0 findings in 2 files read"]);
    expect(clean.status).toBe(0);
  },
  TIMEOUT_MS,
);

test(
  "a file that does not parse is reported as such and fails the check",
  () => {
    const r = run(
      tree({
        "src/broken.ts": H + "/** For a. */\nexport const a = `open;\n",
        "src/broken.tsx": H + "/** For V. */\nexport function V() {\n  return <div>;\n}\n",
      }),
    );
    expect(r.lines).toEqual(["src/broken.ts: does not parse", "src/broken.tsx: does not parse", "check-comments: 2 findings in 2 files read"]);
    expect(r.status).toBe(1);
  },
  TIMEOUT_MS,
);

test(
  "a root with no source file, or no src folder, fails with a message",
  () => {
    const empty = run(tree({ "src/notes.md": "no source here\n" }));
    expect(empty.lines).toEqual([expect.stringMatching(/^check-comments: no \.ts or \.tsx file under .+src$/)]);
    expect(empty.status).toBe(1);
    const none = run(tree({ "README.md": "no src\n" }));
    expect(none.lines).toEqual([expect.stringMatching(/^check-comments: no \.ts or \.tsx file under .+src$/)]);
    expect(none.status).toBe(1);
  },
  TIMEOUT_MS,
);

test(
  "with no root given, it checks the checkout it sits in, even under a path with a space",
  () => {
    const root = tree({ "src/ok.ts": "/** The file. */\n\n/** For a. */\nexport const a = 1;\n" });
    const spaced = join(root, "a checkout");
    mkdirSync(join(spaced, "scripts"), { recursive: true });
    copyFileSync(script, join(spaced, "scripts", "check-comments.mjs"));
    // A junction on Windows, where a symbolic link needs a privilege; the type is ignored elsewhere.
    symlinkSync(join(import.meta.dirname, "..", "node_modules"), join(spaced, "node_modules"), "junction");
    mkdirSync(join(spaced, "src"));
    writeFileSync(join(spaced, "src", "ok.ts"), "/** The file. */\n\n/** For a. */\nexport const a = 1;\n");
    const r = run(null, [], join(spaced, "scripts", "check-comments.mjs"));
    expect(r.stderr).toBe("");
    expect(r.lines).toEqual(["check-comments: 0 findings in 1 file read"]);
    expect(r.status).toBe(0);
  },
  TIMEOUT_MS,
);
