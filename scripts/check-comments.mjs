#!/usr/bin/env node
/**
 * The interface's comment check: every `.ts` / `.tsx` file under `src/` opens with a comment,
 * and every declaration the comment rule names has one of its own. The rule: every
 * top-level function, class, `const`, type alias, interface and enum, exported or not; every
 * member of an exported interface, object type (nested ones included) or class that starts
 * a line of its own (a member sharing its line with code before it cannot take a comment
 * without re-wrapping code, so the declaration's comment describes it). A comment counts
 * when it ends on the declaration's line or the line before; a blank line in between
 * detaches it. Test files and `src/test/` are checked for their header only; the generated
 * `src/ipc/bindings.ts` and `.d.ts` files are skipped.
 *
 * Parses each file with the TypeScript package's parser (one parser process for the run)
 * and reads no types, so the whole of `src/` takes well under a second.
 *
 * Usage: node scripts/check-comments.mjs [root]   checks <root>/src (default: this
 * repository). Prints `path:line: <kind> <name> has no comment` per finding, sorted, then
 * their count; exit status 1 when there is one, else 0.
 */
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { NodeFlags, SyntaxKind } from "typescript/ast";
import { getLeadingCommentRanges } from "typescript/ast/scanner";
import { API } from "typescript/sync";

// Files the comment pass has not reached yet, as paths under the root. Each entry is
// removed when its file is documented; the check then holds that file too.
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

/** Generated folders: none of their files is checked. */
const GENERATED_DIRS = new Set(["vendor", "dist", "target", "gen"]);

/** Whether `path` (under the root, `/`-separated) is skipped whole: generated, or declarations only. */
function skipped(path) {
  if (path === "src/ipc/bindings.ts" || path.endsWith(".d.ts")) return true;
  return path.split("/").some((part) => GENERATED_DIRS.has(part));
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

  // The header: the file's first token is a comment.
  if (!(getLeadingCommentRanges(text, 0) ?? []).length) found.push({ line: 1, text: "file header has no comment" });
  if (isTest(path)) return found;

  /** Whether the last comment before `node` ends on its line or the line before. */
  const hasComment = (node) => {
    const ranges = getLeadingCommentRanges(text, node.pos) ?? [];
    if (!ranges.length) return false;
    const gap = text.slice(ranges[ranges.length - 1].end, node.getStart());
    return (gap.match(/\n/g) ?? []).length <= 1;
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
    }
  }
  return found;
}

/** Runs the check on `<root>/src`; returns the sorted finding lines. */
function run(root) {
  const skip = new Set(notYetDocumented);
  const paths = sources(root, join(root, "src"))
    .filter((p) => !skipped(p) && !skip.has(p))
    .sort();
  const api = new API();
  const lines = [];
  try {
    for (const path of paths) {
      const text = readFileSync(join(root, path), "utf8");
      const retained = api.createSourceFile(join(root, path), text);
      try {
        for (const f of check(path, text, retained.sourceFile)) lines.push({ path, ...f });
      } finally {
        retained.dispose();
      }
    }
  } finally {
    api[Symbol.dispose]();
  }
  lines.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : a.line - b.line));
  return lines.map((f) => `${f.path}:${f.line}: ${f.text}`);
}

const root = process.argv[2] ?? join(dirname(new URL(import.meta.url).pathname), "..");
const findings = run(root);
for (const line of findings) console.log(line);
console.log(`check-comments: ${findings.length} ${findings.length === 1 ? "declaration" : "declarations"} without a comment`);
process.exitCode = findings.length === 0 ? 0 : 1;
