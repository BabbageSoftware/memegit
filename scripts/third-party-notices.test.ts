/**
 * Tests for `scripts/third-party-notices.mjs`, the generator of the app's third-party
 * notices. Most import its pure parts and run them over small made-up inputs: the Rust and
 * npm dependency walks, the licence file names, the grouping of identical texts, the order,
 * the borrowed text for a package that ships none, and what `--check` says of a stale file.
 * The file-reading tests and the runs of `main` work in temporary folders under the
 * repository's ignored `target/`, symbolic links included.
 */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { afterAll, expect, test } from "vitest";
import {
  BUILD_TOOLS,
  bannerOwners,
  buildToolPaths,
  CannotGenerate,
  checkResult,
  compareVersions,
  isLicenceFileName,
  licenceFileNamed,
  licenceFiles,
  licenceIds,
  main,
  MAX_FILE_BYTES,
  npmPackages,
  OUTPUT,
  ownerOfModule,
  render,
  rustPackages,
  stripHolderLines,
  visible,
  type NoticePackage,
} from "./third-party-notices.mjs";

const repo = join(import.meta.dirname, "..");
const scratch: string[] = [];

/** A new empty folder under the repository's `target/`, removed after the tests. */
function tempDir(): string {
  mkdirSync(join(repo, "target"), { recursive: true });
  const dir = mkdtempSync(join(repo, "target", "notices-test-"));
  scratch.push(dir);
  return dir;
}

afterAll(() => {
  for (const dir of scratch) rmSync(dir, { recursive: true, force: true });
});

/** Writes `files` (path under `root`: text or bytes) under `root`. */
function put(root: string, files: Record<string, string | Buffer>) {
  for (const [path, body] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), body);
  }
}

/** A `cargo metadata` package with an id equal to its name; `procMacro` gives it a proc-macro target. */
function crate(name: string, procMacro = false) {
  return { id: name, name, targets: [{ kind: procMacro ? ["proc-macro"] : ["lib"] }] };
}

/** A resolve-graph edge to `pkg`, with the given kinds (null: normal). */
function edge(pkg: string, ...kinds: (string | null)[]) {
  return { name: pkg, pkg, dep_kinds: kinds.map((kind) => ({ kind, target: null })) };
}

test("the Rust walk follows normal edges only, never into a proc-macro, and leaves workspace members out", () => {
  const meta = {
    workspace_members: ["perseus", "perseus-core", "perseus-askpass", "perseus-fixtures"],
    packages: [
      crate("perseus"),
      crate("perseus-core"),
      crate("perseus-askpass"),
      crate("perseus-fixtures"),
      crate("normal"),
      crate("both"),
      crate("dev-only"),
      crate("build-only"),
      crate("macro", true),
      crate("macro-dep"),
      crate("askpass-dep"),
      crate("fixtures-dep"),
      crate("deep"),
    ],
    resolve: {
      nodes: [
        {
          id: "perseus",
          deps: [
            edge("perseus-core", null, "dev"),
            edge("dev-only", "dev"),
            edge("build-only", "build"),
            edge("macro", null),
            edge("both", "build", null),
          ],
        },
        { id: "perseus-core", deps: [edge("normal", null)] },
        { id: "normal", deps: [edge("deep", null)] },
        { id: "macro", deps: [edge("macro-dep", null)] },
        { id: "perseus-askpass", deps: [edge("askpass-dep", null)] },
        { id: "perseus-fixtures", deps: [edge("fixtures-dep", null)] },
        { id: "dev-only", deps: [] },
        { id: "build-only", deps: [] },
      ],
    },
  };
  const names = rustPackages([meta]).map((p: { name: string }) => p.name).sort();
  expect(names).toEqual(["askpass-dep", "both", "deep", "normal"]);
});

test("the Rust list is the union of the targets' graphs", () => {
  const meta = (only: string) => ({
    workspace_members: ["perseus"],
    packages: [crate("perseus"), crate("shared"), crate(only)],
    resolve: { nodes: [{ id: "perseus", deps: [edge("shared", null), edge(only, null)] }] },
  });
  const names = rustPackages([meta("arm-only"), meta("x86-only")]).map((p: { name: string }) => p.name).sort();
  expect(names).toEqual(["arm-only", "shared", "x86-only"]);
});

test("the npm walk follows dependencies and required peers from the root's dependencies, never dev entries", () => {
  const lock = {
    lockfileVersion: 3,
    packages: {
      "": { dependencies: { a: "1", b: "1" }, devDependencies: { tool: "1" } },
      "node_modules/a": { version: "1.0.0", dependencies: { c: "1" }, peerDependencies: { p: "1", q: "1" }, peerDependenciesMeta: { q: { optional: true } } },
      "node_modules/b": { version: "1.0.0", dependencies: { c: "2", devdep: "1" } },
      "node_modules/b/node_modules/c": { version: "2.0.0" },
      "node_modules/c": { version: "1.0.0" },
      "node_modules/p": { version: "1.0.0" },
      "node_modules/q": { version: "1.0.0" },
      "node_modules/devdep": { version: "1.0.0", dev: true },
      "node_modules/tool": { version: "1.0.0", dev: true, dependencies: { a: "1" } },
    },
  };
  expect(npmPackages(lock)).toEqual(["node_modules/a", "node_modules/b", "node_modules/b/node_modules/c", "node_modules/c", "node_modules/p"]);
});

test("each build tool is found the way node finds it from the package that uses it, a nested copy first", () => {
  const lock = {
    packages: {
      "": {},
      "node_modules/vite": { version: "8.0.0", dev: true },
      "node_modules/vite/node_modules/rolldown": { version: "2.0.0", dev: true },
      "node_modules/rolldown": { version: "1.0.0", dev: true },
      "node_modules/@tailwindcss/vite": { version: "4.0.0", dev: true },
      "node_modules/tailwindcss": { version: "4.0.0", dev: true },
    },
  };
  expect(buildToolPaths(lock)).toEqual(["node_modules/tailwindcss", "node_modules/vite", "node_modules/vite/node_modules/rolldown"]);
  expect(() => buildToolPaths({ packages: { "": {} } })).toThrow(CannotGenerate);
});

/**
 * The packages that owned a module of the production `vite build` of 2026-12-26, read with
 * `node scripts/third-party-notices.mjs --bundle`: the modules' owners, and the banner at the
 * top of the stylesheet.
 */
const BUNDLE_OWNERS = [
  "@codemirror/commands",
  "@codemirror/language",
  "@codemirror/state",
  "@codemirror/streamparser",
  "@codemirror/view",
  "@lezer/common",
  "@lezer/highlight",
  "@marijn/find-cluster-break",
  "@tauri-apps/api",
  "@xterm/addon-fit",
  "@xterm/xterm",
  "crelt",
  "react",
  "react-dom",
  "rolldown",
  "scheduler",
  "style-mod",
  "tailwindcss",
  "vite",
  "w3c-keyname",
];

test("the build tools are exactly the bundle's owners that the npm walk of the real lockfile does not reach", () => {
  const lock = JSON.parse(readFileSync(join(repo, "package-lock.json"), "utf8"));
  const walked = new Set(npmPackages(lock).map((p: string) => p.slice(p.lastIndexOf("node_modules/") + "node_modules/".length)));
  const outside = BUNDLE_OWNERS.filter((o) => !walked.has(o)).sort();
  expect(Object.keys(BUILD_TOOLS).sort()).toEqual(outside);
});

test("a module's owner is read from its path or from a build tool's virtual module name; a stylesheet banner names its tool", () => {
  expect(ownerOfModule("/a/node_modules/@codemirror/view/dist/index.js")).toBe("@codemirror/view");
  expect(ownerOfModule("/a/node_modules/x/node_modules/y/index.js")).toBe("y");
  expect(ownerOfModule("\0vite/preload-helper.js")).toBe("vite");
  expect(ownerOfModule("\0rolldown/runtime.js")).toBe("rolldown");
  expect(ownerOfModule("/repo/src/main.tsx")).toBe(null);
  expect(bannerOwners("/*! tailwindcss v4.3.5 | MIT License | https://tailwindcss.com */\n.a{}")).toEqual(["tailwindcss"]);
  expect(bannerOwners(".a{}")).toEqual([]);
});

test("licence and notice file names are recognised, case ignored, by their start", () => {
  for (const n of [
    "LICENSE",
    "license.md",
    "LICENCE",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "COPYING",
    "NOTICE",
    "notice.txt",
    "UNLICENSE",
    "COPYRIGHT",
    "LICENSES",
    "THIRD-PARTY-LICENSE",
    "third_party",
    "ThirdParty-x".replace("ThirdParty", "THIRD-PARTY"),
    "PATENTS",
  ]) {
    expect(isLicenceFileName(n), n).toBe(true);
  }
  for (const n of ["README.md", "AUTHORS", "Cargo.toml", "package.json", "src", "thirdparty", ".license_template"]) {
    expect(isLicenceFileName(n), n).toBe(false);
  }
});

test("licence ids are read from an expression, the old slash form included", () => {
  expect(licenceIds("(MIT OR Apache-2.0) AND Unicode-3.0")).toEqual(["MIT", "Apache-2.0", "Unicode-3.0"]);
  expect(licenceIds("Apache-2.0 WITH LLVM-exception OR MIT")).toEqual(["Apache-2.0", "MIT"]);
  expect(licenceIds("MIT/Apache-2.0")).toEqual(["MIT", "Apache-2.0"]);
});

test("control characters and line breaks in a manifest string or file name are made visible", () => {
  expect(visible("ok-1.0")).toBe("ok-1.0");
  expect(visible("a\nb\r\tc\u0000d\u2028e\u202ef\u0085")).toBe("a\\u{a}b\\u{d}\\u{9}c\\u{0}d\\u{2028}e\\u{202e}f\\u{85}");
});

test("the holder lines of a licence text are taken out, placeholders and the terms kept", () => {
  const mit = "MIT License\n\nCopyright (c) 2020 Someone <a@b>\nCopyright 2021 Other\n\nPermission is hereby granted.\n";
  expect(stripHolderLines(mit)).toEqual({ text: "MIT License\n\nPermission is hereby granted.", removed: ["Copyright (c) 2020 Someone <a@b>", "Copyright 2021 Other"] });
  const bsd = "© 2016 Dropbox, Inc.\nAll rights reserved.\n\nRedistribution is permitted.";
  expect(stripHolderLines(bsd).text).toBe("Redistribution is permitted.");
  const apache = "Apache License\n\n   Copyright [yyyy] [name of copyright owner]\n\n   Licensed under the Apache License.";
  expect(stripHolderLines(apache)).toEqual({ text: apache, removed: [] });
  // Terms that wrap onto a line starting with "copyright" or "(c)" are not holder lines.
  const terms =
    "the Work and reproduce the\ncopyright notice that is included in or attached to the work\n      Copyright License to reproduce.\n(c) You must retain, in the Source form\n(c) under Patent Claims infringed\nCOPYRIGHT AND PERMISSION NOTICE";
  expect(stripHolderLines(terms)).toEqual({ text: terms, removed: [] });
  expect(stripHolderLines("(c) 2019 Someone\nCopyright The Servo Project Developers\nterms").removed).toEqual(["(c) 2019 Someone", "Copyright The Servo Project Developers"]);
});

/** A package as `render` takes it. */
function pkg(
  name: string,
  version: string,
  licence: string | null,
  files: { name: string; text: string }[],
  extra: Partial<NoticePackage> = {},
): NoticePackage {
  return {
    ecosystem: "crate",
    name,
    version,
    licence,
    authors: [],
    repository: null,
    sources: [`https://example.invalid/${name}`],
    notes: [],
    files: files.map((f) => ({ ...f, lossy: false })),
    ...extra,
  };
}

const MIT_A = "MIT License\n\nCopyright (c) A\n\nPermission is hereby granted.\n";
const MIT_B = "MIT License\n\nCopyright (c) B\n\nPermission is hereby granted.\n";
const APACHE = "Apache License\nVersion 2.0\n";
const ZLIB = "zlib License\n\nCopyright (c) 2024 Orson\n\nThis software is provided 'as-is'.\n";

test("a byte-identical text is written once, after line endings and trailing whitespace are made equal", () => {
  const out = render([
    pkg("one", "1.0.0", "MIT OR Apache-2.0", [
      { name: "LICENSE-APACHE", text: APACHE },
      { name: "LICENSE-MIT", text: MIT_A },
    ]),
    pkg("two", "1.0.0", "Apache-2.0", [{ name: "LICENSE", text: APACHE.replace(/\n/g, "\r\n") + "\n\n  " }]),
    pkg("three", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_B }]),
  ]);
  expect(out.texts).toBe(3);
  expect(out.text.split("Apache License\nVersion 2.0").length - 1).toBe(1);
  expect(out.text).toContain("=== Text 1 ===\nApplies to:\n  one 1.0.0 (LICENSE-APACHE)\n  two 1.0.0 (LICENSE)\n");
  expect(out.text).toContain("Copyright (c) A");
  expect(out.text).toContain("Copyright (c) B");
});

test("the output is ordered by name then version whatever the input order, and holds no date", () => {
  const a = pkg("zeta", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]);
  const b = pkg("alpha", "1.10.0", "MIT", [{ name: "LICENSE", text: MIT_B }]);
  const c = pkg("alpha", "1.9.0", "MIT", [{ name: "LICENSE", text: MIT_A }], { ecosystem: "npm" });
  const first = render([a, b, c]).text;
  expect(render([c, a, b]).text).toBe(first);
  const entries = [...first.matchAll(/^(\S+ \S+) \((crate|npm)\)$/gm)].map((m) => m[1]);
  expect(entries).toEqual(["alpha 1.9.0", "alpha 1.10.0", "zeta 1.0.0"]);
  // Texts are numbered by their first package: alpha 1.9.0 ships MIT_A.
  expect(first).toMatch(/=== Text 1 ===\nApplies to:\n {2}alpha 1\.9\.0 \(LICENSE\)\n {2}zeta 1\.0\.0 \(LICENSE\)\n/);
  expect(first).not.toMatch(/20\d\d-\d\d-\d\d/);
  expect(first.endsWith("\n")).toBe(true);
  expect(compareVersions("2.0.0-rc.29", "2.0.0-rc.3")).toBe(1);
});

test("the order uses code units, not a locale: upper case before lower, `_` after letters, then the ecosystem", () => {
  const out = render([
    pkg("alpha", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
    pkg("_a", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
    pkg("Zeta", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
    pkg("a", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }], { ecosystem: "npm" }),
    pkg("a", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
  ]).text;
  const entries = [...out.matchAll(/^(\S+ \S+ \((crate|npm)\))$/gm)].map((m) => m[1]);
  expect(entries).toEqual(["Zeta 1.0.0 (crate)", "_a 1.0.0 (crate)", "a 1.0.0 (crate)", "a 1.0.0 (npm)", "alpha 1.0.0 (crate)"]);
});

test("a manifest string cannot forge a line of the file", () => {
  const out = render([pkg("evil\nSUMMARY", "1.0.0\r", "MIT\nfake", [{ name: "LICENSE\nx", text: MIT_A }], { authors: ["a\nb"] })]).text;
  expect(out).not.toMatch(/^SUMMARY$\n^SUMMARY/m);
  expect(out).toContain("evil\\u{a}SUMMARY 1.0.0\\u{d} (crate)");
  expect(out).toContain("  Licence: MIT\\u{a}fake");
  expect(out).toContain("  File: LICENSE\\u{a}x, text 1");
});

test("a package with no licence file borrows from another version of itself first, whole", () => {
  const out = render([
    pkg("defmt", "1.2.0", "MIT OR Apache-2.0", [
      { name: "LICENSE-APACHE", text: APACHE },
      { name: "LICENSE-MIT", text: "MIT\n\nCopyright (c) Ferrous Systems\n\nPermission.\n" },
    ]),
    pkg("defmt", "0.3.101", "MIT OR Apache-2.0", []),
    pkg("other", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
  ]);
  // defmt 0.3.101 sorts first, so the texts it borrows are numbered first, in its expression's order.
  expect(out.text).toContain("  MIT: text 1, the licence text of defmt 1.2.0 (LICENSE-MIT), another version of the same package, taken whole.");
  expect(out.text).toContain("  Apache-2.0: text 2, the licence text of defmt 1.2.0 (LICENSE-APACHE), another version of the same package, taken whole.");
  expect(out.text).toContain("Applies to:\n  defmt 0.3.101 (the MIT text of defmt 1.2.0, the same project)\n  defmt 1.2.0 (LICENSE-MIT)\n");
});

test("a package with no licence file borrows from a package of the same repository, whole", () => {
  const repoA = { repository: "https://github.com/dropbox/rust-alloc-no-stdlib" };
  const out = render([
    pkg("alloc-no-stdlib", "3.0.0", "BSD-3-Clause", [{ name: "LICENSE", text: "Copyright (c) 2016 Dropbox, Inc.\n\nRedistribution.\n" }], repoA),
    pkg("alloc-stdlib", "0.3.0", "BSD-3-Clause", [], { repository: "git+https://github.com/dropbox/rust-alloc-no-stdlib.git" }),
  ]);
  expect(out.text).toContain("  BSD-3-Clause: text 1, the licence text of alloc-no-stdlib 3.0.0 (LICENSE), published from the same repository, taken whole.");
});

test("a text borrowed from another project leaves its copyright line out and names the manifest's authors", () => {
  const out = render([
    pkg("donor", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
    pkg("donor2", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_B }]),
    pkg("zdonor", "1.0.0", "Zlib", [{ name: "LICENSE", text: ZLIB }]),
    pkg("adonor", "1.0.0", "Apache-2.0", [{ name: "LICENSE", text: APACHE }]),
    pkg("bare", "0.1.0", "Zlib OR Apache-2.0 OR MIT", [], { authors: ["Mads Marquart"] }),
    pkg("nameless", "0.1.0", "MIT", []),
  ]);
  const t = out.text;
  expect(t).toContain(
    "  The package ships no licence file. Its manifest declares Zlib OR Apache-2.0 OR MIT. Its manifest names these authors: Mads Marquart.\n",
  );
  expect(t).toContain("  The package ships no licence file. Its manifest declares MIT. Its manifest names no authors.\n");
  // Both MIT donors give the same terms once their holder lines are out: the first one is named.
  expect(t).toMatch(/ {2}MIT: text (\d+), the standard text of MIT, taken from the file of donor 1\.0\.0 \(LICENSE\) with that package's copyright line left out\.\n/);
  expect(t).toMatch(/ {2}Zlib: text \d+, the standard text of Zlib, taken from the file of zdonor 1\.0\.0 \(LICENSE\) with that package's copyright line left out\.\n/);
  expect(t).toMatch(/ {2}Apache-2\.0: text \d+, the standard text of Apache-2\.0, taken whole from the file of adonor 1\.0\.0 \(LICENSE\), which names no copyright holder\.\n/);
  // No text a borrowing package is listed under carries a donor's holder.
  for (const block of t.split("=== Text ").slice(1)) {
    if (/borrowed/.test(block)) {
      expect(block).not.toMatch(/Copyright \(c\) (A|B|2024 Orson)/);
      expect(block).not.toMatch(/^ {2}donor2? 1\.0\.0 \(LICENSE\)$/m);
    }
  }
  expect(out.missing).toEqual([]);
});

test("the majority donor is the text most single-licence, single-file packages give, the first on a tie", () => {
  const two = "MIT License\n\nPermission, version two.\n";
  const out = render([
    pkg("a", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }]),
    pkg("b", "1.0.0", "MIT", [{ name: "LICENSE", text: two }]),
    pkg("c", "1.0.0", "MIT", [{ name: "LICENSE", text: two }]),
    pkg("d", "1.0.0", "MIT", [
      { name: "LICENSE", text: MIT_A },
      { name: "NOTICE", text: "n" },
    ]),
    pkg("e", "1.0.0", "MIT OR Apache-2.0", [{ name: "LICENSE-MIT", text: MIT_A }]),
    pkg("x", "1.0.0", "MIT", []),
  ]);
  expect(out.text).toContain("  MIT: text 2, the standard text of MIT, taken whole from the file of b 1.0.0 (LICENSE), which names no copyright holder.");
});

test("a package with no licence file and no text to borrow is said to have none, and reported", () => {
  const out = render([pkg("lonely", "1.0.0", "BSL-1.0", [])]);
  expect(out.text).toContain("  No licence text shipped by the package, and none for its licence elsewhere in this list.");
  expect(out.missing).toEqual(["lonely 1.0.0"]);
});

test("--check passes on the same bytes and reports a stale or missing file in one line", () => {
  const text = render([pkg("one", "1.0.0", "MIT", [{ name: "LICENSE", text: MIT_A }])]).text;
  expect(checkResult(Buffer.from(text), text)).toEqual({ code: 0, line: `third-party-notices: ${OUTPUT} is current` });
  const stale = Buffer.from(text.replace("one 1.0.0", "one 1.0.1"));
  expect(checkResult(stale, text)).toEqual({
    code: 1,
    line: `third-party-notices: ${OUTPUT} is out of date; run \`npm run notices\` and commit it`,
  });
  expect(checkResult(null, text).code).toBe(1);
  expect(checkResult(null, text).line).toContain("is missing");
});

test("licence files are found at any depth, in a licence folder, never in the folders whose code does not ship", () => {
  const dir = tempDir();
  put(dir, {
    LICENSE: "root",
    "src/unicode/LICENSE": "unicode",
    "src/x/THIRD_PARTY": "third",
    "LICENSE-THIRD-PARTY/a.txt": "a",
    "tests/fixtures/LICENSE": "no",
    "examples/LICENSE": "no",
    "node_modules/dep/LICENSE": "no",
    "docs/COPYING": "no",
    "latin1/NOTICE": Buffer.from([0x63, 0xe9]),
    "README.md": "no",
  });
  const { files, skipped } = licenceFiles(dir);
  expect(files.map((f: { name: string }) => f.name)).toEqual(["LICENSE", "LICENSE-THIRD-PARTY/a.txt", "latin1/NOTICE", "src/unicode/LICENSE", "src/x/THIRD_PARTY"]);
  expect(files.find((f: { name: string }) => f.name === "latin1/NOTICE")).toMatchObject({ lossy: true, text: "c\uFFFD" });
  expect(skipped).toEqual([]);
});

test("a third_party folder is walked as code: its licence files are taken, its sources are not; a source file named like a licence is code", () => {
  const dir = tempDir();
  put(dir, {
    "third_party/fiat/LICENSE": "fiat",
    "third_party/fiat/curve25519_64.h": "code",
    "src/copying.rs": "code",
    "src/polyfill/once_cell/LICENSE-MIT": "mit",
    "THIRD-PARTY-NOTICES": "apsl",
  });
  expect(licenceFiles(dir).files.map((f: { name: string }) => f.name)).toEqual(["THIRD-PARTY-NOTICES", "src/polyfill/once_cell/LICENSE-MIT", "third_party/fiat/LICENSE"]);
});

// On Windows a symbolic link needs a privilege (Developer Mode or an administrator).
const noLinks = process.platform === "win32";

test.skipIf(noLinks)("a symbolic link is never read: a linked licence file, a linked folder, a link inside a licence folder", () => {
  const outside = tempDir();
  put(outside, { secret: "SECRET", "dir/LICENSE": "SECRET" });
  const dir = tempDir();
  put(dir, { LICENSE: "mine", "LICENSES/real": "real" });
  symlinkSync(join(outside, "secret"), join(dir, "COPYING"));
  symlinkSync(join(outside, "dir"), join(dir, "src"));
  symlinkSync(join(outside, "dir"), join(dir, "NOTICES"));
  symlinkSync(join(outside, "secret"), join(dir, "LICENSES", "linked"));
  const { files, skipped } = licenceFiles(dir);
  expect(files.map((f: { name: string }) => f.name)).toEqual(["LICENSE", "LICENSES/real"]);
  expect(files.some((f: { text: string }) => f.text.includes("SECRET"))).toBe(false);
  expect(skipped).toEqual(["COPYING: skipped, a symbolic link", "LICENSES/linked: skipped, a symbolic link", "NOTICES: skipped, a symbolic link"]);
});

test("a licence file over the cap stops the run", () => {
  const dir = tempDir();
  put(dir, { LICENSE: "x".repeat(101) });
  expect(() => licenceFiles(dir, 100)).toThrow(CannotGenerate);
  expect(() => licenceFiles(dir, 100)).toThrow(/LICENSE is 101 bytes, over the cap of 100 bytes/);
  expect(MAX_FILE_BYTES).toBeGreaterThan(110_070);
});

test.skipIf(noLinks)("a manifest's license-file is read only inside the package and never through a link", () => {
  const outside = tempDir();
  put(outside, { outside: "SECRET" });
  const root = tempDir();
  const dir = join(root, "a", "b", "pkg");
  put(dir, { "legal/TERMS": "terms", "big/TERMS": "x".repeat(101) });
  symlinkSync(join(outside, "outside"), join(dir, "linked"));
  symlinkSync(outside, join(dir, "via"));
  expect(licenceFileNamed(dir, "legal/TERMS")).toEqual({ file: { name: "legal/TERMS", text: "terms", lossy: false } });
  for (const rel of ["../../outside", join(outside, "outside"), "legal/../../x"]) {
    expect(licenceFileNamed(dir, rel).note, rel).toBe(`The manifest's license-file (${rel}) points outside the package and was not read.`);
  }
  expect(licenceFileNamed(dir, "linked").note).toBe("The manifest's license-file (linked) is a symbolic link or passes through one, and was not read.");
  expect(licenceFileNamed(dir, "via/outside").note).toBe("The manifest's license-file (via/outside) is a symbolic link or passes through one, and was not read.");
  expect(licenceFileNamed(dir, "legal").note).toBe("The manifest's license-file (legal) is not a regular file, and was not read.");
  expect(licenceFileNamed(dir, "nope").note).toBe("The manifest's license-file (nope) names a file that does not exist.");
  expect(() => licenceFileNamed(dir, "big/TERMS", 100)).toThrow(CannotGenerate);
});

/** A small repository for `main`: one crate, one npm package, the three build tools. Returns its root and the metadata `cargo` returns. */
function fakeRepo() {
  const root = tempDir();
  const reg = join(root, "registry", "c-1.0.0");
  put(root, {
    "package-lock.json": JSON.stringify({
      lockfileVersion: 3,
      packages: {
        "": { dependencies: { a: "1" } },
        "node_modules/a": { version: "1.0.0" },
        "node_modules/vite": { version: "8.0.0", dev: true },
        "node_modules/rolldown": { version: "1.0.0", dev: true },
        "node_modules/@tailwindcss/vite": { version: "4.0.0", dev: true },
        "node_modules/tailwindcss": { version: "4.0.0", dev: true },
      },
    }),
    "node_modules/a/package.json": JSON.stringify({ name: "a", version: "1.0.0", license: "MIT" }),
    "node_modules/a/LICENSE": MIT_A,
    "node_modules/vite/package.json": JSON.stringify({ name: "vite", version: "8.0.0", license: "MIT" }),
    "node_modules/vite/LICENSE.md": MIT_B,
    "node_modules/rolldown/package.json": JSON.stringify({ name: "rolldown", version: "1.0.0", license: "MIT" }),
    "node_modules/rolldown/LICENSE": MIT_B,
    "node_modules/@tailwindcss/vite/package.json": JSON.stringify({ name: "@tailwindcss/vite", version: "4.0.0" }),
    "node_modules/tailwindcss/package.json": JSON.stringify({ name: "tailwindcss", version: "4.0.0", license: "MIT" }),
    "node_modules/tailwindcss/LICENSE": MIT_B,
    "registry/c-1.0.0/Cargo.toml": "",
    "registry/c-1.0.0/LICENSE": APACHE,
    "src-tauri/Cargo.toml": "",
  });
  const meta = {
    workspace_members: ["perseus"],
    packages: [
      { ...crate("perseus"), version: "0.1.0", source: null, manifest_path: join(root, "src-tauri", "Cargo.toml") },
      { ...crate("c"), version: "1.0.0", source: "registry+x", license: "Apache-2.0", authors: [], manifest_path: join(reg, "Cargo.toml") },
    ],
    resolve: { nodes: [{ id: "perseus", deps: [edge("c", null)] }] },
  };
  const lines: string[] = [];
  const io = { root, cargo: () => meta, out: (l: string) => lines.push(l), err: (l: string) => lines.push(l) };
  return { root, meta, io, lines, reg };
}

test("main writes the file, --check passes on it, and exits 1 only for a stale or missing file, writing nothing", async () => {
  const { root, io, lines } = fakeRepo();
  expect(await main([], io)).toBe(0);
  const out = join(root, OUTPUT);
  const written = readFileSync(out, "utf8");
  expect(written).toContain("c 1.0.0 (crate)");
  expect(written).toContain("a 1.0.0 (npm)");
  expect(await main(["--check"], io)).toBe(0);
  writeFileSync(out, written + "x");
  expect(await main(["--check"], io)).toBe(1);
  expect(readFileSync(out, "utf8")).toBe(written + "x");
  expect(lines.at(-1)).toBe(`third-party-notices: ${OUTPUT} is out of date; run \`npm run notices\` and commit it`);
  rmSync(out);
  expect(await main(["--check"], io)).toBe(1);
  expect(existsSync(out)).toBe(false);
});

test("main exits 2 with one line when it cannot make the list, and writes nothing", async () => {
  const cases: [string, (r: ReturnType<typeof fakeRepo>) => void, RegExp][] = [
    ["no node_modules", (r) => rmSync(join(r.root, "node_modules"), { recursive: true }), /node_modules is missing; run `npm ci` first/],
    ["a registry folder missing", (r) => rmSync(r.reg, { recursive: true }), /the source folder of c 1\.0\.0 is missing; run `cargo fetch` first/],
    [
      "node_modules not the locked version",
      (r) => writeFileSync(join(r.root, "node_modules/a/package.json"), JSON.stringify({ name: "a", version: "1.0.1" })),
      /node_modules\/a is 1\.0\.1 but package-lock\.json says 1\.0\.0; run `npm ci` first/,
    ],
    ["a file over the cap", (r) => writeFileSync(join(r.reg, "LICENSE"), "x".repeat(MAX_FILE_BYTES + 1)), /c 1\.0\.0: LICENSE is \d+ bytes, over the cap/],
    [
      "cargo failing",
      (r) => {
        r.io.cargo = () => {
          throw new CannotGenerate("`cargo metadata --offline --locked` failed (error: the lock file needs to be updated)");
        };
      },
      /cargo metadata --offline --locked` failed/,
    ],
    ["an unreadable lockfile", (r) => writeFileSync(join(r.root, "package-lock.json"), "{"), /cannot make the list: /],
  ];
  for (const [what, breakIt, line] of cases) {
    const r = fakeRepo();
    breakIt(r);
    expect(await main([], r.io), what).toBe(2);
    expect(r.lines.length, what).toBe(1);
    expect(r.lines[0], what).toMatch(/^third-party-notices: cannot make the list: /);
    expect(r.lines[0], what).toMatch(line);
    expect(existsSync(join(r.root, OUTPUT)), what).toBe(false);
  }
  const r = fakeRepo();
  expect(await main(["--nope"], r.io)).toBe(2);
  expect(r.lines).toEqual(["third-party-notices: unknown argument --nope; usage: node scripts/third-party-notices.mjs [--check | --bundle]"]);
});
