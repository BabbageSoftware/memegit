/**
 * Tests for `scripts/check-windows-exe.mjs`, which checks a built Windows `perseus.exe`'s
 * stack reserve and its largest stack frames. Each test builds a small PE file in memory: a
 * header with a given stack reserve, and a `.text` section holding MSVC's stack probe and
 * `mov eax, imm32; call probe` sequences that ask it for given frames. Some run the script with
 * Node over such a file written under the repository's ignored `target/`; the others call its
 * checks directly. No test reads a real executable.
 */
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, expect, test } from "vitest";
import { checkExe, MSVC_CHKSTK, probeFrames, readPe } from "./check-windows-exe.mjs";

const repo = join(import.meta.dirname, "..");
const script = join(import.meta.dirname, "check-windows-exe.mjs");
const scratch: string[] = [];

/** A new empty folder under the repository's `target/`, removed after the tests. */
function tempDir(): string {
  mkdirSync(join(repo, "target"), { recursive: true });
  const dir = mkdtempSync(join(repo, "target", "check-windows-exe-test-"));
  scratch.push(dir);
  return dir;
}

afterAll(() => {
  for (const dir of scratch) rmSync(dir, { recursive: true, force: true });
});

const MiB = 1024 * 1024;
const KiB = 1024;
/** Where `.text` is loaded and where its bytes are in the file. */
const TEXT_RVA = 0x1000;
const TEXT_RAW = 0x200;

/** What goes in the synthetic file: its stack reserve, its form, and its code. */
type Shape = { reserve: number; pe32?: boolean; text: Buffer };

/**
 * A PE file: a DOS header pointing at the PE header at 0x40, a COFF header for x64 with one
 * section, an optional header (PE32+, or PE32 with `pe32`) holding `reserve`, and the `.text`
 * section at file offset 0x200, loaded at 0x1000.
 */
function pe({ reserve, pe32 = false, text }: Shape): Buffer {
  const optionalSize = pe32 ? 224 : 240;
  const buf = Buffer.alloc(TEXT_RAW + text.length);
  buf.write("MZ", 0, "latin1");
  buf.writeUInt32LE(0x40, 0x3c);
  buf.writeUInt32LE(0x00004550, 0x40);
  buf.writeUInt16LE(pe32 ? 0x14c : 0x8664, 0x44);
  buf.writeUInt16LE(1, 0x46);
  buf.writeUInt16LE(optionalSize, 0x54);
  const optional = 0x58;
  buf.writeUInt16LE(pe32 ? 0x10b : 0x20b, optional);
  if (pe32) buf.writeUInt32LE(reserve, optional + 72);
  else buf.writeBigUInt64LE(BigInt(reserve), optional + 72);
  const section = optional + optionalSize;
  buf.write(".text", section, "latin1");
  buf.writeUInt32LE(text.length, section + 8);
  buf.writeUInt32LE(TEXT_RVA, section + 12);
  buf.writeUInt32LE(text.length, section + 16);
  buf.writeUInt32LE(TEXT_RAW, section + 20);
  text.copy(buf, TEXT_RAW);
  return buf;
}

/**
 * Code: a few filler bytes, then for each frame `mov eax, size; call probe`, then the probe's
 * bytes (and `ret`), so each call's target is the probe. Without `probe`, the calls go to
 * bytes that are not the probe.
 */
function code(frames: number[], probe = true): Buffer {
  const calls = Buffer.alloc(16 + frames.length * 10, 0x90);
  const probeAt = calls.length;
  frames.forEach((size, k) => {
    const at = 16 + k * 10;
    calls[at] = 0xb8;
    calls.writeUInt32LE(size, at + 1);
    calls[at + 5] = 0xe8;
    calls.writeInt32LE(probeAt - (at + 10), at + 6);
  });
  const body = probe ? Buffer.from(MSVC_CHKSTK) : Buffer.alloc(MSVC_CHKSTK.length, 0xcc);
  return Buffer.concat([calls, body, Buffer.from([0xc3])]);
}

/** Runs the script on `bytes`, written to a file. */
function runOn(bytes: Buffer) {
  const file = join(tempDir(), "perseus.exe");
  writeFileSync(file, bytes);
  return spawnSync(process.execPath, [script, file], { encoding: "utf8" });
}

test("an 8 MiB reserve and small frames pass, with the five largest frames listed largest first", () => {
  const result = runOn(pe({ reserve: 8 * MiB, text: code([4096, 70 * KiB, 12 * KiB, 256 * KiB, 9000, 8192, 20 * KiB]) }));
  expect(result.stderr).toBe("");
  expect(result.status).toBe(0);
  expect(result.stdout).toBe(
    [
      "ok: stack reserve 8388608 bytes (8.0 MiB)",
      "stack probe at RVA 0x1056, called with an immediate size 7 times; the largest frames:",
      "  262144 bytes (256.0 KiB) at RVA 0x1033",
      "  71680 bytes (70.0 KiB) at RVA 0x101f",
      "  20480 bytes (20.0 KiB) at RVA 0x1051",
      "  12288 bytes (12.0 KiB) at RVA 0x1029",
      "  9000 bytes (8.8 KiB) at RVA 0x103d",
      "ok: no frame over 262144 bytes (256.0 KiB)",
      "",
    ].join("\n"),
  );
});

test("a 1 MiB reserve fails", () => {
  const result = runOn(pe({ reserve: MiB, text: code([4096]) }));
  expect(result.status).toBe(1);
  expect(result.stdout).toContain("FAILED: stack reserve 1048576 bytes (1.0 MiB), under 8388608 bytes (8.0 MiB)\n");
  expect(result.stdout).toContain("ok: no frame over");
});

test("a reserve a byte under 8 MiB fails and one over it passes", () => {
  expect(checkExe(pe({ reserve: 8 * MiB - 1, text: code([]) })).ok).toBe(false);
  expect(checkExe(pe({ reserve: 16 * MiB, text: code([]) })).ok).toBe(true);
});

test("one frame over 256 KiB fails, even with a large reserve", () => {
  const result = runOn(pe({ reserve: 8 * MiB, text: code([4096, 256 * KiB + 1, 1482816]) }));
  expect(result.status).toBe(1);
  expect(result.stdout).toContain("ok: stack reserve");
  expect(result.stdout).toContain("  1482816 bytes (1.4 MiB) at RVA");
  expect(result.stdout).toContain("FAILED: 2 frames over 262144 bytes (256.0 KiB)\n");
});

test("both failures are reported together", () => {
  const { ok, lines } = checkExe(pe({ reserve: MiB, text: code([MiB]) }));
  expect(ok).toBe(false);
  expect(lines.filter((l: string) => l.startsWith("FAILED:"))).toHaveLength(2);
});

test("an x64 file without the probe's bytes fails, saying the pattern needs updating", () => {
  const result = runOn(pe({ reserve: 8 * MiB, text: code([MiB], false) }));
  expect(result.status).toBe(1);
  expect(result.stdout).toBe(
    "ok: stack reserve 8388608 bytes (8.0 MiB)\n" +
      "FAILED: the stack probe (MSVC's x64 __chkstk) was not found, so frame sizes cannot be checked; " +
      "its bytes have changed: update MSVC_CHKSTK in scripts/check-windows-exe.mjs\n",
  );
});

test("--allow-missing-probe turns a missing probe into a notice, and only the reserve decides", () => {
  const file = join(tempDir(), "perseus.exe");
  writeFileSync(file, pe({ reserve: 8 * MiB, text: code([MiB], false) }));
  const passing = spawnSync(process.execPath, [script, "--allow-missing-probe", file], { encoding: "utf8" });
  expect(passing.status).toBe(0);
  expect(passing.stdout).toBe(
    "ok: stack reserve 8388608 bytes (8.0 MiB)\nnotice: the stack probe (MSVC's x64 __chkstk) was not found; frame sizes not checked\n",
  );
  const small = pe({ reserve: MiB, text: code([MiB], false) });
  expect(checkExe(small, { allowMissingProbe: true }).ok).toBe(false);
  // With the probe present the flag changes nothing: a large frame still fails.
  writeFileSync(file, pe({ reserve: 8 * MiB, text: code([MiB]) }));
  const large = spawnSync(process.execPath, [script, file, "--allow-missing-probe"], { encoding: "utf8" });
  expect(large.status).toBe(1);
  expect(large.stdout).toContain("FAILED: 1 frames over");
});

test("a call to the probe not preceded by mov eax, imm32, or a mov before another call, is not a frame", () => {
  const text = code([300 * KiB, 8192]);
  // The first sequence's `mov eax` becomes `mov ecx` (b9): its call still goes to the probe.
  text[16] = 0xb9;
  // The second sequence's call goes one byte past the probe.
  text.writeInt32LE(text.readInt32LE(16 + 10 + 6) + 1, 16 + 10 + 6);
  expect(probeFrames(pe({ reserve: 8 * MiB, text })).frames).toEqual([]);
});

test("a PE32 file's reserve is read, and its frames are not checked", () => {
  const file = pe({ reserve: 8 * MiB, pe32: true, text: code([MiB]) });
  expect(readPe(file).stackReserve).toBe(8 * MiB);
  expect(checkExe(file)).toEqual({
    ok: true,
    lines: [
      "ok: stack reserve 8388608 bytes (8.0 MiB)",
      "notice: the stack probe (MSVC's x64 __chkstk) was not found; frame sizes not checked",
    ],
  });
});

test("a file that is not a PE file is refused", () => {
  const notMz = runOn(Buffer.from("#!/bin/sh\necho hello\n"));
  expect(notMz.status).toBe(1);
  expect(notMz.stdout).toBe("");
  expect(notMz.stderr).toBe("check-windows-exe: not a Windows executable (no MZ header)\n");
  const noSignature = pe({ reserve: 8 * MiB, text: code([]) });
  noSignature.write("XX", 0x40, "latin1");
  expect(runOn(noSignature).stderr).toBe("check-windows-exe: not a Windows executable (no PE signature)\n");
});

test("a file cut short is refused, wherever it is cut", () => {
  const whole = pe({ reserve: 8 * MiB, text: code([4096]) });
  for (const length of [0x3e, 0x50, 0x80, 0x160, TEXT_RAW + 4]) {
    const cut = whole.subarray(0, length);
    if (length === 0x3e) {
      expect(() => readPe(cut)).toThrow(/cut short \(the PE header's offset/);
    }
    const result = runOn(Buffer.from(cut));
    expect(result.status).toBe(1);
    expect(result.stdout).toBe("");
    expect(result.stderr).toMatch(/^check-windows-exe: the file is cut short \(.* is past its end\)\n$/);
  }
});

test("a missing file and a wrong command line are refused", () => {
  const missing = spawnSync(process.execPath, [script, join(tempDir(), "nothing.exe")], { encoding: "utf8" });
  expect(missing.status).toBe(1);
  expect(missing.stderr).toMatch(/^check-windows-exe: cannot read /);
  const usage = spawnSync(process.execPath, [script], { encoding: "utf8" });
  expect(usage.status).toBe(2);
  expect(usage.stderr).toBe("usage: node scripts/check-windows-exe.mjs [--allow-missing-probe] <path to perseus.exe>\n");
  expect(spawnSync(process.execPath, [script, "--allow-missing-probe"], { encoding: "utf8" }).status).toBe(2);
  expect(spawnSync(process.execPath, [script, "--other", "x.exe"], { encoding: "utf8" }).status).toBe(2);
});
