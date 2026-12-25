/** The one reading of an address's user part, from the table the core's tests read too. */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";
import { userInfoShape, withoutPassword } from "./CloneDialog";

type Case = { address: string; shown: string; shape: string; cut: string; secret: boolean; log: string; pw?: string };

const table = JSON.parse(readFileSync(resolve(__dirname, "../../../crates/core/tests/fixtures/remote_addresses.json"), "utf8")) as {
  cases: Case[];
};

test.each(table.cases.map((c) => [JSON.stringify(c.address), c] as const))("%s, as the core reads it", (_, c) => {
  expect(withoutPassword(c.address)).toBe(c.shown);
  expect(userInfoShape(c.address)).toBe(c.shape);
  if (c.pw !== undefined) expect(withoutPassword(c.address)).not.toContain(c.pw);
});

test("a user part of 10,000 characters is dropped whole", () => {
  for (const sep of ["", "?", "#", "/", ":", "@", "["]) {
    const user = `${sep}${"a:?#/@[".repeat(1_429)}`.slice(0, 10_000);
    const address = `https://${user}@host/x`;
    // It returns, the whole user part gone. No time bound: the reading is one `lastIndexOf`
    // and three anchored regular expressions without nested repetition.
    expect(userInfoShape(address)).toBe(user.includes(":") ? "password" : "none");
    expect(withoutPassword(address)).toBe("https://host/x");
  }
});

/** A small seeded generator, so a failure names its case and repeats. */
function generator(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Every 3-character window of `text`. */
function windows(text: string): string[] {
  const out: string[] = [];
  for (let i = 0; i + 3 <= text.length; i++) out.push(text.slice(i, i + 3));
  return out;
}

test("for generated PREFIX@SUFFIX, with and without a scheme, nothing of the dropped part is shown", () => {
  const next = generator(20261225);
  const pick = (chars: string, min: number, max: number) => {
    const n = min + Math.floor(next() * (max - min + 1));
    let out = "";
    for (let i = 0; i < n; i++) out += chars[Math.floor(next() * chars.length)];
    return out;
  };
  // Every printable ASCII character, the space included; "@/?#:[]" weighted up, and some plain names.
  let printable = "@/?#:[]@/?#:[]";
  for (let c = 0x20; c < 0x7f; c++) printable += String.fromCharCode(c);
  const suffixChars = printable.replaceAll("@", "");
  const plain = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-";
  let dropped = 0;
  for (let i = 0; i < 20_000; i++) {
    const scheme = next() < 0.3 ? "" : `${["https", "http", "ssh", "ftp", "git+ssh", "file", "HTTPS"][Math.floor(next() * 7)]}://`;
    const prefix = next() < 0.2 ? pick(plain, 1, 8) : pick(printable, 0, 14);
    const suffix = pick(suffixChars, 0, 12);
    const address = `${scheme}${prefix}@${suffix}`;
    // The oracle, written from the rule and not from the code.
    const schemePart = /^[A-Za-z][A-Za-z0-9+.-]*:\/\//.exec(address)?.[0] ?? "";
    const at = address.lastIndexOf("@");
    const user = address.slice(schemePart.length, at);
    const after = address.slice(at + 1);
    const local = address === "~" || /^(\/|\.\/|\.\.\/|~\/)/.test(address);
    const keptName = /^[A-Za-z0-9._-]+$/.test(user) && !/^(https?|ftps?):\/\/$/i.test(schemePart);
    const shown = withoutPassword(address);
    if (local || keptName) {
      expect(shown, address).toBe(address);
      continue;
    }
    // (a) exactly the scheme part and what follows the last "@".
    expect(shown, address).toBe(schemePart + after);
    // (b) no 3 characters of the dropped part, unless they are in the scheme part or SUFFIX too,
    // or made where the two meet.
    const kept = new Set([...windows(schemePart), ...windows(after), ...windows(schemePart.slice(-2) + after.slice(0, 2))]);
    for (const w of windows(user)) if (!kept.has(w)) expect(shown.includes(w), `${address}: ${w}`).toBe(false);
    dropped++;
  }
  expect(dropped).toBeGreaterThan(10_000);
});
