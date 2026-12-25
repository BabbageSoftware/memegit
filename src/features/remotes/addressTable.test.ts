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

test("a password of 10,000 characters is read in linear time and never shown", () => {
  // Not "@" first: see the generated test below.
  for (const sep of ["", "?", "#", "/", ":", "x@"]) {
    const pw = `${sep}${"a:?#/@".repeat(1_666)}`.slice(0, 10_000);
    const address = `https://u:${pw}@host/x`;
    const start = performance.now();
    const shown = withoutPassword(address);
    userInfoShape(address);
    // Generous: a quadratic scan of 10,000 characters takes far longer than this.
    expect(performance.now() - start).toBeLessThan(200);
    expect(shown).not.toContain(pw);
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

test("for scheme://USER:PASS@HOST/PATH, PASS drawn from printable characters, PASS is never shown", () => {
  const next = generator(20261225);
  const pick = (chars: string, min: number, max: number) => {
    const n = min + Math.floor(next() * (max - min + 1));
    let out = "";
    for (let i = 0; i < n; i++) out += chars[Math.floor(next() * chars.length)];
    return out;
  };
  const alnum = "abcdefghijklmnopqrstuvwxyz0123456789";
  // Printable ASCII, the space included; "/?#@:" weighted up.
  let printable = "/?#@:/?#@:/?#@:";
  for (let c = 0x20; c < 0x7f; c++) printable += String.fromCharCode(c);
  let checked = 0;
  for (let i = 0; i < 20_000; i++) {
    const scheme = ["https", "http", "ssh", "ftp", "git+ssh"][Math.floor(next() * 5)];
    const user = pick(alnum, 1, 6);
    const host = pick(alnum, 1, 8);
    const path = pick(`${alnum}/.`, 0, 8);
    const pass = pick(printable, 3, 12);
    // The accepted limit: an all-digit password of at most five digits that ends the authority.
    if (/^\d{1,5}([/?#]|$)/.test(pass)) continue;
    // An "@" in PASS's authority part (before any "/", "?" or "#") with a "/" later in PASS:
    // every reading, a URL parser's included, ends the user part at the last "@" before that
    // "/", inside PASS; what follows it is read as the host and path and is shown, with the
    // "@" after the user name (`https://u@S//ys@host/x` for PASS `x@S//ys` and user `u`).
    if (/^[^/?#]*@/.test(pass) && pass.includes("/")) continue;
    const rest = `${scheme}://${user}@${host}/${path} ${scheme}://${host}/${path}`;
    if (rest.includes(pass)) continue;
    const address = `${scheme}://${user}:${pass}@${host}/${path}`;
    expect(withoutPassword(address), address).not.toContain(pass);
    checked++;
  }
  expect(checked).toBeGreaterThan(15_000);
});
