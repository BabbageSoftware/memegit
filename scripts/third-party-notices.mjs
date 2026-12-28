#!/usr/bin/env node
/**
 * Writes `src-tauri/resources/THIRD-PARTY-NOTICES.txt`: the third-party packages whose code
 * ships in the app, each with its licence and the licence and notice files found in its
 * folder. The app bundle carries the file (`bundle.resources` in `src-tauri/tauri.conf.json`),
 * and it is committed, so a fresh clone builds with no generation step.
 *
 * Which packages:
 * - Rust: the packages reached from the app crate `GitPerseus` and the helper
 *   `perseus-askpass` in `cargo metadata`'s resolve graph, one graph per target
 *   (`--filter-platform aarch64-apple-darwin`, then `x86_64-apple-darwin`, then
 *   `x86_64-pc-windows-msvc`; the union of the three: one file for every system's
 *   bundle). An edge is followed when one of its `dep_kinds` is a normal dependency
 *   (`kind` null); an edge that is only `dev` or only `build` is not. A proc-macro crate is
 *   not listed and its own dependencies are not followed from it (it runs in the compiler
 *   and is not linked). The workspace's own crates are walked through but not listed; the
 *   vendored `weave-core` and `sem-core` are listed. The list is an upper bound: the
 *   resolve graph's features are those of the whole workspace, build-dependencies'
 *   included, so a crate can be listed that the app's build does not compile or the linker
 *   leaves out.
 * - npm: the packages reached from `package.json` `dependencies` through `dependencies` and
 *   the `peerDependencies` not marked optional, resolved as `package-lock.json` (lockfile v3)
 *   resolves them; an entry marked `"dev": true` is left out and not followed. Added to
 *   them, each on its own and not followed: the build tools whose own code lands in the
 *   bundle (`BUILD_TOOLS` below). Versions are the lockfile's; a `node_modules` copy of
 *   another version stops the run.
 *
 * Which files: the package's folder is walked (real folders only, never through a symbolic
 * link), leaving out `tests`, `test`, `benches`, `examples`, `fuzz`, `docs`, `doc`,
 * `target`, `.git`, `.github` and nested `node_modules` (code that does not ship, or other
 * packages). A file is taken when its name starts, case ignored, with LICENSE, LICENCE,
 * COPYING, NOTICE, UNLICENSE, COPYRIGHT, THIRD-PARTY / THIRD_PARTY or PATENTS and does not
 * end in a source file's extension (`copying.rs` is code); every file in a folder whose name
 * starts with one of the first six (`LICENSES/`, `LICENSE-THIRD-PARTY/`) is taken. A
 * `third_party/` folder holds code and is walked like any other. A symbolic link or anything else that is not a regular
 * file is never read (the entry says it was skipped). A crate's `license-file` is read only
 * when it lies inside the crate's folder and no link is on the way. A file over
 * `MAX_FILE_BYTES` stops the run. Manifest strings and file names are written with control
 * characters and line breaks made visible (`visible`).
 *
 * A text shipped by several packages (after line endings become LF and trailing whitespace at
 * the end is trimmed) is written once. A package that ships no such file gets, for each
 * licence its expression names, a text borrowed from: another version of itself or a package
 * of the same repository (whole); else the text most packages under that licence alone ship,
 * with its copyright lines left out, under a statement naming the manifest's authors. With no
 * text to borrow, the entry says so. The output has no date, no absolute path and no other
 * machine detail.
 *
 * Usage: node scripts/third-party-notices.mjs           writes the file (`npm run notices`)
 *        node scripts/third-party-notices.mjs --check   writes nothing; exit 1 when the
 *                                                       committed file differs from what
 *                                                       would be written, or is missing
 *        node scripts/third-party-notices.mjs --bundle  runs `vite build` into
 *                                                       target/notices-bundle and prints the
 *                                                       packages that own its code; exit 1
 *                                                       when one is not in the list
 * Exit status 2, with one line, whenever the list cannot be made (no `node_modules` or a copy
 * not at the locked version, `cargo metadata --offline --locked` failing, a registry source
 * folder missing, a file over the cap, any read error) or on an unknown argument; exit 1
 * only for a stale or missing file under `--check`. Runs `cargo metadata` once per target; reads only
 * local files.
 */
import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The file written, under the repository root. */
export const OUTPUT = "src-tauri/resources/THIRD-PARTY-NOTICES.txt";

/**
 * The largest licence file read: 1 MiB. The largest found in the tree on 2026-12-26 is
 * vite's `LICENSE.md`, 110,070 bytes; a file over this stops the run.
 */
export const MAX_FILE_BYTES = 1024 * 1024;

/** The Rust crates whose binaries the bundle holds: the walk starts from them. */
const RUST_ROOTS = ["perseus", "perseus-askpass"];

/** The targets the app is built for; the list is the union of their graphs. */
const TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc"];

/**
 * Packages from `devDependencies` (or brought by one) whose own code a production
 * `vite build` puts in `dist/`: Vite's module-preload helper and polyfill (virtual modules
 * `\0vite/…`), Rolldown's runtime helper (`\0rolldown/runtime.js`), and the CSS Tailwind
 * generates (its preflight and utilities, under a `/*! tailwindcss …` banner). These three
 * were every owner of bundled code outside the npm walk on 2026-12-26. Re-verify with
 * `node scripts/third-party-notices.mjs --bundle`, which builds the interface, reads the
 * owner of every module and every stylesheet banner, and names any owner not listed.
 * Each is found the way node finds it from the package in `via` (rolldown from vite's
 * folder, tailwindcss from @tailwindcss/vite's), listed on its own, and not followed.
 * rolldown's `THIRD-PARTY-LICENSE` (its own dependencies, none of them in the bundle) is
 * taken by the file rule like any other.
 */
export const BUILD_TOOLS = {
  rolldown: { via: ["vite"], why: "its runtime helper is in the bundled JavaScript" },
  tailwindcss: { via: ["@tailwindcss/vite"], why: "the CSS it generates (its preflight and utilities) is in the bundled stylesheet" },
  vite: { via: [], why: "its module-preload helper and polyfill are in the bundled JavaScript" },
};

/** Folders not walked for licence files, by name (case ignored): code that does not ship, or other packages. */
export const SKIPPED_FOLDERS = new Set(["tests", "test", "benches", "examples", "fuzz", "docs", "doc", "target", ".git", ".github", "node_modules"]);

/** Extensions of source and data files: a name with one of them is code, not a licence file (`copying.rs`). */
const CODE_EXTENSIONS = /\.(rs|c|h|cc|cpp|cxx|hh|hpp|s|asm|inc|go|py|pyi|java|js|mjs|cjs|jsx|ts|mts|cts|tsx|json|toml|ya?ml|sh|pl|pm|rb|lua|cmake|map|css|wasm|bin)$/i;

/** Whether a file name is a licence or notice file. */
export function isLicenceFileName(name) {
  return /^(licen[cs]e|copying|notice|unlicense|copyright|third[-_]party|patents)/i.test(name) && !CODE_EXTENSIONS.test(name);
}

/**
 * Whether a folder name is a folder of licence texts (`LICENSES/`, `LICENSE-THIRD-PARTY/`),
 * every file in which is taken. A `third_party/` folder holds code, not texts: it is walked
 * like any other.
 */
export function isLicenceFolderName(name) {
  return /^(licen[cs]e|copying|notice|unlicense|copyright)/i.test(name);
}

/**
 * `text` with every control character, line or paragraph separator and bidirectional
 * control written as `\u{<hex>}`, so a manifest string or a file name stays on its line and
 * reads as it is.
 */
export function visible(text) {
  return String(text).replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u2028\u2029\u202a-\u202e\u2066-\u2069]/g, (c) => `\\u{${c.codePointAt(0).toString(16)}}`);
}

/** Compares two versions: runs of digits as numbers, the rest as text. */
export function compareVersions(a, b) {
  const pa = a.split(/(\d+)/);
  const pb = b.split(/(\d+)/);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const x = pa[i] ?? "";
    const y = pb[i] ?? "";
    if (x === y) continue;
    if (i % 2 === 1 && x !== "" && y !== "") {
      const d = Number(x) - Number(y);
      if (d !== 0) return d < 0 ? -1 : 1;
    }
    return x < y ? -1 : 1;
  }
  return 0;
}

/** The list's order: by name, then version, then ecosystem (names and ecosystems by UTF-16 code unit, no locale). */
export function comparePackages(a, b) {
  if (a.name !== b.name) return a.name < b.name ? -1 : 1;
  const v = compareVersions(a.version, b.version);
  if (v !== 0) return v;
  return a.ecosystem < b.ecosystem ? -1 : a.ecosystem > b.ecosystem ? 1 : 0;
}

/** Whether a `cargo metadata` package is a proc-macro crate. */
function isProcMacro(pkg) {
  return pkg.targets.some((t) => t.kind.includes("proc-macro"));
}

/**
 * The Rust packages that ship, from one `cargo metadata` output per target: the union of
 * the packages each graph reaches from `roots` through normal edges, never entering a
 * proc-macro crate. Workspace members are walked through and left out. Returns the
 * metadata package objects, one per package id, in no particular order.
 */
export function rustPackages(metas, roots = RUST_ROOTS) {
  const found = new Map();
  for (const meta of metas) {
    const packages = new Map(meta.packages.map((p) => [p.id, p]));
    const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
    const members = new Set(meta.workspace_members);
    const start = meta.packages.filter((p) => members.has(p.id) && roots.includes(p.name)).map((p) => p.id);
    const seen = new Set(start);
    const queue = [...start];
    while (queue.length) {
      const node = nodes.get(queue.shift());
      for (const dep of node?.deps ?? []) {
        if (!dep.dep_kinds.some((k) => k.kind === null)) continue;
        const pkg = packages.get(dep.pkg);
        if (!pkg || isProcMacro(pkg) || seen.has(dep.pkg)) continue;
        seen.add(dep.pkg);
        queue.push(dep.pkg);
      }
    }
    for (const id of seen) if (!members.has(id)) found.set(id, packages.get(id));
  }
  return [...found.values()];
}

/**
 * Where node resolves `name` from the lockfile entry at `from` ("" for the root): the
 * nearest `node_modules/<name>` up the chain of nested folders, or null.
 */
function locate(packages, from, name) {
  let base = from;
  for (;;) {
    const candidate = `${base ? `${base}/` : ""}node_modules/${name}`;
    if (packages[candidate]) return candidate;
    if (base === "") return null;
    const cut = base.lastIndexOf("/node_modules/");
    base = cut < 0 ? "" : base.slice(0, cut);
  }
}

/**
 * The npm packages that ship: the lockfile paths (`node_modules/...`) reached from the
 * root's `dependencies` through each entry's `dependencies` and non-optional
 * `peerDependencies`, leaving out (and not following) entries marked `dev`. Sorted.
 */
export function npmPackages(lock) {
  const packages = lock.packages ?? {};
  const seen = new Set();
  const queue = [""];
  while (queue.length) {
    const from = queue.shift();
    const entry = packages[from] ?? {};
    const optional = entry.peerDependenciesMeta ?? {};
    const names = [
      ...Object.keys(entry.dependencies ?? {}),
      ...Object.keys(entry.peerDependencies ?? {}).filter((n) => !optional[n]?.optional),
    ];
    for (const name of names) {
      const path = locate(packages, from, name);
      if (path === null || seen.has(path) || packages[path].dev) continue;
      seen.add(path);
      queue.push(path);
    }
  }
  return [...seen].sort();
}

/**
 * The lockfile paths of the `BUILD_TOOLS`, each found from the package its `via` names (in
 * turn, from the root). Sorted. A tool the lockfile does not hold stops the run.
 */
export function buildToolPaths(lock) {
  const packages = lock.packages ?? {};
  const paths = [];
  for (const [name, tool] of Object.entries(BUILD_TOOLS)) {
    let from = "";
    for (const step of [...tool.via, name]) {
      const found = locate(packages, from, step);
      if (found === null) throw new CannotGenerate(`package-lock.json has no ${step} (needed to find the build tool ${name}); run \`npm ci\` first`);
      from = found;
    }
    paths.push(from);
  }
  return paths.sort();
}

/** A licence file's text as compared and written: LF line endings, no trailing whitespace at its end. */
export function normalise(text) {
  return text.replace(/\r\n?/g, "\n").replace(/\s+$/, "");
}

/**
 * The SPDX licence identifiers an expression names (operators, parentheses and `WITH`
 * exceptions left out; the old `MIT/Apache-2.0` form read as `OR`).
 */
export function licenceIds(expression) {
  const tokens = expression.replace(/[()/]/g, " ").split(/\s+/).filter(Boolean);
  const ids = [];
  for (let i = 0; i < tokens.length; i++) {
    if (/^(OR|AND)$/i.test(tokens[i])) continue;
    if (/^WITH$/i.test(tokens[i])) {
      i++;
      continue;
    }
    if (!ids.includes(tokens[i])) ids.push(tokens[i]);
  }
  return ids;
}

/**
 * Whether a line of a licence text names a copyright holder: it starts with "©", with "(c)"
 * and a digit, or with "Copyright" / "COPYRIGHT" not followed by a word of the terms
 * ("notice", "license", "and", "holder", ...: a line of the terms wrapped there), and it
 * is not a template placeholder such as Apache's `Copyright [yyyy] [name of copyright owner]`.
 */
function isHolderLine(line) {
  if (/\[yyyy\]|\[year\]|\[name of copyright owner\]|\[fullname\]|<year>|<copyright holders?>|\{yyyy\}/i.test(line)) return false;
  if (/^\s*©/.test(line) || /^\s*\(c\)\s*\d/i.test(line)) return true;
  const m = /^\s*(?:Copyright|COPYRIGHT)\b\s*(\S*)/.exec(line);
  return m !== null && !/^(notices?|licen[cs]es?|and|holders?|owners?|laws?|protection|statement|permission)\b/i.test(m[1]);
}

/**
 * A licence text with its holder lines (`isHolderLine`) taken out, and every line that is
 * only "All rights reserved". Blank lines left in a run are made one. Returns the text,
 * normalised, and the lines taken out, trimmed.
 */
export function stripHolderLines(text) {
  const removed = [];
  const kept = [];
  for (const line of normalise(text).split("\n")) {
    if (isHolderLine(line) || /^\s*all rights reserved\.?\s*$/i.test(line)) removed.push(line.trim());
    else kept.push(line);
  }
  if (!removed.length) return { text: normalise(text), removed };
  return { text: kept.join("\n").replace(/\n{3,}/g, "\n\n").replace(/^\n+/, "").trimEnd(), removed };
}

/** A repository address reduced for comparison (no `git+`, scheme made https, no `.git` or trailing slash, lower case), or null. */
function repositoryKey(address) {
  if (!address) return null;
  return address
    .trim()
    .toLowerCase()
    .replace(/^git\+/, "")
    .replace(/^(git|http):\/\//, "https://")
    .replace(/\/+$/, "")
    .replace(/\.git$/, "");
}

/**
 * The root-level file of `pkg` that holds the text of licence `id`: its only root file when
 * its expression is `id` alone, else the one root file whose name carries the licence's
 * short name (`LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-BOOST`); null when there is none or
 * more than one.
 */
function fileFor(pkg, id) {
  const root = pkg.files.filter((f) => !f.name.includes("/"));
  if (pkg.licence === id && root.length === 1) return root[0];
  const short = id === "BSL-1.0" ? "(BSL|BOOST)" : id.split(/[-.]/)[0].replace(/[^A-Za-z0-9]/g, "");
  if (!short) return null;
  const re = new RegExp(`(^|[-_.])${short}([-_.]|$)`, "i");
  const named = root.filter((f) => re.test(f.name));
  return named.length === 1 ? named[0] : null;
}

/**
 * Builds the file's text from the packages, sorted here. Each package is
 * `{ ecosystem, name, version, licence, authors: string[], repository, sources: string[],
 * notes: string[], files: [{ name, text, lossy }] }`, `licence` being the manifest's
 * expression or null and `repository` its address or null. Returns `{ text, texts, missing }`:
 * the file, the number of distinct texts, and the packages (`name version`) left with no
 * text at all.
 */
export function render(list) {
  const pkgs = [...list].sort(comparePackages);
  const texts = [];
  const byText = new Map();
  const textOf = (body, user) => {
    let t = byText.get(body);
    if (!t) {
      t = { n: texts.length + 1, body, users: [] };
      texts.push(t);
      byText.set(body, t);
    }
    t.users.push(user);
    return t.n;
  };
  const labelOf = (p) => `${visible(p.name)} ${visible(p.version)}`;

  // The same project's text for a licence: the first other package (in the list's order) of
  // the same name, or of the same repository, that has a file for it.
  const sameProject = (p, id) => {
    const key = repositoryKey(p.repository);
    for (const q of pkgs) {
      if (q === p) continue;
      const same = q.name === p.name ? "another version of the same package" : key && repositoryKey(q.repository) === key ? "published from the same repository" : null;
      if (!same) continue;
      const file = fileFor(q, id);
      if (file) return { from: q, file, same };
    }
    return null;
  };

  // The text each licence id would borrow from another project: among packages whose
  // expression is that id alone and that ship exactly one file, the text most of them give
  // once holder lines are out (the first such package's on a tie).
  const donors = new Map();
  const donorFor = (id) => {
    if (donors.has(id)) return donors.get(id);
    const counts = new Map();
    for (const p of pkgs) {
      if (p.licence !== id || p.files.length !== 1) continue;
      const stripped = stripHolderLines(p.files[0].text);
      const c = counts.get(stripped.text) ?? { count: 0, from: p, removed: stripped.removed };
      c.count++;
      counts.set(stripped.text, c);
    }
    let best = null;
    for (const [body, c] of counts) if (!best || c.count > best.count) best = { body, ...c };
    donors.set(id, best);
    return best;
  };

  const entries = [];
  const missing = [];
  for (const p of pkgs) {
    const label = labelOf(p);
    const lines = [`${label} (${p.ecosystem})`, `  Licence: ${p.licence === null ? "none declared" : visible(p.licence)}`];
    for (const s of p.sources) lines.push(`  Source: ${visible(s)}`);
    for (const note of p.notes) lines.push(`  ${visible(note)}`);
    if (p.licence && licenceIds(p.licence).includes("MPL-2.0")) {
      lines.push("  MPL-2.0: the Source Code Form of this package is at the source addresses above.");
    }
    if (p.files.length) {
      for (const f of p.files) {
        const n = textOf(normalise(f.text), `${label} (${visible(f.name)})`);
        lines.push(`  File: ${visible(f.name)}, text ${n}${f.lossy ? " (not valid UTF-8; bytes that are not were replaced with U+FFFD)" : ""}`);
      }
    } else {
      const authors = p.authors.length ? `Its manifest names these authors: ${p.authors.map(visible).join(", ")}.` : "Its manifest names no authors.";
      lines.push(`  The package ships no licence file. Its manifest declares ${p.licence === null ? "no licence" : visible(p.licence)}. ${authors}`);
      let none = true;
      for (const id of p.licence ? licenceIds(p.licence) : []) {
        const own = sameProject(p, id);
        if (own) {
          none = false;
          const from = labelOf(own.from);
          const n = textOf(normalise(own.file.text), `${label} (the ${visible(id)} text of ${from}, the same project)`);
          lines.push(`  ${visible(id)}: text ${n}, the licence text of ${from} (${visible(own.file.name)}), ${own.same}, taken whole.`);
          continue;
        }
        const d = donorFor(id);
        if (!d) continue;
        none = false;
        const from = `${labelOf(d.from)} (${visible(d.from.files[0].name)})`;
        if (d.removed.length) {
          const n = textOf(d.body, `${label} (the standard ${visible(id)} terms, borrowed)`);
          lines.push(`  ${visible(id)}: text ${n}, the standard text of ${visible(id)}, taken from the file of ${from} with that package's copyright line left out.`);
        } else {
          const n = textOf(d.body, `${label} (the standard ${visible(id)} text, borrowed)`);
          lines.push(`  ${visible(id)}: text ${n}, the standard text of ${visible(id)}, taken whole from the file of ${from}, which names no copyright holder.`);
        }
      }
      if (none) {
        lines.push("  No licence text shipped by the package, and none for its licence elsewhere in this list.");
        missing.push(label);
      }
    }
    entries.push(lines.join("\n"));
  }

  const rust = pkgs.filter((p) => p.ecosystem === "crate").length;
  const npm = pkgs.length - rust;
  const header = [
    "GitPerseus: third-party notices",
    "",
    "GitPerseus itself is released under the MIT licence (see LICENSE, next to this file in the",
    "app bundle). This file lists the third-party packages whose code ships in the app, with",
    "each package's licence as its manifest declares it, where its source is, and every",
    "licence and notice file found in the package's folder (the rule is below). Where a",
    "package offers a choice of licences, every such text it ships is here.",
    "",
    "How the list is made: scripts/third-party-notices.mjs in GitPerseus's repository writes",
    "it (`npm run notices`). Rust crates: those the app (perseus) and its helper",
    "(perseus-askpass) reach through normal dependencies in cargo's resolve graph for",
    "aarch64-apple-darwin, x86_64-apple-darwin and x86_64-pc-windows-msvc (one file for",
    "every system's bundle), proc-macro crates and build-only and dev-only dependencies",
    "left out. That graph's features are those of the whole workspace, so the Rust list",
    "is an upper bound: it can name a crate that the app's build does not compile, that the",
    "linker leaves out, or that only another system's build uses. npm packages: those",
    "package.json's dependencies reach in package-lock.json through dependencies and",
    "non-optional peer dependencies, development entries left out, plus the build tools",
    "whose own code the interface bundle holds (vite, rolldown, tailwindcss).",
    "",
    "Files: each package's folder is walked, leaving out the folders tests, test, benches,",
    "examples, fuzz, docs, doc, target, .git, .github and nested node_modules. A file is",
    "taken when its name starts with LICENSE, LICENCE, COPYING, NOTICE, UNLICENSE, COPYRIGHT,",
    "THIRD-PARTY, THIRD_PARTY or PATENTS (case ignored) and it is not a source file, and so",
    "is every file in a folder named LICENSE..., LICENCE..., COPYING..., NOTICE...,",
    "UNLICENSE... or COPYRIGHT...; each is named by its path in the package. Symbolic links",
    "are not read.",
    "A licence text shipped by several packages is written once, under the list of the",
    "packages it applies to. For a package that ships no licence file, the entry says so and",
    "gives the text of each licence its manifest declares: from another version of the same",
    "package or a package of the same repository, whole; otherwise the standard text as",
    "another package ships it, with that package's copyright line left out.",
    "",
    `Packages: ${pkgs.length} (${rust} Rust crates, ${npm} npm packages). Distinct licence texts: ${texts.length}.`,
  ];

  const cols = [["name", "version", "licence", "ecosystem"], ...pkgs.map((p) => [visible(p.name), visible(p.version), p.licence === null ? "none declared" : visible(p.licence), p.ecosystem])];
  // A column is as wide as its widest cell of up to 40 characters; a longer cell (one long
  // licence expression) runs over and pushes the rest of its row along.
  const widths = [0, 1, 2].map((i) => Math.max(...cols.map((r) => (r[i].length <= 40 ? r[i].length : 0))));
  const row = (r) => r.map((c, i) => (i < 3 ? c.padEnd(widths[i]) : c)).join("  ").trimEnd();
  const table = [row(cols[0]), widths.map((w) => "-".repeat(w)).concat("-".repeat(9)).join("  "), ...cols.slice(1).map(row)];

  const bodies = texts.map((t) => [`=== Text ${t.n} ===`, "Applies to:", ...t.users.map((u) => `  ${u}`), "", t.body].join("\n"));

  const text = [
    header.join("\n"),
    ["SUMMARY", "", ...table].join("\n"),
    ["PACKAGES", "", entries.join("\n\n")].join("\n"),
    ["LICENCE TEXTS", "", bodies.join("\n\n")].join("\n"),
  ].join("\n\n\n") + "\n";
  return { text, texts: texts.length, missing };
}

/**
 * What `--check` makes of the committed file (its bytes, or null when absent) against the
 * text that would be written: `{ code, line }`, code 0 when they match, else 1.
 */
export function checkResult(committed, generated) {
  if (committed !== null && Buffer.compare(committed, Buffer.from(generated, "utf8")) === 0) {
    return { code: 0, line: `third-party-notices: ${OUTPUT} is current` };
  }
  return {
    code: 1,
    line: `third-party-notices: ${OUTPUT} is ${committed === null ? "missing" : "out of date"}; run \`npm run notices\` and commit it`,
  };
}

/** Thrown when the list cannot be made; its message says why, and what to run first when that helps. */
export class CannotGenerate extends Error {}

/** A file's bytes as text: UTF-8, with U+FFFD for bytes that are not (and `lossy` set). */
function decode(name, bytes) {
  try {
    return { name, text: new TextDecoder("utf-8", { fatal: true }).decode(bytes), lossy: false };
  } catch {
    return { name, text: new TextDecoder("utf-8").decode(bytes), lossy: true };
  }
}

/** Reads a regular file of known size, or stops the run when it is over `maxBytes`. */
function readCapped(full, name, size, maxBytes) {
  if (size > maxBytes) throw new CannotGenerate(`${visible(name)} is ${size} bytes, over the cap of ${maxBytes} bytes`);
  return decode(name, readFileSync(full));
}

/**
 * The licence and notice files under `dir` (see the header's rule), as
 * `{ files: [{ name, text, lossy }], skipped: string[] }`, names being paths under `dir`
 * with `/`. Entries are read in sorted order, depth first, each checked with `lstat`: a
 * symbolic link is never followed or read, and one with a licence name (or inside a licence
 * folder) is reported in `skipped`, as is a non-regular file of such a name.
 */
export function licenceFiles(dir, maxBytes = MAX_FILE_BYTES) {
  const files = [];
  const skipped = [];
  const walk = (rel, inLicenceFolder) => {
    for (const name of readdirSync(rel ? join(dir, rel) : dir).sort()) {
      const path = rel ? `${rel}/${name}` : name;
      const full = join(dir, path);
      const st = lstatSync(full);
      if (st.isSymbolicLink()) {
        if (inLicenceFolder || isLicenceFileName(name) || isLicenceFolderName(name)) skipped.push(`${path}: skipped, a symbolic link`);
      } else if (st.isDirectory()) {
        if (!SKIPPED_FOLDERS.has(name.toLowerCase())) walk(path, inLicenceFolder || isLicenceFolderName(name));
      } else if (inLicenceFolder || isLicenceFileName(name)) {
        if (st.isFile()) files.push(readCapped(full, path, st.size, maxBytes));
        else skipped.push(`${path}: skipped, not a regular file`);
      }
    }
  };
  walk("", false);
  return { files, skipped };
}

/**
 * The file a crate's `license-file` names, as `{ file }`, or `{ note }` saying why it was not
 * read: it resolves outside `dir`, a symbolic link is on its way, it is not a regular file,
 * or it does not exist. Over `maxBytes` it stops the run.
 */
export function licenceFileNamed(dir, rel, maxBytes = MAX_FILE_BYTES) {
  const say = (why) => ({ note: `The manifest's license-file (${visible(rel)}) ${why}` });
  const inside = relative(dir, resolve(dir, rel));
  if (inside === "" || inside === ".." || inside.startsWith(`..${sep}`) || isAbsolute(inside)) return say("points outside the package and was not read.");
  const parts = inside.split(sep);
  let full = dir;
  for (let i = 0; i < parts.length; i++) {
    full = join(full, parts[i]);
    let st;
    try {
      st = lstatSync(full);
    } catch {
      return say("names a file that does not exist.");
    }
    if (st.isSymbolicLink()) return say("is a symbolic link or passes through one, and was not read.");
    const last = i === parts.length - 1;
    if (!last && !st.isDirectory()) return say("names a file that does not exist.");
    if (last && !st.isFile()) return say("is not a regular file, and was not read.");
    if (last) return { file: readCapped(full, parts.join("/"), st.size, maxBytes) };
  }
  return say("names a file that does not exist.");
}

/** The npm package that owns a bundled module id (a path, or a build tool's virtual module), or null for the app's own. */
export function ownerOfModule(id) {
  const clean = id.replace(/^\0/, "").split("?")[0];
  const at = clean.lastIndexOf("node_modules/");
  if (at >= 0) {
    const m = /^((?:@[^/]+\/)?[^/]+)/.exec(clean.slice(at + "node_modules/".length));
    return m ? m[1] : null;
  }
  const virtual = /^(vite|rolldown)\//.exec(clean);
  return virtual ? virtual[1] : null;
}

/** The tools a stylesheet's `/*! <name> v<version>` banners name. */
export function bannerOwners(css) {
  return [...css.matchAll(/\/\*! ([@\w./-]+) v\d/g)].map((m) => m[1]);
}

/** `cargo metadata --offline --locked` for one target, parsed. */
function cargoMetadata(root, target) {
  const r = spawnSync("cargo", ["metadata", "--offline", "--locked", "--format-version", "1", "--filter-platform", target], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  if (r.status !== 0) {
    const why = (r.stderr ?? "").split("\n").find((l) => l.startsWith("error")) ?? (r.error ? String(r.error.message) : "no error line");
    throw new CannotGenerate(`\`cargo metadata --offline --locked\` failed for ${target} (${why}); if a registry source is missing, run \`cargo fetch\` first`);
  }
  return JSON.parse(r.stdout);
}

/** Runs `read`, adding `label` to the message of a run-stopping error. */
function about(label, read) {
  try {
    return read();
  } catch (e) {
    if (e instanceof CannotGenerate) throw new CannotGenerate(`${label}: ${e.message}`);
    throw e;
  }
}

/** The Rust entries, as `render` takes them. */
function rustEntries(root, cargo) {
  const metas = TARGETS.map((t) => cargo(root, t));
  return rustPackages(metas).map((p) => {
    const label = `${visible(p.name)} ${visible(p.version)}`;
    const dir = dirname(p.manifest_path);
    if (!existsSync(dir)) throw new CannotGenerate(`the source folder of ${label} is missing; run \`cargo fetch\` first`);
    const sources = [];
    const notes = [];
    const { files, skipped } = about(label, () => licenceFiles(dir));
    if (p.source === null) {
      const rel = relative(root, dir);
      if (rel === "" || rel === ".." || rel.startsWith(`..${sep}`) || isAbsolute(rel)) {
        throw new CannotGenerate(`the path dependency ${label} is outside the repository`);
      }
      sources.push(`${rel.split(sep).join("/")}/ in GitPerseus's repository (a modified copy; see vendor/README.md there)`);
      if (p.repository) notes.push(`Upstream: ${p.repository}`);
    } else if (p.repository) {
      sources.push(p.repository);
    }
    sources.push(`https://crates.io/crates/${p.name}/${p.version}`);
    for (const s of skipped) notes.push(`File ${s}.`);
    if (!p.license && p.license_file) {
      notes.push(`The manifest gives no licence expression, only license-file = "${p.license_file}".`);
      const named = about(label, () => licenceFileNamed(dir, p.license_file));
      if (named.note) notes.push(named.note);
      else if (!files.some((f) => f.name === named.file.name)) files.push(named.file);
    }
    return {
      ecosystem: "crate",
      name: p.name,
      version: p.version,
      licence: p.license ?? null,
      authors: p.authors ?? [],
      repository: p.repository ?? null,
      sources,
      notes,
      files,
    };
  });
}

/** A manifest's `repository` field as an address, or null. */
function repositoryOf(repo) {
  if (!repo) return null;
  return typeof repo === "string" ? repo : (repo.url ?? null);
}

/** An npm manifest's `author` as a list of names. */
function authorsOf(author) {
  if (!author) return [];
  const name = typeof author === "string" ? author : author.name;
  return name ? [name] : [];
}

/** The npm entries, as `render` takes them. */
function npmEntries(root) {
  if (!existsSync(join(root, "node_modules"))) throw new CannotGenerate("node_modules is missing; run `npm ci` first");
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  const paths = npmPackages(lock);
  const tools = buildToolPaths(lock).filter((p) => !paths.includes(p));
  return [...paths, ...tools].map((path) => {
    const dir = join(root, path);
    if (!existsSync(join(dir, "package.json"))) throw new CannotGenerate(`${path} is missing; run \`npm ci\` first`);
    const manifest = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    const locked = lock.packages[path].version;
    if (manifest.version !== locked) {
      throw new CannotGenerate(`${path} is ${visible(manifest.version)} but package-lock.json says ${visible(locked)}; run \`npm ci\` first`);
    }
    const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
    const declared = manifest.license ?? manifest.licenses;
    const licence = declared === undefined ? null : typeof declared === "string" ? declared : JSON.stringify(declared);
    const repository = repositoryOf(manifest.repository);
    const sources = [...(repository ? [repository] : []), `https://www.npmjs.com/package/${name}/v/${locked}`];
    const notes = tools.includes(path) ? [`Listed as a build tool whose code ships: ${BUILD_TOOLS[name].why}.`] : [];
    const { files, skipped } = about(`${name} ${locked}`, () => licenceFiles(dir));
    for (const s of skipped) notes.push(`File ${s}.`);
    return { ecosystem: "npm", name, version: locked, licence, authors: authorsOf(manifest.author), repository, sources, notes, files };
  });
}

/**
 * `--bundle`: builds the interface into `target/notices-bundle` with a plugin that records
 * every module, then prints each package owning a module or naming itself in a stylesheet
 * banner, marked `listed` or `NOT LISTED` against the npm walk and `BUILD_TOOLS`. Returns 1
 * when one is not listed.
 */
async function bundle(root, out) {
  const { build } = await import("vite");
  const ids = new Set();
  const outDir = join(root, "target", "notices-bundle");
  await build({
    root,
    configFile: join(root, "vite.config.ts"),
    logLevel: "warn",
    build: { outDir, emptyOutDir: true },
    plugins: [
      {
        name: "notices-modules",
        load(id) {
          ids.add(id);
          return null;
        },
        transform(_code, id) {
          ids.add(id);
          return null;
        },
        generateBundle(_options, output) {
          for (const chunk of Object.values(output)) if (chunk.type === "chunk") for (const id of Object.keys(chunk.modules)) ids.add(id);
        },
      },
    ],
  });
  const owners = new Set([...ids].map(ownerOfModule).filter(Boolean));
  for (const f of readdirSync(join(outDir, "assets"))) {
    if (f.endsWith(".css")) for (const o of bannerOwners(readFileSync(join(outDir, "assets", f), "utf8"))) owners.add(o);
  }
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  const name = (p) => p.slice(p.lastIndexOf("node_modules/") + "node_modules/".length);
  const listed = new Set([...npmPackages(lock).map(name), ...Object.keys(BUILD_TOOLS)]);
  let missing = 0;
  for (const o of [...owners].sort()) {
    const ok = listed.has(o);
    if (!ok) missing++;
    out(`${ok ? "listed    " : "NOT LISTED"}  ${o}`);
  }
  out(`third-party-notices: ${owners.size} packages own code in the bundle; ${missing} not listed`);
  return missing ? 1 : 0;
}

/**
 * Runs the script: writes the file, or with `--check` compares it, or with `--bundle` reads
 * the bundle's owners. `io` replaces, for tests, the repository root (`root`), the metadata
 * reader (`cargo(root, target)`) and the output lines (`out`, `err`). Returns the exit status
 * (a promise of it for `--bundle`).
 */
export function main(argv, io = {}) {
  const root = io.root ?? join(dirname(fileURLToPath(import.meta.url)), "..");
  const cargo = io.cargo ?? cargoMetadata;
  const out = io.out ?? ((l) => console.log(l));
  const err = io.err ?? ((l) => console.error(l));
  const known = ["--check", "--bundle"];
  const unknown = argv.filter((a) => !known.includes(a));
  if (unknown.length || argv.length > 1) {
    err(`third-party-notices: unknown argument ${visible(unknown[0] ?? argv.join(" "))}; usage: node scripts/third-party-notices.mjs [--check | --bundle]`);
    return 2;
  }
  const cannot = (e) => {
    err(`third-party-notices: cannot make the list: ${visible(e instanceof Error ? e.message : String(e))}`);
    return 2;
  };
  if (argv[0] === "--bundle") return bundle(root, out).catch(cannot);
  try {
    const result = render([...rustEntries(root, cargo), ...npmEntries(root)]);
    const file = join(root, OUTPUT);
    if (argv[0] === "--check") {
      const r = checkResult(existsSync(file) ? readFileSync(file) : null, result.text);
      for (const m of result.missing) err(`third-party-notices: ${m} ships no licence text and none is borrowed`);
      out(r.line);
      return r.code;
    }
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, result.text);
    for (const m of result.missing) err(`third-party-notices: ${m} ships no licence text and none is borrowed`);
    out(`third-party-notices: wrote ${OUTPUT} (${Buffer.byteLength(result.text)} bytes, ${result.texts} distinct texts)`);
    return 0;
  } catch (e) {
    return cannot(e);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  Promise.resolve(main(process.argv.slice(2))).then((code) => {
    process.exitCode = code;
  });
}
