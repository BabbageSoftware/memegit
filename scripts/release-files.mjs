#!/usr/bin/env node
/**
 * Writes the files a release carries beside its installers, from the installers themselves:
 *
 * - `SHA256SUMS`: the SHA-256 of each installer and update package, in the format
 *   `shasum -a 256 -c` reads, sorted by name. The `.sig` files and `latest.json` are left
 *   out: they are checked by the updater, not by a person.
 * - `perseus.json`: a Scoop manifest, installable by address
 *   (`scoop install https://github.com/BabbageSoftware/perseus/releases/latest/download/perseus.json`).
 * - `winget/`: the three-file manifest set for winget's community repository, package
 *   `BabbageSoftware.GitPerseus`. A person submits it (docs/develop/releasing.md).
 * - `release-notes.md`: the release's body, which the workflow sets with `gh release edit`.
 *   It is written here so a test can read it; it is not uploaded as an asset.
 *
 * The release workflow (.github/workflows/release.yml, job `publish`) runs it over the
 * draft release's downloaded assets before the release is made public.
 *
 * Usage: node scripts/release-files.mjs <version> <assets folder> <output folder>
 *
 * <version> is N.N.N (no `v`). The assets folder must hold exactly one Windows setup, one
 * disk image and one Mac update package, named as this version's are; other files (the
 * `.sig` files, `latest.json`) are ignored. Nothing is fetched from the network, and the
 * same inputs always give the same bytes. Exit status 1, with one line on stderr, when an
 * input is refused.
 */
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

// The release workflow's first step refuses any other repository (release.yml).
export const REPO = "https://github.com/BabbageSoftware/perseus";
const PACKAGE_ID = "BabbageSoftware.GitPerseus";
// A schema version every current winget client reads; a newer one can be used when the
// manifest is submitted (docs/develop/releasing.md).
const MANIFEST_VERSION = "1.6.0";
// The README's tagline, without "for Windows and macOS": the packages below are Windows ones.
const DESCRIPTION = "A quick desktop Git client, with a Rust core, that runs your own Git.";

/** A refused input: its message is the one line printed. */
class Refused extends Error {}

/** The three assets this script reads, by kind: the name each must have and the pattern that finds a stray one of the same kind. */
function expectedAssets(version) {
  return [
    { kind: "Windows setup", name: `GitPerseus_${version}_x64-setup.exe`, like: /-setup\.exe$/ },
    { kind: "Mac disk image", name: `GitPerseus_${version}_aarch64.dmg`, like: /\.dmg$/ },
    // The updater's package has no version in its name (tauri-action names it so).
    { kind: "Mac update package", name: "GitPerseus_aarch64.app.tar.gz", like: /\.app\.tar\.gz$/ },
  ];
}

/** The SHA-256 of a file, lower-case hex. */
function sha256(path) {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

/**
 * The assets folder's files checked against the expected three: each present, as a file, and
 * no other file of the same kind beside it (a stale version's setup, say), so the sums and
 * manifests can only describe this version. Returns them with their sums, sorted by name.
 */
function readAssets(version, folder) {
  let names;
  try {
    names = readdirSync(folder);
  } catch {
    throw new Refused(`release-files: cannot read the assets folder ${folder}`);
  }
  const assets = [];
  for (const asset of expectedAssets(version)) {
    const strays = names.filter((n) => asset.like.test(n) && n !== asset.name);
    if (strays.length > 0) {
      throw new Refused(`release-files: unexpected ${asset.kind} beside ${asset.name}: ${strays.sort().join(", ")}`);
    }
    if (!names.includes(asset.name)) {
      throw new Refused(`release-files: the ${asset.kind} ${asset.name} is missing from ${folder}`);
    }
    const path = join(folder, asset.name);
    if (!statSync(path).isFile()) throw new Refused(`release-files: ${asset.name} is not a file`);
    assets.push({ ...asset, sha256: sha256(path) });
  }
  return assets.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

/** `SHA256SUMS`: two spaces between sum and name, as `shasum -a 256` writes it. */
function sums(assets) {
  return assets.map((a) => `${a.sha256}  ${a.name}\n`).join("");
}

/** The header of each winget file: what wrote it, and the schema an editor checks it against. */
function wingetHeader(version, schema) {
  return (
    `# Written by scripts/release-files.mjs for GitPerseus ${version}.\n` +
    `# yaml-language-server: $schema=https://aka.ms/winget-manifest.${schema}.${MANIFEST_VERSION}.schema.json\n`
  );
}

/**
 * A YAML scalar for `value`: a JSON string, which YAML reads as the same string whatever it
 * holds, so a `: ` or ` #` in a description cannot change the file's meaning.
 */
export function yamlString(value) {
  return JSON.stringify(String(value));
}

/**
 * The winget manifest set, by file name. Every value is quoted (`yamlString`). `description`
 * is a parameter so a test can pass one that would break an unquoted file.
 */
export function winget(version, setup, description = DESCRIPTION) {
  const q = yamlString;
  const url = `${REPO}/releases/download/v${version}/${setup.name}`;
  return {
    [`${PACKAGE_ID}.yaml`]:
      wingetHeader(version, "version") +
      `PackageIdentifier: ${q(PACKAGE_ID)}\n` +
      `PackageVersion: ${q(version)}\n` +
      `DefaultLocale: ${q("en-US")}\n` +
      `ManifestType: ${q("version")}\n` +
      `ManifestVersion: ${q(MANIFEST_VERSION)}\n`,
    // The installer is Tauri's NSIS one, per user (tauri.windows.conf.json). Its entry in
    // Apps & features is the key `GitPerseus` with Publisher `BabbageSoftware`: Tauri's template
    // names the key after the product and the publisher after `bundle.publisher`
    // (tauri.conf.json). Naming them lets winget match an installed copy.
    [`${PACKAGE_ID}.installer.yaml`]:
      wingetHeader(version, "installer") +
      `PackageIdentifier: ${q(PACKAGE_ID)}\n` +
      `PackageVersion: ${q(version)}\n` +
      `MinimumOSVersion: ${q("10.0.17763.0")}\n` +
      `InstallerType: ${q("nullsoft")}\n` +
      `Scope: ${q("user")}\n` +
      `InstallModes:\n` +
      `- ${q("interactive")}\n` +
      `- ${q("silent")}\n` +
      `- ${q("silentWithProgress")}\n` +
      `UpgradeBehavior: ${q("install")}\n` +
      `ProductCode: ${q("GitPerseus")}\n` +
      `AppsAndFeaturesEntries:\n` +
      `- DisplayName: ${q("GitPerseus")}\n` +
      `  Publisher: ${q("BabbageSoftware")}\n` +
      `  ProductCode: ${q("GitPerseus")}\n` +
      `Installers:\n` +
      `- Architecture: ${q("x64")}\n` +
      `  InstallerUrl: ${q(url)}\n` +
      `  InstallerSha256: ${q(setup.sha256.toUpperCase())}\n` +
      `ManifestType: ${q("installer")}\n` +
      `ManifestVersion: ${q(MANIFEST_VERSION)}\n`,
    [`${PACKAGE_ID}.locale.en-US.yaml`]:
      wingetHeader(version, "defaultLocale") +
      `PackageIdentifier: ${q(PACKAGE_ID)}\n` +
      `PackageVersion: ${q(version)}\n` +
      `PackageLocale: ${q("en-US")}\n` +
      `Publisher: ${q("BabbageSoftware")}\n` +
      `PublisherUrl: ${q("https://github.com/BabbageSoftware")}\n` +
      `PublisherSupportUrl: ${q(`${REPO}/issues`)}\n` +
      `PackageName: ${q("GitPerseus")}\n` +
      `PackageUrl: ${q(REPO)}\n` +
      `License: ${q("MIT")}\n` +
      `LicenseUrl: ${q(`${REPO}/blob/main/LICENSE`)}\n` +
      `ShortDescription: ${q(description)}\n` +
      `Tags:\n` +
      ["git", "git-client", "git-gui", "version-control", "tauri"].map((t) => `- ${q(t)}\n`).join("") +
      `ReleaseNotesUrl: ${q(`${REPO}/releases/tag/v${version}`)}\n` +
      `ManifestType: ${q("defaultLocale")}\n` +
      `ManifestVersion: ${q(MANIFEST_VERSION)}\n`,
  };
}

/**
 * The PowerShell lines that find GitPerseus's own install folder: the one its uninstall entry
 * names (the person may have chosen another at an earlier interactive install), else the
 * default of Tauri's per-user NSIS template, `%LOCALAPPDATA%\GitPerseus`.
 */
const FIND_INSTALL_DIR = [
  "$key = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\GitPerseus'",
  "$installDir = (Get-ItemProperty -LiteralPath $key -Name InstallLocation -ErrorAction SilentlyContinue).InstallLocation",
  "if ($installDir) { $installDir = $installDir.Trim('\"') } else { $installDir = Join-Path $env:LOCALAPPDATA 'GitPerseus' }",
];

/**
 * The Scoop manifest. Scoop downloads the setup (renamed `setup.exe` by the `#/` suffix)
 * and the installer script runs it silently; the app lands in its own per-user folder, so
 * uninstalling runs the app's own uninstaller. It is run in place (`_?=`) so the wait
 * covers the whole uninstall, as Tauri's installer does when it replaces an older copy;
 * run so, it cannot delete itself, which the script does, but only after an uninstall that
 * succeeded: a failed one (a GitPerseus it could not close, say) leaves the app in place, and
 * its uninstaller with it. Scoop runs this uninstaller before each `scoop update` too.
 */
function scoop(version, setup) {
  const url = (v) => `${REPO}/releases/download/v${v}/GitPerseus_${v}_x64-setup.exe#/setup.exe`;
  const manifest = {
    version,
    description: DESCRIPTION,
    homepage: REPO,
    license: "MIT",
    notes: [
      "GitPerseus's own installer put it in its own folder (normally %LOCALAPPDATA%\\GitPerseus, not Scoop's), with a Start menu shortcut and a desktop shortcut.",
      "GitPerseus updates itself, so the version Scoop lists can be older than the one installed.",
      "`scoop uninstall perseus` and `scoop update perseus` run GitPerseus's own uninstaller, which closes a running GitPerseus.",
    ],
    architecture: { "64bit": { url: url(version), hash: setup.sha256 } },
    installer: {
      script: [
        "$setup = Join-Path $dir 'setup.exe'",
        "$process = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru",
        "if ($process.ExitCode -ne 0) { throw \"The GitPerseus installer ended with exit code $($process.ExitCode). Quit GitPerseus, then try again.\" }",
      ],
    },
    uninstaller: {
      script: [
        ...FIND_INSTALL_DIR,
        "$uninstaller = Join-Path $installDir 'uninstall.exe'",
        "if (Test-Path -LiteralPath $uninstaller) {",
        "    $process = Start-Process -FilePath $uninstaller -ArgumentList '/S', \"_?=$installDir\" -Wait -PassThru",
        "    if ($process.ExitCode -ne 0) { throw \"GitPerseus's uninstaller ended with exit code $($process.ExitCode), and GitPerseus is still installed. Quit GitPerseus, then try again.\" }",
        "    Remove-Item -LiteralPath $uninstaller -Force -ErrorAction SilentlyContinue",
        "    Remove-Item -LiteralPath $installDir -ErrorAction SilentlyContinue",
        "}",
      ],
    },
    checkver: { github: REPO },
    autoupdate: { architecture: { "64bit": { url: url("$version") } } },
  };
  return JSON.stringify(manifest, null, 2) + "\n";
}

/** The release's body: how to install on each system, how to check a download. */
function releaseNotes(version) {
  const base = `${REPO}/releases/download/v${version}`;
  return `## Install

**Windows 10 or 11 (x64)**

- winget (once the package is accepted into winget's community repository): \`winget install BabbageSoftware.GitPerseus\`
- Scoop: \`scoop install ${REPO}/releases/latest/download/perseus.json\`
- Or run [GitPerseus_${version}_x64-setup.exe](${base}/GitPerseus_${version}_x64-setup.exe). SmartScreen warns about an unknown publisher the first time: choose **More info**, then **Run anyway**.

**macOS 13.3 or later on Apple silicon**

- In Terminal: \`curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh | sh\` (read it first at that address). It checks the download against this release's \`SHA256SUMS\` and checks the app's ad-hoc code seal, which catches a damaged or altered download, then installs GitPerseus in Applications.
- Or open [GitPerseus_${version}_aarch64.dmg](${base}/GitPerseus_${version}_aarch64.dmg) and drag GitPerseus into Applications. At the first open, choose **Open Anyway** in System Settings → Privacy & Security.

GitPerseus updates itself after that.

## Verify a download

- Checksums: download \`SHA256SUMS\` beside the file, then \`shasum -a 256 -c SHA256SUMS --ignore-missing\`.
- Build provenance: \`gh attestation verify <file> -R BabbageSoftware/perseus\` shows the file was built by this repository's release workflow; this is the check that ties a file to this repository.

See the commits since the last release.
`;
}

/**
 * Checks the inputs, then writes every file under `out` (created if missing). Returns the
 * paths written, relative to `out`.
 */
function writeReleaseFiles(version, assetsFolder, out) {
  if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
    throw new Refused(`release-files: the version must be N.N.N (no "v"), not ${JSON.stringify(version ?? "")}`);
  }
  const assets = readAssets(version, assetsFolder);
  const setup = assets.find((a) => a.kind === "Windows setup");
  const files = {
    SHA256SUMS: sums(assets),
    "perseus.json": scoop(version, setup),
    "release-notes.md": releaseNotes(version),
  };
  for (const [name, text] of Object.entries(winget(version, setup))) files[`winget/${name}`] = text;
  mkdirSync(join(out, "winget"), { recursive: true });
  for (const [name, text] of Object.entries(files)) writeFileSync(join(out, name), text);
  return Object.keys(files);
}

/** The command line: three arguments, one line per file written, or one line saying what was refused. */
function main(args) {
  if (args.length !== 3) {
    console.error("usage: node scripts/release-files.mjs <version> <assets folder> <output folder>");
    return 2;
  }
  try {
    for (const name of writeReleaseFiles(args[0], args[1], args[2])) console.log(`wrote ${join(args[2], name)}`);
    return 0;
  } catch (error) {
    if (error instanceof Refused) {
      console.error(error.message);
      return 1;
    }
    throw error;
  }
}

// Run as a command, not when a test imports `winget` or `yamlString`.
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = main(process.argv.slice(2));
}
