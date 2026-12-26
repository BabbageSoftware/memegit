/**
 * Tests for `scripts/third-party-notices.mjs`, the generator of the app's third-party
 * notices. They import its pure parts and run them over small made-up inputs: the Rust and
 * npm dependency walks, the licence file names, the grouping of identical texts, the order,
 * the borrowed text for a package that ships none, and what `--check` says of a stale file.
 */
import { expect, test } from "vitest";
import {
  BUILD_TOOLS,
  checkResult,
  compareVersions,
  isLicenceFileName,
  licenceIds,
  npmPackages,
  OUTPUT,
  render,
  rustPackages,
  type NoticePackage,
} from "./third-party-notices.mjs";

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
    workspace_members: ["memegit", "memegit-core", "memegit-askpass", "memegit-fixtures"],
    packages: [
      crate("memegit"),
      crate("memegit-core"),
      crate("memegit-askpass"),
      crate("memegit-fixtures"),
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
          id: "memegit",
          deps: [
            edge("memegit-core", null, "dev"),
            edge("dev-only", "dev"),
            edge("build-only", "build"),
            edge("macro", null),
            edge("both", "build", null),
          ],
        },
        { id: "memegit-core", deps: [edge("normal", null)] },
        { id: "normal", deps: [edge("deep", null)] },
        { id: "macro", deps: [edge("macro-dep", null)] },
        { id: "memegit-askpass", deps: [edge("askpass-dep", null)] },
        { id: "memegit-fixtures", deps: [edge("fixtures-dep", null)] },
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
    workspace_members: ["memegit"],
    packages: [crate("memegit"), crate("shared"), crate(only)],
    resolve: { nodes: [{ id: "memegit", deps: [edge("shared", null), edge(only, null)] }] },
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

test("the build tools whose code lands in the bundle are named", () => {
  expect(Object.keys(BUILD_TOOLS).sort()).toEqual(["rolldown", "tailwindcss", "vite"]);
});

test("licence and notice file names are recognised, case ignored, by their start", () => {
  for (const n of ["LICENSE", "license.md", "LICENCE", "LICENSE-MIT", "LICENSE-APACHE", "COPYING", "NOTICE", "notice.txt", "UNLICENSE", "COPYRIGHT", "LICENSES"]) {
    expect(isLicenceFileName(n), n).toBe(true);
  }
  for (const n of ["README.md", "AUTHORS", "THIRD-PARTY-LICENSE", "Cargo.toml", "package.json", "src"]) {
    expect(isLicenceFileName(n), n).toBe(false);
  }
});

test("licence ids are read from an expression, the old slash form included", () => {
  expect(licenceIds("(MIT OR Apache-2.0) AND Unicode-3.0")).toEqual(["MIT", "Apache-2.0", "Unicode-3.0"]);
  expect(licenceIds("Apache-2.0 WITH LLVM-exception OR MIT")).toEqual(["Apache-2.0", "MIT"]);
  expect(licenceIds("MIT/Apache-2.0")).toEqual(["MIT", "Apache-2.0"]);
});

/** A package as `render` takes it. */
function pkg(name: string, version: string, licence: string | null, files: { name: string; text: string }[], ecosystem = "crate"): NoticePackage {
  return { ecosystem, name, version, licence, sources: [`https://example.invalid/${name}`], notes: [], files: files.map((f) => ({ ...f, lossy: false })) };
}

const MIT_A = "MIT License\n\nCopyright (c) A\n\nPermission is hereby granted.\n";
const MIT_B = "MIT License\n\nCopyright (c) B\n\nPermission is hereby granted.\n";
const APACHE = "Apache License\nVersion 2.0\n";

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
  const c = pkg("alpha", "1.9.0", "MIT", [{ name: "LICENSE", text: MIT_A }], "npm");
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

test("a package with no licence file borrows the text another package ships for that licence alone, and says so", () => {
  const out = render([
    pkg("donor", "1.0.0", "Apache-2.0", [{ name: "LICENSE", text: APACHE }]),
    pkg("bare", "0.1.0", "Apache-2.0 OR Zlib", []),
  ]);
  expect(out.texts).toBe(1);
  expect(out.text).toContain("bare 0.1.0 (crate)\n  Licence: Apache-2.0 OR Zlib\n  Source: https://example.invalid/bare\n  The package ships no licence file.\n");
  expect(out.text).toContain("  Apache-2.0: text 1, the licence's standard text, taken from the file of donor 1.0.0 (LICENSE); any copyright line in it is that package's, not this one's.\n");
  expect(out.text).toContain("Applies to:\n  bare 0.1.0 (the standard Apache-2.0 text, borrowed)\n  donor 1.0.0 (LICENSE)\n");
  expect(out.missing).toEqual([]);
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
