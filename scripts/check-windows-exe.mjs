#!/usr/bin/env node
/**
 * Checks the stack of a built Windows `perseus.exe`, which this Mac cannot run:
 *
 * - its main thread's stack reserve (`SizeOfStackReserve` in the PE optional header) must be
 *   at least 8 MiB, what `src-tauri/build.rs` links it with (the linker's default is 1 MiB,
 *   which 0.2.2 overflowed);
 * - the largest stack frames its functions ask for, read from the code: a function whose frame
 *   is a page or more calls the stack probe (`__chkstk`) with the size in `eax`, as
 *   `mov eax, imm32; call __chkstk`. The five largest are listed, and one over 256 KiB fails the
 *   check: a frame that size means a future of hundreds of kilobytes built on the stack, which
 *   the clippy lint `large_futures` should have refused (docs/develop/checks.md).
 *
 * The probe is found by its code bytes (MSVC's x64 `__chkstk`, which reads the stack limit
 * from `gs:[0x10]`). In a 64-bit x64 file, not finding them fails the check: the frames could
 * not be checked, and that is the check that catches a future grown back. It means the probe's
 * bytes changed (a new MSVC on the build machine): update `MSVC_CHKSTK` below. Until then
 * `--allow-missing-probe` turns that failure into a notice, for a local run; the release
 * workflow and check.ps1 never pass it. In any other file (32-bit, another machine) a notice
 * says the frames were not checked, and only the reserve decides.
 *
 * The release workflow (.github/workflows/release.yml, Windows build) runs it on the exe the
 * build left behind; scripts/windows/check.ps1 runs it after a `-Bundle` build.
 *
 * Usage: node scripts/check-windows-exe.mjs [--allow-missing-probe] <path to perseus.exe>
 *
 * Reads the file only. Exit status 0 when both checks pass, 1 when one fails or the file is
 * refused (not a PE file, or cut short), 2 for a wrong command line.
 */
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

/** The smallest stack reserve accepted: the 8 MiB `src-tauri/build.rs` asks for. */
export const MIN_STACK_RESERVE = 8 * 1024 * 1024;
/** The largest stack frame accepted. */
export const MAX_FRAME = 256 * 1024;
/** How many of the largest frames are listed. */
const LISTED_FRAMES = 5;

/**
 * The first bytes of MSVC's x64 `__chkstk` (chkstk.asm): `sub rsp, 10h; mov [rsp], r10;
 * mov [rsp+8], r11; xor r11, r11; lea r10, [rsp+18h]; sub r10, rax; cmovb r10, r11;
 * mov r11, gs:[10h]`. Read from the 0.2.2 release's exe.
 */
export const MSVC_CHKSTK = Uint8Array.from([
  0x48, 0x83, 0xec, 0x10, 0x4c, 0x89, 0x14, 0x24, 0x4c, 0x89, 0x5c, 0x24, 0x08, 0x4d, 0x33, 0xdb,
  0x4c, 0x8d, 0x54, 0x24, 0x18, 0x4c, 0x2b, 0xd0, 0x4d, 0x0f, 0x42, 0xd3, 0x65, 0x4c, 0x8b, 0x1c,
  0x25, 0x10, 0x00, 0x00, 0x00,
]);

/** A refused input: its message is the one line printed. */
class Refused extends Error {}

/** `length` bytes at `offset` must be inside `buf`, else the file is cut short. */
function need(buf, offset, length, what) {
  if (offset < 0 || offset + length > buf.length) {
    throw new Refused(`check-windows-exe: the file is cut short (${what} is past its end)`);
  }
}

/**
 * The parts of a PE file this check reads: the stack reserve, whether it is 64-bit (PE32+),
 * its machine (0x8664 for x64), and the sections (name, address once loaded, and where their bytes are in the file). Refused when
 * `buf` is not a PE file or is cut short.
 */
export function readPe(buf) {
  if (buf.length < 2 || buf[0] !== 0x4d || buf[1] !== 0x5a) {
    throw new Refused("check-windows-exe: not a Windows executable (no MZ header)");
  }
  need(buf, 0x3c, 4, "the PE header's offset");
  const pe = buf.readUInt32LE(0x3c);
  need(buf, pe, 24, "the PE header");
  if (buf.readUInt32LE(pe) !== 0x00004550) {
    throw new Refused("check-windows-exe: not a Windows executable (no PE signature)");
  }
  const machine = buf.readUInt16LE(pe + 4);
  const sectionCount = buf.readUInt16LE(pe + 6);
  const optionalSize = buf.readUInt16LE(pe + 20);
  const optional = pe + 24;
  need(buf, optional, 2, "the optional header");
  const magic = buf.readUInt16LE(optional);
  // SizeOfStackReserve is at offset 72 in both forms: 4 bytes in PE32, 8 in PE32+.
  let stackReserve;
  if (magic === 0x20b) {
    need(buf, optional, 80, "the optional header");
    stackReserve = Number(buf.readBigUInt64LE(optional + 72));
  } else if (magic === 0x10b) {
    need(buf, optional, 76, "the optional header");
    stackReserve = buf.readUInt32LE(optional + 72);
  } else {
    throw new Refused(`check-windows-exe: unknown optional header magic 0x${magic.toString(16)}`);
  }
  const table = optional + optionalSize;
  need(buf, table, sectionCount * 40, "the section table");
  const sections = [];
  for (let k = 0; k < sectionCount; k++) {
    const at = table + 40 * k;
    const name = buf.toString("latin1", at, at + 8).replace(/\0+$/, "");
    sections.push({
      name,
      virtualAddress: buf.readUInt32LE(at + 12),
      rawSize: buf.readUInt32LE(at + 16),
      rawOffset: buf.readUInt32LE(at + 20),
    });
  }
  return { is64: magic === 0x20b, machine, stackReserve, sections };
}

/**
 * The frames the code asks the stack probe for: each `mov eax, imm32` directly followed by a
 * `call` to the probe, as `{ size, rva }` (the call's address once loaded), largest first.
 * `probe` is the probe's address once loaded, `null` when it was not found (then no frames).
 */
export function probeFrames(buf) {
  const { is64, sections } = readPe(buf);
  const text = sections.find((s) => s.name === ".text");
  if (!is64 || !text) return { probe: null, frames: [] };
  need(buf, text.rawOffset, text.rawSize, "the .text section");
  const code = buf.subarray(text.rawOffset, text.rawOffset + text.rawSize);
  const probes = new Set();
  for (let at = code.indexOf(MSVC_CHKSTK); at >= 0; at = code.indexOf(MSVC_CHKSTK, at + 1)) {
    probes.add(text.virtualAddress + at);
  }
  if (probes.size === 0) return { probe: null, frames: [] };
  const frames = [];
  for (let at = code.indexOf(0xe8, 5); at >= 0 && at + 5 <= code.length; at = code.indexOf(0xe8, at + 1)) {
    if (code[at - 5] !== 0xb8) continue;
    const next = text.virtualAddress + at + 5;
    if (!probes.has(next + code.readInt32LE(at + 1))) continue;
    frames.push({ size: code.readUInt32LE(at - 4), rva: text.virtualAddress + at });
  }
  frames.sort((a, b) => b.size - a.size || a.rva - b.rva);
  return { probe: Math.min(...probes), frames };
}

/** `n` bytes, with KiB or MiB beside them. */
function bytes(n) {
  return n >= 1024 * 1024 ? `${n} bytes (${(n / 1024 / 1024).toFixed(1)} MiB)` : `${n} bytes (${(n / 1024).toFixed(1)} KiB)`;
}

/** `n` as hex with `0x`. */
function hex(n) {
  return `0x${n.toString(16)}`;
}

/**
 * Both checks over the file's bytes: the lines to print, and whether every check passed.
 * Refused (thrown) when the bytes are not a PE file or are cut short. In a 64-bit x64 file a
 * missing probe fails, unless `allowMissingProbe`.
 */
export function checkExe(buf, { allowMissingProbe = false } = {}) {
  const { stackReserve, is64, machine } = readPe(buf);
  const lines = [];
  let ok = true;
  if (stackReserve >= MIN_STACK_RESERVE) {
    lines.push(`ok: stack reserve ${bytes(stackReserve)}`);
  } else {
    ok = false;
    lines.push(`FAILED: stack reserve ${bytes(stackReserve)}, under ${bytes(MIN_STACK_RESERVE)}`);
  }
  const { probe, frames } = probeFrames(buf);
  if (probe === null) {
    if (is64 && machine === 0x8664 && !allowMissingProbe) {
      lines.push(
        "FAILED: the stack probe (MSVC's x64 __chkstk) was not found, so frame sizes cannot be checked; " +
          "its bytes have changed: update MSVC_CHKSTK in scripts/check-windows-exe.mjs",
      );
      return { ok: false, lines };
    }
    lines.push("notice: the stack probe (MSVC's x64 __chkstk) was not found; frame sizes not checked");
    return { ok, lines };
  }
  lines.push(`stack probe at RVA ${hex(probe)}, called with an immediate size ${frames.length} times; the largest frames:`);
  for (const frame of frames.slice(0, LISTED_FRAMES)) {
    lines.push(`  ${bytes(frame.size)} at RVA ${hex(frame.rva)}`);
  }
  const over = frames.filter((f) => f.size > MAX_FRAME).length;
  if (over === 0) {
    lines.push(`ok: no frame over ${bytes(MAX_FRAME)}`);
  } else {
    ok = false;
    lines.push(`FAILED: ${over} frames over ${bytes(MAX_FRAME)}`);
  }
  return { ok, lines };
}

/** The command line: a path and the optional flag, the lines of the checks, exit status 1 when one fails. */
function main(args) {
  const allowMissingProbe = args.includes("--allow-missing-probe");
  const paths = args.filter((a) => a !== "--allow-missing-probe");
  if (paths.length !== 1 || paths[0].startsWith("--")) {
    console.error("usage: node scripts/check-windows-exe.mjs [--allow-missing-probe] <path to perseus.exe>");
    return 2;
  }
  let buf;
  try {
    buf = readFileSync(paths[0]);
  } catch {
    console.error(`check-windows-exe: cannot read ${paths[0]}`);
    return 1;
  }
  try {
    const { ok, lines } = checkExe(buf, { allowMissingProbe });
    for (const line of lines) console.log(line);
    return ok ? 0 : 1;
  } catch (error) {
    if (error instanceof Refused) {
      console.error(error.message);
      return 1;
    }
    throw error;
  }
}

// Run as a command, not when a test imports the checks.
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = main(process.argv.slice(2));
}
