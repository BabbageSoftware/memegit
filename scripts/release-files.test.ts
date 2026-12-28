/**
 * Tests for `scripts/release-files.mjs`, which writes a release's `SHA256SUMS`, Scoop
 * manifest, winget manifests and notes from its installers. Each test runs the script with
 * Node over a folder of small fake assets under the repository's ignored `target/`, and
 * reads what it wrote: the exact files, the sums recomputed from the assets, the same bytes
 * from a second run, and the refusals of a bad version or a missing or stray asset. One test
 * imports the winget writer to pass it a description that would break an unquoted file.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, expect, test } from "vitest";
import { winget, yamlString } from "./release-files.mjs";

const repo = join(import.meta.dirname, "..");
const script = join(import.meta.dirname, "release-files.mjs");
const scratch: string[] = [];

/** A new empty folder under the repository's `target/`, removed after the tests. */
function tempDir(): string {
  mkdirSync(join(repo, "target"), { recursive: true });
  const dir = mkdtempSync(join(repo, "target", "release-files-test-"));
  scratch.push(dir);
  return dir;
}

afterAll(() => {
  for (const dir of scratch) rmSync(dir, { recursive: true, force: true });
});

/** The fake assets of release 0.2.1, as a real draft release holds them (`.sig` files and `latest.json` included). */
const ASSETS: Record<string, string> = {
  "GitPerseus_0.2.1_x64-setup.exe": "fake windows setup\n",
  "GitPerseus_0.2.1_x64-setup.exe.sig": "fake signature\n",
  "GitPerseus_0.2.1_aarch64.dmg": "fake disk image\n",
  "GitPerseus_aarch64.app.tar.gz": "fake update package\n",
  "GitPerseus_aarch64.app.tar.gz.sig": "fake signature\n",
  "latest.json": "{}\n",
};

/** A folder holding `files` (name: contents). */
function assetsFolder(files: Record<string, string> = ASSETS): string {
  const dir = tempDir();
  for (const [name, body] of Object.entries(files)) writeFileSync(join(dir, name), body);
  return dir;
}

/** Runs the script with `args`. */
function run(...args: string[]) {
  return spawnSync(process.execPath, [script, ...args], { encoding: "utf8" });
}

/** The SHA-256 of a text, lower-case hex. */
function sha(text: string): string {
  return createHash("sha256").update(text).digest("hex");
}

/** Every file under `dir`, as sorted relative paths. */
function tree(dir: string): string[] {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => join(e.parentPath, e.name).slice(dir.length + 1).split("\\").join("/"))
    .sort();
}

const setupSha = sha(ASSETS["GitPerseus_0.2.1_x64-setup.exe"]);

test("it writes the sums, the Scoop manifest, the three winget files and the notes, and nothing else", () => {
  const out = tempDir();
  const result = run("0.2.1", assetsFolder(), out);
  expect(result.stderr).toBe("");
  expect(result.status).toBe(0);
  expect(tree(out)).toEqual([
    "SHA256SUMS",
    "perseus.json",
    "release-notes.md",
    "winget/BabbageSoftware.GitPerseus.installer.yaml",
    "winget/BabbageSoftware.GitPerseus.locale.en-US.yaml",
    "winget/BabbageSoftware.GitPerseus.yaml",
  ]);
});

test("SHA256SUMS holds the installers and packages only, sorted by name, with sums that match the files", () => {
  const assets = assetsFolder();
  const out = tempDir();
  expect(run("0.2.1", assets, out).status).toBe(0);
  const text = readFileSync(join(out, "SHA256SUMS"), "utf8");
  const names = ["GitPerseus_0.2.1_aarch64.dmg", "GitPerseus_0.2.1_x64-setup.exe", "GitPerseus_aarch64.app.tar.gz"];
  expect(text).toBe(names.map((n) => `${sha(ASSETS[n])}  ${n}\n`).join(""));
  // Recomputed from the files on disk, not from the fixture's strings.
  for (const line of text.trimEnd().split("\n")) {
    const [sum, name] = line.split("  ");
    expect(createHash("sha256").update(readFileSync(join(assets, name))).digest("hex")).toBe(sum);
  }
});

test("shasum -c accepts SHA256SUMS beside the assets", { skip: process.platform === "win32" }, () => {
  const assets = assetsFolder();
  const out = tempDir();
  expect(run("0.2.1", assets, out).status).toBe(0);
  const check = spawnSync("shasum", ["-a", "256", "-c", join(out, "SHA256SUMS")], { cwd: assets, encoding: "utf8" });
  expect(check.status).toBe(0);
  expect(check.stdout.trim().split("\n")).toHaveLength(3);
});

test("the winget version manifest is exact", () => {
  const out = tempDir();
  expect(run("0.2.1", assetsFolder(), out).status).toBe(0);
  expect(readFileSync(join(out, "winget/BabbageSoftware.GitPerseus.yaml"), "utf8")).toBe(
    `# Written by scripts/release-files.mjs for GitPerseus 0.2.1.
# yaml-language-server: $schema=https://aka.ms/winget-manifest.version.1.6.0.schema.json
PackageIdentifier: "BabbageSoftware.GitPerseus"
PackageVersion: "0.2.1"
DefaultLocale: "en-US"
ManifestType: "version"
ManifestVersion: "1.6.0"
`,
  );
});

test("the winget installer manifest is exact, with the versioned address and the upper-case sum", () => {
  const out = tempDir();
  expect(run("0.2.1", assetsFolder(), out).status).toBe(0);
  expect(readFileSync(join(out, "winget/BabbageSoftware.GitPerseus.installer.yaml"), "utf8")).toBe(
    `# Written by scripts/release-files.mjs for GitPerseus 0.2.1.
# yaml-language-server: $schema=https://aka.ms/winget-manifest.installer.1.6.0.schema.json
PackageIdentifier: "BabbageSoftware.GitPerseus"
PackageVersion: "0.2.1"
MinimumOSVersion: "10.0.17763.0"
InstallerType: "nullsoft"
Scope: "user"
InstallModes:
- "interactive"
- "silent"
- "silentWithProgress"
UpgradeBehavior: "install"
ProductCode: "GitPerseus"
AppsAndFeaturesEntries:
- DisplayName: "GitPerseus"
  Publisher: "BabbageSoftware"
  ProductCode: "GitPerseus"
Installers:
- Architecture: "x64"
  InstallerUrl: "https://github.com/BabbageSoftware/perseus/releases/download/v0.2.1/GitPerseus_0.2.1_x64-setup.exe"
  InstallerSha256: "${setupSha.toUpperCase()}"
ManifestType: "installer"
ManifestVersion: "1.6.0"
`,
  );
});

test("the winget locale manifest is exact", () => {
  const out = tempDir();
  expect(run("0.2.1", assetsFolder(), out).status).toBe(0);
  expect(readFileSync(join(out, "winget/BabbageSoftware.GitPerseus.locale.en-US.yaml"), "utf8")).toBe(
    `# Written by scripts/release-files.mjs for GitPerseus 0.2.1.
# yaml-language-server: $schema=https://aka.ms/winget-manifest.defaultLocale.1.6.0.schema.json
PackageIdentifier: "BabbageSoftware.GitPerseus"
PackageVersion: "0.2.1"
PackageLocale: "en-US"
Publisher: "BabbageSoftware"
PublisherUrl: "https://github.com/BabbageSoftware"
PublisherSupportUrl: "https://github.com/BabbageSoftware/perseus/issues"
PackageName: "GitPerseus"
PackageUrl: "https://github.com/BabbageSoftware/perseus"
License: "MIT"
LicenseUrl: "https://github.com/BabbageSoftware/perseus/blob/main/LICENSE"
ShortDescription: "A quick desktop Git client, with a Rust core, that runs your own Git."
Tags:
- "git"
- "git-client"
- "git-gui"
- "version-control"
- "tauri"
ReleaseNotesUrl: "https://github.com/BabbageSoftware/perseus/releases/tag/v0.2.1"
ManifestType: "defaultLocale"
ManifestVersion: "1.6.0"
`,
  );
});

test("the Scoop manifest is exact", () => {
  const out = tempDir();
  expect(run("0.2.1", assetsFolder(), out).status).toBe(0);
  const text = readFileSync(join(out, "perseus.json"), "utf8");
  expect(text.endsWith("}\n")).toBe(true);
  expect(JSON.parse(text)).toEqual({
    version: "0.2.1",
    description: "A quick desktop Git client, with a Rust core, that runs your own Git.",
    homepage: "https://github.com/BabbageSoftware/perseus",
    license: "MIT",
    notes: [
      "GitPerseus's own installer put it in its own folder (normally %LOCALAPPDATA%\\GitPerseus, not Scoop's), with a Start menu shortcut and a desktop shortcut.",
      "GitPerseus updates itself, so the version Scoop lists can be older than the one installed.",
      "`scoop uninstall perseus` and `scoop update perseus` run GitPerseus's own uninstaller, which closes a running GitPerseus.",
    ],
    architecture: {
      "64bit": {
        url: "https://github.com/BabbageSoftware/perseus/releases/download/v0.2.1/GitPerseus_0.2.1_x64-setup.exe#/setup.exe",
        hash: setupSha,
      },
    },
    installer: {
      script: [
        "$setup = Join-Path $dir 'setup.exe'",
        "$process = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru",
        'if ($process.ExitCode -ne 0) { throw "The GitPerseus installer ended with exit code $($process.ExitCode). Quit GitPerseus, then try again." }',
      ],
    },
    uninstaller: {
      script: [
        "$key = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\GitPerseus'",
        "$installDir = (Get-ItemProperty -LiteralPath $key -Name InstallLocation -ErrorAction SilentlyContinue).InstallLocation",
        "if ($installDir) { $installDir = $installDir.Trim('\"') } else { $installDir = Join-Path $env:LOCALAPPDATA 'GitPerseus' }",
        "$uninstaller = Join-Path $installDir 'uninstall.exe'",
        "if (Test-Path -LiteralPath $uninstaller) {",
        "    $process = Start-Process -FilePath $uninstaller -ArgumentList '/S', \"_?=$installDir\" -Wait -PassThru",
        `    if ($process.ExitCode -ne 0) { throw "GitPerseus's uninstaller ended with exit code $($process.ExitCode), and GitPerseus is still installed. Quit GitPerseus, then try again." }`,
        "    Remove-Item -LiteralPath $uninstaller -Force -ErrorAction SilentlyContinue",
        "    Remove-Item -LiteralPath $installDir -ErrorAction SilentlyContinue",
        "}",
      ],
    },
    checkver: { github: "https://github.com/BabbageSoftware/perseus" },
    autoupdate: {
      architecture: {
        "64bit": {
          url: "https://github.com/BabbageSoftware/perseus/releases/download/v$version/GitPerseus_$version_x64-setup.exe#/setup.exe",
        },
      },
    },
  });
});

test("the notes say how to install and verify on each system, and end with the usual line", () => {
  const out = tempDir();
  expect(run("0.2.1", assetsFolder(), out).status).toBe(0);
  const notes = readFileSync(join(out, "release-notes.md"), "utf8");
  for (const part of [
    "winget install BabbageSoftware.GitPerseus",
    "scoop install https://github.com/BabbageSoftware/perseus/releases/latest/download/perseus.json",
    "https://github.com/BabbageSoftware/perseus/releases/download/v0.2.1/GitPerseus_0.2.1_x64-setup.exe",
    "curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh | sh",
    "https://github.com/BabbageSoftware/perseus/releases/download/v0.2.1/GitPerseus_0.2.1_aarch64.dmg",
    "shasum -a 256 -c SHA256SUMS",
    "gh attestation verify <file> -R BabbageSoftware/perseus",
  ]) {
    expect(notes).toContain(part);
  }
  expect(notes.endsWith("See the commits since the last release.\n")).toBe(true);
});

test("two runs over the same assets write the same bytes", () => {
  const assets = assetsFolder();
  const [a, b] = [tempDir(), tempDir()];
  expect(run("0.2.1", assets, a).status).toBe(0);
  expect(run("0.2.1", assets, b).status).toBe(0);
  for (const path of tree(a)) expect(readFileSync(join(b, path))).toEqual(readFileSync(join(a, path)));
});

test("a version that is not N.N.N is refused", () => {
  for (const version of ["v0.2.1", "0.2", "0.2.1-beta", ""]) {
    const result = run(version, assetsFolder(), tempDir());
    expect(result.status).toBe(1);
    expect(result.stderr).toContain("the version must be N.N.N");
  }
});

test("a missing asset is refused by name, and nothing is written", () => {
  for (const name of ["GitPerseus_0.2.1_x64-setup.exe", "GitPerseus_0.2.1_aarch64.dmg", "GitPerseus_aarch64.app.tar.gz"]) {
    const files = { ...ASSETS };
    delete files[name];
    const out = tempDir();
    const result = run("0.2.1", assetsFolder(files), out);
    expect(result.status).toBe(1);
    expect(result.stderr).toContain(`${name} is missing`);
    expect(tree(out)).toEqual([]);
  }
});

test("assets of another version are refused: the version given must be the assets' one", () => {
  const result = run("0.2.2", assetsFolder(), tempDir());
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("unexpected Windows setup beside GitPerseus_0.2.2_x64-setup.exe: GitPerseus_0.2.1_x64-setup.exe");
});

test("a second asset of the same kind is refused", () => {
  const result = run("0.2.1", assetsFolder({ ...ASSETS, "GitPerseus_0.2.0_aarch64.dmg": "old\n" }), tempDir());
  expect(result.status).toBe(1);
  expect(result.stderr).toContain("unexpected Mac disk image beside GitPerseus_0.2.1_aarch64.dmg: GitPerseus_0.2.0_aarch64.dmg");
});

test("a missing assets folder and a wrong argument count are refused", () => {
  const missing = run("0.2.1", join(tempDir(), "nowhere"), tempDir());
  expect(missing.status).toBe(1);
  expect(missing.stderr).toContain("cannot read the assets folder");
  const usage = run("0.2.1");
  expect(usage.status).toBe(2);
  expect(usage.stderr).toContain("usage:");
});

test("every winget value is quoted, so a description with `: `, ` #` or quotes reads back unchanged", () => {
  const description = 'Fast: really # not a comment, "quoted" and \\ back-slashed';
  const files = winget("0.2.1", { name: "GitPerseus_0.2.1_x64-setup.exe", sha256: "ab".repeat(32) }, description);
  const locale = files["BabbageSoftware.GitPerseus.locale.en-US.yaml"];
  const line = locale.split("\n").find((l) => l.startsWith("ShortDescription: "));
  expect(line).toBe(`ShortDescription: ${yamlString(description)}`);
  expect(JSON.parse(line!.slice("ShortDescription: ".length))).toBe(description);
  // Every line but comments and keys that open a list or map holds one double-quoted value.
  for (const text of Object.values(files)) {
    for (const l of text.trimEnd().split("\n")) {
      if (l.startsWith("#") || /^[A-Za-z]+:$/.test(l)) continue;
      expect(l).toMatch(/^(- |  )?([A-Za-z0-9]+: )?"(?:[^"\\]|\\.)*"$/);
    }
  }
});

test("the winget publisher is BabbageSoftware, the publisher the installer registers in Apps & features too", () => {
  const files = winget("0.2.1", { name: "GitPerseus_0.2.1_x64-setup.exe", sha256: "ab".repeat(32) }, "d");
  expect(files["BabbageSoftware.GitPerseus.locale.en-US.yaml"].split("\n")).toContain('Publisher: "BabbageSoftware"');
  expect(files["BabbageSoftware.GitPerseus.installer.yaml"].split("\n")).toContain('  Publisher: "BabbageSoftware"');
});
