#!/usr/bin/env node
/**
 * The interface's comment check: every `.ts` / `.tsx` file under `src/` opens with a comment,
 * and every declaration the comment rule names has one of its own. The rule: every
 * top-level function, class, `const`, type alias, interface and enum, exported or not; every
 * member of an exported interface, object type (nested ones included) or class that starts
 * a line of its own (a member sharing its line with code before it cannot take a comment
 * without re-wrapping code, so the declaration's comment describes it); every
 * `export default` of an expression. A comment counts when it ends on the declaration's line
 * or the line before (a blank line in between detaches it) and says something: a tool
 * directive, an empty comment or a divider of punctuation is not one. Test files and
 * `src/test/` are checked for their header only; the generated `src/ipc/bindings.ts` is
 * skipped. A file that does not parse fails the check.
 *
 * Parses each file with the TypeScript package's parser (one parser process for the run)
 * and reads no types, so the whole of `src/` takes well under a second.
 *
 * Usage: node scripts/check-comments.mjs [root]   checks <root>/src (default: this
 * repository). Prints one line per finding, sorted (`path:line: <kind> <name> has no
 * comment`, `path: does not parse`, or a stale entry of the list below), then their count
 * and the number of files read; exit status 1 when there is a finding or no file to read,
 * else 0. CHECK_COMMENTS_SKIP, a JSON array of paths, replaces the list below (for tests).
 */
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { NodeFlags, SyntaxKind } from "typescript/ast";
import { getLeadingCommentRanges } from "typescript/ast/scanner";
import { API } from "typescript/sync";

// Files the comment pass has not reached yet, as paths under the root. Each entry is
// removed when its file is documented: an entry whose file has no finding left, or does not
// exist, is itself a finding.
const notYetDocumented = [
  "src/features/changes/ChangesPanel.tsx",
  "src/features/conflicts/ConflictBanner.tsx",
  "src/features/conflicts/ConflictEditor.tsx",
  "src/features/conflicts/ConflictWorkbench.tsx",
  "src/features/conflicts/MergeToolButton.tsx",
  "src/features/conflicts/blocks.test.ts",
  "src/features/conflicts/blocks.ts",
  "src/features/conflicts/conflictView.ts",
  "src/features/conflicts/conflicts.test.tsx",
  "src/features/conflicts/drafts.ts",
  "src/features/conflicts/finish.ts",
  "src/features/conflicts/labels.ts",
  "src/features/layout/Workspace.tsx",
  "src/features/layout/WorkspaceDialogs.tsx",
  "src/features/layout/gatedWrite.ts",
  "src/features/settings/GeneralSection.tsx",
  "src/App.test.tsx",
  "src/features/layout/Workspace.test.tsx",
  "src/features/settings/settings.test.tsx",
];

/** The one generated file under `src/` (written from the Rust types): never checked. */
const GENERATED = "src/ipc/bindings.ts";

/**
 * Whether a comment's text says nothing: once its markers are taken off it holds no letter
 * (empty, or a divider such as `// -----`), or it is a tool directive.
 */
function empty(comment) {
  const body = comment
    .replace(/^\/\*+|\*+\/$/g, "")
    .replace(/^\/\/+/, "")
    .replace(/^[ \t]*\*+/gm, "")
    .trim();
  if (!/\p{L}/u.test(body)) return true;
  return /^(<reference\b|eslint\b|eslint-|@ts-|prettier-ignore|istanbul\b|[vc]8\s+ignore|@vitest-environment|@jest-environment|@jsx|jshint|global\s|#region|#endregion)/.test(body);
}

/** Whether `path` is a test file or a test helper: checked for its header only. */
function isTest(path) {
  return /\.test\.tsx?$/.test(path) || path.startsWith("src/test/");
}

/** Every `.ts` / `.tsx` file under `dir`, as paths under `root`, `/`-separated. */
function sources(root, dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "node_modules") out.push(...sources(root, full));
    } else if (/\.tsx?$/.test(entry.name)) {
      out.push(relative(root, full).split(sep).join("/"));
    }
  }
  return out;
}

/** The findings for one file: `{ line, text }` each, `text` being `<kind> <name> has no comment`. */
function check(path, text, sourceFile) {
  const found = [];
  const lineOf = (pos) => sourceFile.getLineAndCharacterOfPosition(pos).line + 1;
  const report = (node, kind, name) => found.push({ line: lineOf(node.getStart()), text: `${kind} ${name} has no comment` });

  const says = (r) => !empty(text.slice(r.pos, r.end));
  // The header: the file opens with comments, and one of them says something.
  if (!(getLeadingCommentRanges(text, 0) ?? []).some(says)) found.push({ line: 1, text: "file header has no comment" });
  if (isTest(path)) return found;

  /** How many line breaks lie between `from` and `to`. */
  const breaks = (from, to) => (text.slice(from, to).match(/\n/g) ?? []).length;
  /**
   * Whether `node` has a comment: one that says something, in the run of comments that ends
   * on its line or the line before, with no blank line inside the run.
   */
  const hasComment = (node) => {
    const ranges = getLeadingCommentRanges(text, node.pos) ?? [];
    let next = node.getStart();
    for (let i = ranges.length - 1; i >= 0; i--) {
      if (breaks(ranges[i].end, next) > 1) return false;
      if (says(ranges[i])) return true;
      next = ranges[i].pos;
    }
    return false;
  };
  /** Whether `node` starts a line: only spaces before it on its line. */
  const ownLine = (node) => {
    const start = node.getStart();
    return /^[ \t]*$/.test(text.slice(text.lastIndexOf("\n", start - 1) + 1, start));
  };
  const nameOf = (name) => (name ? text.slice(name.getStart(), name.end) : "default");

  // Names exported by a list (`export { a, b as c }`, `export default a`), not by a keyword.
  const listed = new Set();
  for (const s of sourceFile.statements) {
    if (s.kind === SyntaxKind.ExportDeclaration && !s.moduleSpecifier && s.exportClause?.kind === SyntaxKind.NamedExports) {
      for (const e of s.exportClause.elements) listed.add(nameOf(e.propertyName ?? e.name));
    } else if (s.kind === SyntaxKind.ExportAssignment && s.expression.kind === SyntaxKind.Identifier) {
      listed.add(nameOf(s.expression));
    }
  }
  const exported = (s) =>
    (s.modifiers ?? []).some((m) => m.kind === SyntaxKind.ExportKeyword) || (s.name && listed.has(nameOf(s.name)));

  const MEMBER_KINDS = {
    [SyntaxKind.PropertySignature]: "field",
    [SyntaxKind.PropertyDeclaration]: "field",
    [SyntaxKind.MethodSignature]: "method",
    [SyntaxKind.MethodDeclaration]: "method",
    [SyntaxKind.Constructor]: "constructor",
    [SyntaxKind.GetAccessor]: "accessor",
    [SyntaxKind.SetAccessor]: "accessor",
    [SyntaxKind.IndexSignature]: "index",
    [SyntaxKind.CallSignature]: "call",
    [SyntaxKind.ConstructSignature]: "construct",
    [SyntaxKind.ClassStaticBlockDeclaration]: "static",
  };
  /** The name a member is reported by. */
  const memberName = (m) =>
    m.kind === SyntaxKind.Constructor ? "constructor" : m.name ? nameOf(m.name) : `[${MEMBER_KINDS[m.kind]}]`;
  /** Reports each member of `members` that starts a line of its own and has no comment. */
  const members = (owner, list) => {
    for (const m of list) {
      const kind = MEMBER_KINDS[m.kind];
      if (kind && ownLine(m) && !hasComment(m)) report(m, kind, `${owner}.${memberName(m)}`);
    }
  };
  /** Checks the members of every object type inside `node`, named under `owner`. */
  const literals = (node, owner) => {
    node.forEachChild((child) => {
      if (child.kind === SyntaxKind.TypeLiteral) {
        members(owner, child.members);
        for (const m of child.members) literals(m, `${owner}.${memberName(m)}`);
      } else {
        literals(child, owner);
      }
    });
  };

  for (const s of sourceFile.statements) {
    switch (s.kind) {
      case SyntaxKind.FunctionDeclaration:
        if (!hasComment(s)) report(s, "function", nameOf(s.name));
        break;
      case SyntaxKind.ClassDeclaration:
        if (!hasComment(s)) report(s, "class", nameOf(s.name));
        if (exported(s)) {
          members(nameOf(s.name), s.members);
          for (const m of s.members) if (m.type) literals(m.type, `${nameOf(s.name)}.${memberName(m)}`);
        }
        break;
      case SyntaxKind.VariableStatement:
        if ((s.declarationList.flags & NodeFlags.Const) !== 0 && !hasComment(s)) {
          report(s, "const", s.declarationList.declarations.map((d) => nameOf(d.name)).join(", "));
        }
        break;
      case SyntaxKind.TypeAliasDeclaration:
        if (!hasComment(s)) report(s, "type", nameOf(s.name));
        if (exported(s)) literals(s, nameOf(s.name));
        break;
      case SyntaxKind.InterfaceDeclaration:
        if (!hasComment(s)) report(s, "interface", nameOf(s.name));
        if (exported(s)) {
          members(nameOf(s.name), s.members);
          for (const m of s.members) literals(m, `${nameOf(s.name)}.${memberName(m)}`);
        }
        break;
      case SyntaxKind.EnumDeclaration:
        if (!hasComment(s)) report(s, "enum", nameOf(s.name));
        break;
      case SyntaxKind.ExportAssignment:
        if (s.expression.kind !== SyntaxKind.Identifier && !hasComment(s)) report(s, "export", "default");
        break;
    }
  }
  return found;
}

/**
 * Whether the parser marked a node under `node` as holding a syntax error (the flag it sets
 * with each of its diagnostics; the remote API serves no parse diagnostics of its own).
 */
function hasParseError(node) {
  if ((node.flags & NodeFlags.ThisNodeHasError) !== 0) return true;
  return node.forEachChild(hasParseError) === true;
}

/**
 * Runs the check on `<root>/src` with `skipList` as the files not yet documented; returns
 * the sorted finding lines and the number of files read, or null when there is no file.
 */
function run(root, skipList) {
  let paths;
  try {
    paths = sources(root, join(root, "src"))
      .filter((p) => p !== GENERATED)
      .sort();
  } catch {
    return null;
  }
  if (!paths.length) return null;
  const skip = new Set(skipList);
  const lines = [];
  const api = new API();
  try {
    for (const path of paths) {
      const text = readFileSync(join(root, path), "utf8");
      let found;
      const retained = api.createSourceFile(join(root, path), text);
      try {
        // A syntax error leaves a partial tree, so such a file is reported whole and its
        // tree is not read.
        found = hasParseError(retained.sourceFile) ? [{ line: 0, text: "does not parse" }] : check(path, text, retained.sourceFile);
      } finally {
        retained.dispose();
      }
      if (!skip.has(path)) for (const f of found) lines.push({ path, ...f });
      else if (!found.length) lines.push({ path, line: 0, text: "listed as not yet documented, but it has no finding" });
    }
  } finally {
    api[Symbol.dispose]();
  }
  const read = new Set(paths);
  for (const path of skip) {
    if (!read.has(path)) lines.push({ path, line: 0, text: "listed as not yet documented, but it does not exist" });
  }
  lines.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : a.line - b.line));
  return { lines: lines.map((f) => (f.line ? `${f.path}:${f.line}: ${f.text}` : `${f.path}: ${f.text}`)), read: paths.length };
}

const root = process.argv[2] ?? join(dirname(fileURLToPath(import.meta.url)), "..");
const skipList = process.env.CHECK_COMMENTS_SKIP ? JSON.parse(process.env.CHECK_COMMENTS_SKIP) : notYetDocumented;
const result = run(root, skipList);
if (result === null) {
  console.log(`check-comments: no .ts or .tsx file under ${join(root, "src")}`);
  process.exitCode = 1;
} else {
  const n = result.lines.length;
  for (const line of result.lines) console.log(line);
  console.log(`check-comments: ${n} ${n === 1 ? "finding" : "findings"} in ${result.read} ${result.read === 1 ? "file" : "files"} read`);
  process.exitCode = n === 0 ? 0 : 1;
}
