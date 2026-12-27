/**
 * Tests for `install.sh`, the Mac install command. Each test builds a tiny fake memegit.app
 * (an Info.plist and a shell-script executable, signed ad hoc with `codesign -s -`), packs
 * it as the release's `memegit_aarch64.app.tar.gz` with a matching `SHA256SUMS`, and runs
 * the script over that folder (`MEMEGIT_INSTALL_FROM=file://…`) into a temporary target
 * (`MEMEGIT_INSTALL_DIR`). `uname`, `sw_vers` and `pgrep` are small stubs first on `PATH`,
 * so the system checks and the running-copy check answer as each test needs, whatever this
 * Mac is running; HOME is a temporary folder too. Nothing touches /Applications,
 * ~/Applications or the network. The tests need macOS's codesign and are skipped elsewhere.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, expect, test } from "vitest";

const repo = join(import.meta.dirname, "..");
const script = join(repo, "install.sh");
const PACKAGE = "memegit_aarch64.app.tar.gz";
const scratch: string[] = [];
const onMac = process.platform === "darwin";
if (!onMac) console.log("install.sh tests skipped: they need macOS (codesign, plutil).");

/** A new empty folder under the repository's `target/`, removed after the tests. */
function tempDir(): string {
  mkdirSync(join(repo, "target"), { recursive: true });
  const dir = mkdtempSync(join(repo, "target", "install-test-"));
  scratch.push(dir);
  return dir;
}

afterAll(() => {
  for (const dir of scratch) rmSync(dir, { recursive: true, force: true });
});

/** Runs a command, failing the test with its output when it fails. */
function sh(cmd: string, args: string[], cwd?: string) {
  const result = spawnSync(cmd, args, { cwd, encoding: "utf8" });
  if (result.status !== 0) throw new Error(`${cmd} ${args.join(" ")}: ${result.stderr}`);
}

/** Builds and signs a fake memegit.app under `parent`, whose executable prints `marker`. */
function makeApp(parent: string, marker: string, identifier = "com.memegit.app"): string {
  const app = join(parent, "memegit.app");
  mkdirSync(join(app, "Contents", "MacOS"), { recursive: true });
  mkdirSync(join(app, "Contents", "Resources"), { recursive: true });
  writeFileSync(
    join(app, "Contents", "Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>${identifier}</string>
<key>CFBundleExecutable</key><string>memegit</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
`,
  );
  writeFileSync(join(app, "Contents", "MacOS", "memegit"), `#!/bin/sh\necho ${marker}\n`);
  chmodSync(join(app, "Contents", "MacOS", "memegit"), 0o755);
  writeFileSync(join(app, "Contents", "Resources", "data.txt"), `${marker}\n`);
  sh("codesign", ["-s", "-", "--force", app]);
  return app;
}

/** The SHA-256 of a file, lower-case hex. */
function sha(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

/**
 * A release folder: the package packed from `build`'s memegit.app, and a SHA256SUMS whose
 * line for it is `sumsLine` (default: the right one), beside a line for another file.
 */
function makeRelease(build: string, sumsLine?: (sum: string) => string): string {
  const release = tempDir();
  sh("tar", ["-czf", join(release, PACKAGE), "memegit.app"], build);
  const sum = sha(join(release, PACKAGE));
  const line = sumsLine ? sumsLine(sum) : `${sum}  ${PACKAGE}\n`;
  writeFileSync(join(release, "SHA256SUMS"), `${"0".repeat(64)}  memegit_0.2.1_aarch64.dmg\n${line}`);
  return release;
}

/** A folder of stubs: `uname -s` / `-m` and `sw_vers -productVersion` answer as given; `pgrep` finds memegit only when `running`. */
function stubs(opts: { system?: string; machine?: string; macos?: string; running?: boolean } = {}): string {
  const bin = tempDir();
  const put = (name: string, body: string) => {
    writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
    chmodSync(join(bin, name), 0o755);
  };
  put("uname", `case "$1" in -s) echo ${opts.system ?? "Darwin"} ;; -m) echo ${opts.machine ?? "arm64"} ;; esac`);
  put("sw_vers", `echo ${opts.macos ?? "14.5"}`);
  put("pgrep", opts.running ? "exit 0" : "exit 1");
  return bin;
}

/** Runs install.sh from `release` into `target`, with the stubs in `bin`. */
function install(release: string, target: string, bin = stubs()) {
  return spawnSync("sh", [script], {
    encoding: "utf8",
    env: {
      PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`,
      HOME: tempDir(),
      TMPDIR: tempDir(),
      MEMEGIT_INSTALL_FROM: `file://${release}`,
      MEMEGIT_INSTALL_DIR: target,
    },
  });
}

/** What the installed app's executable says, or null when there is none. */
function installedMarker(target: string): string | null {
  const exe = join(target, "memegit.app", "Contents", "MacOS", "memegit");
  return existsSync(exe) ? readFileSync(exe, "utf8") : null;
}

test.skipIf(!onMac)("it installs a verified app into the target folder and says where", () => {
  const build = tempDir();
  makeApp(build, "new-version");
  const target = join(tempDir(), "Apps");
  const result = install(makeRelease(build), target);
  expect(result.stderr).toBe("");
  expect(result.status).toBe(0);
  expect(installedMarker(target)).toContain("new-version");
  expect(result.stdout).toContain(`memegit is installed in ${target}/memegit.app.`);
  expect(spawnSync("codesign", ["--verify", "--deep", "--strict", join(target, "memegit.app")]).status).toBe(0);
  // Nothing left beside it: no staged or old copy.
  expect(readdirSync(target)).toEqual(["memegit.app"]);
});

test.skipIf(!onMac)("it replaces an older copy", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build), target);
  expect(result.status).toBe(0);
  expect(installedMarker(target)).toContain("new-version");
  expect(readdirSync(target)).toEqual(["memegit.app"]);
});

test.skipIf(!onMac)("a wrong checksum is refused and the older copy is kept", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build, () => `${"a".repeat(64)}  ${PACKAGE}\n`), target);
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("does not match SHA256SUMS");
  expect(installedMarker(target)).toContain("old-version");
});

test.skipIf(!onMac)("a SHA256SUMS with no line for the package is refused", () => {
  const build = tempDir();
  makeApp(build, "new-version");
  const target = tempDir();
  const result = install(makeRelease(build, () => ""), target);
  expect(result.status).toBe(1);
  expect(result.stderr).toContain(`SHA256SUMS has no line for ${PACKAGE}`);
  expect(installedMarker(target)).toBeNull();
});

test.skipIf(!onMac)("two lines for the package are refused", () => {
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build, (sum) => `${sum}  ${PACKAGE}\n${sum}  ${PACKAGE}\n`), tempDir());
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("more than one line");
});

test.skipIf(!onMac)("an app altered after signing is refused, even with a matching checksum", () => {
  const build = tempDir();
  const app = makeApp(build, "new-version");
  // Changed after the seal; the new package's sum is the one SHA256SUMS holds.
  writeFileSync(join(app, "Contents", "Resources", "data.txt"), "tampered\n");
  const target = tempDir();
  const result = install(makeRelease(build), target);
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("signature does not verify");
  expect(installedMarker(target)).toBeNull();
});

test.skipIf(!onMac)("an app with another bundle identifier is refused", () => {
  const build = tempDir();
  makeApp(build, "new-version", "com.example.other");
  const result = install(makeRelease(build), tempDir());
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("bundle identifier is not com.memegit.app");
});

test.skipIf(!onMac)("a running memegit is refused with a request to quit it, and the older copy is kept", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build), target, stubs({ running: true }));
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("memegit is running. Quit it");
  expect(installedMarker(target)).toContain("old-version");
  expect(readdirSync(target)).toEqual(["memegit.app"]);
});

test.skipIf(!onMac)("an Intel Mac, another system and a macOS older than 13.3 are refused before any download", () => {
  const cases: [Parameters<typeof stubs>[0], string][] = [
    [{ machine: "x86_64" }, "Apple silicon only"],
    [{ system: "Linux" }, "this installer is for macOS"],
    [{ macos: "13.2.1" }, "needs macOS 13.3 or later, and this Mac has macOS 13.2.1"],
    [{ macos: "12" }, "needs macOS 13.3 or later"],
  ];
  for (const [opts, message] of cases) {
    // An empty release folder: a download attempt would fail with another message.
    const result = install(tempDir(), tempDir(), stubs(opts));
    expect(result.status).toBe(1);
    expect(result.stderr).toContain(message);
  }
});

test.skipIf(!onMac)("macOS 13.3 and later versions pass the version check", () => {
  for (const macos of ["13.3", "13.10", "14", "26.1"]) {
    const build = tempDir();
    makeApp(build, "new-version");
    const result = install(makeRelease(build), tempDir(), stubs({ macos }));
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
  }
});
