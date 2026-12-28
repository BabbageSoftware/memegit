/**
 * Tests for `install.sh`, the Mac install command. Each test builds a tiny fake GitPerseus.app
 * (an Info.plist and a shell-script executable, signed ad hoc with `codesign -s -`), packs
 * it as the release's `GitPerseus_aarch64.app.tar.gz` with a matching `SHA256SUMS`, and runs
 * the script over that folder (`PERSEUS_INSTALL_FROM=file://…`) into a temporary target
 * (`PERSEUS_INSTALL_DIR`). `uname`, `sw_vers` and `pgrep` are small stubs first on `PATH`,
 * so the system checks and the running-copy check answer as each test needs, whatever this
 * Mac is running; a stub `mv` can fail or interrupt the swap. A copy of the script cut short
 * is piped to sh, as `curl … | sh` would after a broken download. HOME is a temporary folder too. Nothing touches /Applications,
 * ~/Applications or the network. The tests need macOS's codesign and are skipped elsewhere.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, expect, test } from "vitest";

const repo = join(import.meta.dirname, "..");
const script = join(repo, "install.sh");
const PACKAGE = "GitPerseus_aarch64.app.tar.gz";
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

/** Builds and signs a fake GitPerseus.app under `parent`, whose executable prints `marker`. */
function makeApp(parent: string, marker: string, identifier = "com.gitperseus.app"): string {
  const app = join(parent, "GitPerseus.app");
  mkdirSync(join(app, "Contents", "MacOS"), { recursive: true });
  mkdirSync(join(app, "Contents", "Resources"), { recursive: true });
  writeFileSync(
    join(app, "Contents", "Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>${identifier}</string>
<key>CFBundleExecutable</key><string>perseus</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
`,
  );
  writeFileSync(join(app, "Contents", "MacOS", "perseus"), `#!/bin/sh\necho ${marker}\n`);
  chmodSync(join(app, "Contents", "MacOS", "perseus"), 0o755);
  writeFileSync(join(app, "Contents", "Resources", "data.txt"), `${marker}\n`);
  sh("codesign", ["-s", "-", "--force", app]);
  return app;
}

/** The SHA-256 of a file, lower-case hex. */
function sha(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

/**
 * A release folder: the package packed from `build`'s GitPerseus.app, and a SHA256SUMS whose
 * line for it is `sumsLine` (default: the right one), beside a line for another file.
 */
function makeRelease(build: string, sumsLine?: (sum: string) => string): string {
  const release = tempDir();
  sh("tar", ["-czf", join(release, PACKAGE), "GitPerseus.app"], build);
  const sum = sha(join(release, PACKAGE));
  const line = sumsLine ? sumsLine(sum) : `${sum}  ${PACKAGE}\n`;
  writeFileSync(join(release, "SHA256SUMS"), `${"0".repeat(64)}  GitPerseus_0.2.1_aarch64.dmg\n${line}`);
  return release;
}

/**
 * A folder of stubs: `uname -s` / `-m` and `sw_vers -productVersion` answer as given;
 * `pgrep` finds GitPerseus only when `running`. With `moveIn`, `mv` misbehaves on the one move
 * of the staged app into place: `fail` fails it, `signal` sends TERM to the installer (as
 * Ctrl-C would) and does not move. Every other `mv` is the real one.
 */
function stubs(
  opts: { system?: string; machine?: string; macos?: string; running?: boolean; moveIn?: "fail" | "signal" } = {},
): string {
  const bin = tempDir();
  const put = (name: string, body: string) => {
    writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
    chmodSync(join(bin, name), 0o755);
  };
  put("uname", `case "$1" in -s) echo ${opts.system ?? "Darwin"} ;; -m) echo ${opts.machine ?? "arm64"} ;; esac`);
  put("sw_vers", `echo ${opts.macos ?? "14.5"}`);
  put("pgrep", opts.running ? "exit 0" : "exit 1");
  if (opts.moveIn) {
    const act = opts.moveIn === "fail" ? "exit 1" : 'kill -TERM "$PPID"; exit 1';
    put("mv", `case "$1:$2" in *.perseus-new.*/GitPerseus.app:*/GitPerseus.app) ${act} ;; esac\nexec /bin/mv "$@"`);
  }
  return bin;
}

/** Runs install.sh (or `source`, piped to sh as `curl … | sh` does) from `release` into `target`, with the stubs in `bin`. */
function install(release: string, target: string, bin = stubs(), source?: string) {
  return spawnSync("sh", source === undefined ? [script] : [], {
    encoding: "utf8",
    input: source,
    env: {
      PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`,
      HOME: tempDir(),
      TMPDIR: tempDir(),
      PERSEUS_INSTALL_FROM: `file://${release}`,
      PERSEUS_INSTALL_DIR: target,
    },
  });
}

/** What the installed app's executable says, or null when there is none. */
function installedMarker(target: string): string | null {
  const exe = join(target, "GitPerseus.app", "Contents", "MacOS", "perseus");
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
  expect(result.stdout).toContain(`GitPerseus is installed in ${target}/GitPerseus.app.`);
  expect(spawnSync("codesign", ["--verify", "--deep", "--strict", join(target, "GitPerseus.app")]).status).toBe(0);
  // Nothing left beside it: no staged or old copy.
  expect(readdirSync(target)).toEqual(["GitPerseus.app"]);
});

test.skipIf(!onMac)("it replaces an older copy", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build), target);
  expect(result.status).toBe(0);
  expect(installedMarker(target)).toContain("new-version");
  expect(readdirSync(target)).toEqual(["GitPerseus.app"]);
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
  expect(result.stderr).toContain("code seal is broken");
  expect(installedMarker(target)).toBeNull();
});

test.skipIf(!onMac)("an app with another bundle identifier is refused", () => {
  const build = tempDir();
  makeApp(build, "new-version", "com.example.other");
  const result = install(makeRelease(build), tempDir());
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("bundle identifier is not com.gitperseus.app");
});

test.skipIf(!onMac)("a running GitPerseus is refused with a request to quit it, and the older copy is kept", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build), target, stubs({ running: true }));
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("GitPerseus is running (perhaps for another user of this Mac). Quit it");
  expect(installedMarker(target)).toContain("old-version");
  expect(readdirSync(target)).toEqual(["GitPerseus.app"]);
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

test.skipIf(!onMac)("a failed move into place puts the older copy back and fails", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build), target, stubs({ moveIn: "fail" }));
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("cannot move the new GitPerseus.app");
  expect(result.stderr).toContain("the installed copy was put back");
  expect(installedMarker(target)).toContain("old-version");
  expect(readdirSync(target)).toEqual(["GitPerseus.app"]);
});

test.skipIf(!onMac)("an interrupt during the swap puts the older copy back and fails", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const result = install(makeRelease(build), target, stubs({ moveIn: "signal" }));
  expect(result.status).not.toBe(0);
  expect(result.stdout).not.toContain("GitPerseus is installed");
  expect(result.stderr).toContain("the installed copy was put back");
  expect(installedMarker(target)).toContain("old-version");
  expect(readdirSync(target)).toEqual(["GitPerseus.app"]);
});

test.skipIf(!onMac)("a script cut short anywhere before its last line runs nothing", () => {
  const target = tempDir();
  makeApp(target, "old-version");
  const build = tempDir();
  makeApp(build, "new-version");
  const release = makeRelease(build);
  const bin = stubs();
  const full = readFileSync(script, "utf8");
  // The last line is `main "$@"`; a cut that keeps `main` whole would run the whole script.
  const last = full.lastIndexOf("main \"$@\"");
  expect(last).toBeGreaterThan(0);
  const lines = full.slice(0, last).split("\n");
  const cuts = new Set<number>([last, last + 3]);
  let offset = 0;
  for (const line of lines) {
    cuts.add(offset);
    cuts.add(offset + Math.floor(line.length / 2));
    offset += line.length + 1;
  }
  for (const cut of [...cuts].filter((c) => c <= last + 3)) {
    const result = install(release, target, bin, full.slice(0, cut));
    expect(result.stdout, `cut at ${cut}`).not.toContain("Downloading");
    expect(installedMarker(target), `cut at ${cut}`).toContain("old-version");
  }
  expect(readdirSync(target)).toEqual(["GitPerseus.app"]);
});

test.skipIf(!onMac)("a plain http:// address is refused", () => {
  const http = spawnSync("sh", [script], {
    encoding: "utf8",
    env: {
      PATH: `${stubs()}:/usr/bin:/bin:/usr/sbin:/sbin`,
      HOME: tempDir(),
      TMPDIR: tempDir(),
      // Port 9 on this machine: curl refuses the scheme before it connects.
      PERSEUS_INSTALL_FROM: "http://127.0.0.1:9",
      PERSEUS_INSTALL_DIR: tempDir(),
    },
  });
  expect(http.status).toBe(1);
  expect(http.stderr).toContain("cannot download GitPerseus_aarch64.app.tar.gz from http://127.0.0.1:9");
  expect(http.stderr).toMatch(/[Pp]rotocol "?http"? (not supported|disabled)/);
});

test.skipIf(!onMac)("a package whose GitPerseus.app is a link, not a folder, is refused", () => {
  const build = tempDir();
  const real = join(tempDir(), "elsewhere");
  mkdirSync(real);
  makeApp(real, "linked");
  symlinkSync(join(real, "GitPerseus.app"), join(build, "GitPerseus.app"));
  const target = tempDir();
  const result = install(makeRelease(build), target);
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("holds no GitPerseus.app folder");
  expect(installedMarker(target)).toBeNull();
});

test.skipIf(!onMac)("a macOS version that is not numbers is refused", () => {
  for (const macos of ["abc", "13.x", "x.5"]) {
    const result = install(tempDir(), tempDir(), stubs({ macos }));
    expect(result.status).toBe(1);
    expect(result.stderr).toContain("cannot read this Mac's macOS version");
  }
});

test.skipIf(!onMac)("a trailing slash in the target folder does not show as a double slash", () => {
  const build = tempDir();
  makeApp(build, "new-version");
  const target = tempDir();
  const result = install(makeRelease(build), `${target}/`);
  expect(result.status).toBe(0);
  expect(result.stdout).toContain(`GitPerseus is installed in ${target}/GitPerseus.app.`);
});
