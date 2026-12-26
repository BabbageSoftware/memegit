#!/usr/bin/env node
/**
 * Writes `src-tauri/resources/THIRD-PARTY-NOTICES.txt`, the list of every third-party
 * package whose code ships in the app, with each package's licence and every licence and
 * notice file it ships. The app bundle carries the file (`bundle.resources` in
 * `src-tauri/tauri.conf.json`), and it is committed, so a fresh clone builds with no
 * generation step.
 *
 * What counts as shipped:
 * - Rust: the packages reached from the app crate `memegit` and the helper
 *   `memegit-askpass` in `cargo metadata`'s resolve graph, one graph per target
 *   (`--filter-platform aarch64-apple-darwin`, then `x86_64-apple-darwin`; the union of
 *   the two). An edge is followed when one of its `dep_kinds` is a normal dependency
 *   (`kind` null); an edge that is only `dev` or only `build` is not. A proc-macro crate is
 *   not listed and its own dependencies are not followed from it (it runs in the compiler
 *   and is not linked). The workspace's own crates are walked through but not listed; the
 *   vendored `weave-core` and `sem-core` are listed. The resolve graph's features are
 *   those of the whole workspace, build-dependencies' included, so a crate an optional
 *   feature brings can be listed when the app's own build does not compile it (`quote`,
 *   through `tauri-utils`): the list errs on the side of more.
 * - npm: the packages reached from `package.json` `dependencies` through `dependencies` and
 *   the `peerDependencies` not marked optional, resolved as `package-lock.json` (lockfile v3)
 *   resolves them; an entry marked `"dev": true` is left out and not followed. Added to
 *   them, each on its own and not followed: the build tools whose own code lands in the
 *   bundle (`BUILD_TOOLS` below).
 *
 * For each package: name, version, its licence as its manifest declares it, where its
 * source is, and every file at its root whose name starts (case ignored) with LICENSE,
 * LICENCE, COPYING, NOTICE, UNLICENSE or COPYRIGHT (a directory of that name: every file in
 * it). A text shipped byte for byte by several packages (after line endings become LF and
 * trailing whitespace at the end is trimmed) is written once. A package that ships no such
 * file gets, for each licence its expression names, the text another package of the list
 * ships for that licence alone, said to be borrowed and from where; with no such text the
 * entry says so. The output has no date, no absolute path and no other machine detail.
 *
 * Usage: node scripts/third-party-notices.mjs           writes the file (`npm run notices`)
 *        node scripts/third-party-notices.mjs --check   writes nothing; exit 1 when the
 *                                                       committed file differs from what
 *                                                       would be written
 * Exit status 2 when the list cannot be made (no `node_modules`, `cargo metadata` failing,
 * a registry source folder missing), with one line naming what to run first, or on an
 * unknown argument. Runs
 * `cargo metadata --offline` twice; reads only local files.
 */
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The file written, under the repository root. */
export const OUTPUT = "src-tauri/resources/THIRD-PARTY-NOTICES.txt";

/** The Rust crates whose binaries the bundle holds: the walk starts from them. */
const RUST_ROOTS = ["memegit", "memegit-askpass"];

/** The targets the app is built for; the list is the union of their graphs. */
const TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin"];

/**
 * Packages from `devDependencies` (or brought by one) whose own code a production
 * `vite build` puts in `dist/`, as found by listing the modules of a build: Vite's
 * module-preload helper and polyfill, Rolldown's runtime helper, and the CSS Tailwind
 * generates (its preflight and utilities, under a Tailwind banner). Each is listed on its
 * own; its dependencies are not followed.
 */
export const BUILD_TOOLS = {
  rolldown: "its runtime helper is in the bundled JavaScript",
  tailwindcss: "the CSS it generates (its preflight and utilities) is in the bundled stylesheet",
  vite: "its module-preload helper and polyfill are in the bundled JavaScript",
};

/** Whether a file or directory name at a package's root is a licence or notice file. */
export function isLicenceFileName(name) {
  return /^(licen[cs]e|copying|notice|unlicense|copyright)/i.test(name);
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
 * Builds the file's text from the packages, sorted here. Each package is
 * `{ ecosystem, name, version, licence, sources: string[], notes: string[],
 * files: [{ name, text, lossy }] }`, `licence` being the manifest's expression or null.
 * Returns `{ text, texts, missing }`: the file, the number of distinct texts, and the
 * packages (`name version`) left with no text at all.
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

  // The text each licence id would borrow: among packages whose expression is that id alone
  // and that ship exactly one file, the text most of them ship (the first such package's on
  // a tie).
  const donors = new Map();
  const donorFor = (id) => {
    if (donors.has(id)) return donors.get(id);
    const counts = new Map();
    for (const p of pkgs) {
      if (p.licence !== id || p.files.length !== 1) continue;
      const body = normalise(p.files[0].text);
      const c = counts.get(body) ?? { count: 0, from: p };
      c.count++;
      counts.set(body, c);
    }
    let best = null;
    for (const [body, c] of counts) if (!best || c.count > best.count) best = { body, ...c };
    donors.set(id, best);
    return best;
  };

  const entries = [];
  const missing = [];
  for (const p of pkgs) {
    const label = `${p.name} ${p.version}`;
    const lines = [`${label} (${p.ecosystem})`, `  Licence: ${p.licence ?? "none declared"}`];
    for (const s of p.sources) lines.push(`  Source: ${s}`);
    for (const note of p.notes) lines.push(`  ${note}`);
    if (p.licence && licenceIds(p.licence).includes("MPL-2.0")) {
      lines.push("  MPL-2.0: the Source Code Form of this package is at the source addresses above.");
    }
    if (p.files.length) {
      for (const f of p.files) {
        const n = textOf(normalise(f.text), `${label} (${f.name})`);
        lines.push(`  File: ${f.name}, text ${n}${f.lossy ? " (not valid UTF-8; bytes that are not were replaced with U+FFFD)" : ""}`);
      }
    } else {
      lines.push("  The package ships no licence file.");
      let none = true;
      for (const id of p.licence ? licenceIds(p.licence) : []) {
        const d = donorFor(id);
        if (!d) continue;
        none = false;
        const from = `${d.from.name} ${d.from.version} (${d.from.files[0].name})`;
        const n = textOf(d.body, `${label} (the standard ${id} text, borrowed)`);
        lines.push(`  ${id}: text ${n}, the licence's standard text, taken from the file of ${from}; any copyright line in it is that package's, not this one's.`);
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
    "memegit: third-party notices",
    "",
    "memegit itself is released under the MIT licence (see LICENSE, next to this file in the",
    "app bundle). This file lists every third-party package whose code ships in the app, with",
    "each package's licence as its manifest declares it, where its source is, and every",
    "licence and notice file the package ships. Where a package offers a choice of licences,",
    "every text it ships is here.",
    "",
    "How the list is made: scripts/third-party-notices.mjs in memegit's repository writes",
    "it (`npm run notices`). Rust crates: those the app (memegit) and its helper",
    "(memegit-askpass) reach through normal dependencies in cargo's resolve graph for",
    "aarch64-apple-darwin and x86_64-apple-darwin, proc-macro crates and build-only and",
    "dev-only dependencies left out. npm packages: those package.json's dependencies reach in",
    "package-lock.json through dependencies and non-optional peer dependencies, development",
    "entries left out, plus the build tools whose own code the interface bundle holds.",
    "A licence text shipped by several packages is written once, under the list of the",
    "packages it applies to.",
    "",
    `Packages: ${pkgs.length} (${rust} Rust crates, ${npm} npm packages). Distinct licence texts: ${texts.length}.`,
  ];

  const cols = [["name", "version", "licence", "ecosystem"], ...pkgs.map((p) => [p.name, p.version, p.licence ?? "none declared", p.ecosystem])];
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

/** Thrown when the list cannot be made; its message names what to run first. */
class CannotGenerate extends Error {}

/** Every licence or notice file at `dir`'s root (a directory of such a name: every file in it), sorted, decoded. */
function licenceFiles(dir) {
  const out = [];
  const read = (rel) => {
    const bytes = readFileSync(join(dir, rel));
    let text;
    let lossy = false;
    try {
      text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    } catch {
      text = new TextDecoder("utf-8").decode(bytes);
      lossy = true;
    }
    out.push({ name: rel, text, lossy });
  };
  for (const name of readdirSync(dir).sort()) {
    if (!isLicenceFileName(name)) continue;
    const st = statSync(join(dir, name));
    if (st.isFile()) read(name);
    else if (st.isDirectory()) {
      for (const inner of readdirSync(join(dir, name)).sort()) if (statSync(join(dir, name, inner)).isFile()) read(`${name}/${inner}`);
    }
  }
  return out;
}

/** `cargo metadata` for one target, parsed. */
function cargoMetadata(root, target) {
  const r = spawnSync("cargo", ["metadata", "--offline", "--format-version", "1", "--filter-platform", target], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  if (r.status !== 0) {
    const why = (r.stderr ?? "").split("\n").find((l) => l.startsWith("error")) ?? (r.error ? String(r.error.message) : "no error line");
    throw new CannotGenerate(`\`cargo metadata --offline\` failed for ${target} (${why}); if a registry source is missing, run \`cargo fetch\` first`);
  }
  return JSON.parse(r.stdout);
}

/** The Rust entries, as `render` takes them. */
function rustEntries(root) {
  const metas = TARGETS.map((t) => cargoMetadata(root, t));
  return rustPackages(metas).map((p) => {
    const dir = dirname(p.manifest_path);
    if (!existsSync(dir)) throw new CannotGenerate(`the source folder of ${p.name} ${p.version} is missing; run \`cargo fetch\` first`);
    const sources = [];
    const notes = [];
    let files = licenceFiles(dir);
    if (p.source === null) {
      const rel = dir.slice(root.length + 1).split("\\").join("/");
      sources.push(`${rel}/ in memegit's repository (a modified copy; see vendor/README.md there)`);
      if (p.repository) notes.push(`Upstream: ${p.repository}`);
    } else if (p.repository) {
      sources.push(p.repository);
    }
    sources.push(`https://crates.io/crates/${p.name}/${p.version}`);
    if (!p.license && p.license_file) {
      notes.push(`The manifest gives no licence expression, only license-file = "${p.license_file}".`);
      if (!files.some((f) => f.name === p.license_file)) {
        files = [...files, ...licenceFilesNamed(dir, p.license_file)];
      }
    }
    return { ecosystem: "crate", name: p.name, version: p.version, licence: p.license ?? null, sources, notes, files };
  });
}

/** The file a crate's `license-file` names, decoded, as a one-element list. */
function licenceFilesNamed(dir, rel) {
  const bytes = readFileSync(join(dir, rel));
  const text = new TextDecoder("utf-8").decode(bytes);
  let lossy = false;
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    lossy = true;
  }
  return [{ name: rel, text, lossy }];
}

/** A manifest's `repository` field as an address, or null. */
function repositoryOf(repo) {
  if (!repo) return null;
  return typeof repo === "string" ? repo : (repo.url ?? null);
}

/** The npm entries, as `render` takes them. */
function npmEntries(root) {
  if (!existsSync(join(root, "node_modules"))) throw new CannotGenerate("node_modules is missing; run `npm ci` first");
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  const paths = npmPackages(lock);
  const extra = Object.keys(BUILD_TOOLS).map((name) => `node_modules/${name}`);
  return [...paths, ...extra.filter((p) => !paths.includes(p))].map((path) => {
    const dir = join(root, path);
    if (!existsSync(join(dir, "package.json"))) throw new CannotGenerate(`${path} is missing; run \`npm ci\` first`);
    const manifest = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    const declared = manifest.license ?? manifest.licenses;
    const licence = declared === undefined ? null : typeof declared === "string" ? declared : JSON.stringify(declared);
    const sources = [];
    const repo = repositoryOf(manifest.repository);
    if (repo) sources.push(repo);
    sources.push(`https://www.npmjs.com/package/${manifest.name}/v/${manifest.version}`);
    const why = BUILD_TOOLS[manifest.name];
    const notes = why && extra.includes(path) && !paths.includes(path) ? [`Listed as a build tool whose code ships: ${why}.`] : [];
    return { ecosystem: "npm", name: manifest.name, version: manifest.version, licence, sources, notes, files: licenceFiles(dir) };
  });
}

/** Runs the script: writes the file, or with `--check` compares it. Returns the exit status. */
function main(argv) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const check = argv.includes("--check");
  const unknown = argv.filter((a) => a !== "--check");
  if (unknown.length) {
    console.error(`third-party-notices: unknown argument ${unknown[0]}; usage: node scripts/third-party-notices.mjs [--check]`);
    return 2;
  }
  let result;
  try {
    result = render([...rustEntries(root), ...npmEntries(root)]);
  } catch (e) {
    if (e instanceof CannotGenerate) {
      console.error(`third-party-notices: cannot make the list: ${e.message}`);
      return 2;
    }
    throw e;
  }
  for (const m of result.missing) console.error(`third-party-notices: ${m} ships no licence text and none is borrowed`);
  const out = join(root, OUTPUT);
  if (check) {
    const r = checkResult(existsSync(out) ? readFileSync(out) : null, result.text);
    console.log(r.line);
    return r.code;
  }
  writeFileSync(out, result.text);
  console.log(`third-party-notices: wrote ${OUTPUT} (${Buffer.byteLength(result.text)} bytes, ${result.texts} distinct texts)`);
  return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = main(process.argv.slice(2));
}
