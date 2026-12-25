/**
 * The write gate and `gatedWrite`'s reporting: a refused write and its notice (none for the
 * same write clicked again), failures and cancellations, operation ids and Cancel, and holds
 * for a chain of writes.
 */
import { beforeEach, expect, test, vi } from "vitest";

const shown = vi.hoisted(() => [] as { kind: string; message: string }[]);
vi.mock("../oplog/Notice", () => ({ notifyError: (e: { kind: string; message: string }) => shown.push(e) }));
const refreshed = vi.hoisted(() => [] as number[]);
vi.mock("../changes/statusStore", () => ({ refreshStatus: (id: number) => refreshed.push(id) }));

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  opCancel: vi.fn(() => Promise.resolve(null)),
}));
vi.mock("../../ipc/bindings", () => ({ commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) } } }));

import { gatedWrite } from "./gatedWrite";
import { cancelWrite, holdWrites, runningWrite, writeInFlight } from "./writeGate";

beforeEach(() => {
  shown.length = 0;
  refreshed.length = 0;
});

test("a write refused by the gate says which write is running, sends nothing, and the status is read again", async () => {
  let finish!: () => void;
  const first = gatedWrite(7, "Committing", () => new Promise<null>((r) => (finish = () => r(null))));
  const op = vi.fn(() => Promise.resolve(null));
  expect(await gatedWrite(7, "Staging a.txt", op)).toBeNull();
  expect(op).not.toHaveBeenCalled();
  expect(shown).toEqual([expect.objectContaining({ kind: "Busy", message: expect.stringContaining("Committing is still running") })]);
  finish();
  expect(await first).toEqual({ ok: true, value: null });
  expect(refreshed).toEqual([7, 7]);
});

test("a failure is shown unless handled, and the gate is free again after a rejection or a throw", async () => {
  const r = await gatedWrite(8, "Merging", () => Promise.reject({ kind: "GitFailed", message: "no", detail: null }));
  expect(r).toEqual({ ok: false, error: expect.objectContaining({ kind: "GitFailed" }) });
  expect(shown.map((e) => e.message)).toEqual(["no"]);
  expect(writeInFlight(8)).toBeNull();
  await gatedWrite(8, "Merging", () => Promise.reject({ kind: "PushRejected", message: "behind", detail: null }), { handled: (e) => e.kind === "PushRejected" });
  expect(shown).toHaveLength(1);
  await gatedWrite(8, "Merging", () => {
    throw new Error("sync");
  });
  expect(writeInFlight(8)).toBeNull();
  await gatedWrite(8, "Staging", () => Promise.resolve(1), { refresh: false });
  expect(refreshed).toEqual([8, 8, 8]);
});

test("every write gets an operation id, Cancel sends it, and a cancellation is not shown as a failure", async () => {
  let fail!: (e: unknown) => void;
  let seen = "";
  const r = gatedWrite(9, "Rebasing onto main", (opId) => {
    seen = opId;
    return new Promise((_, reject) => (fail = reject));
  });
  expect(seen).toMatch(/^[0-9a-f-]{36}$/);
  expect(runningWrite(9)).toEqual({ label: "Rebasing onto main", opId: seen, cancelling: false });
  cancelWrite(9);
  cancelWrite(9);
  expect(commands.opCancel).toHaveBeenCalledTimes(1);
  expect(commands.opCancel).toHaveBeenCalledWith(seen);
  expect(runningWrite(9)?.cancelling).toBe(true);
  fail({ kind: "Cancelled", message: "cancelled", detail: null });
  expect(await r).toEqual({ ok: false, error: expect.objectContaining({ kind: "Cancelled" }) });
  expect(shown).toEqual([]);
  expect(runningWrite(9)).toBeNull();
});

test("one hold runs several writes in a row and refuses every other until released", async () => {
  // Not while another write runs.
  let finish!: () => void;
  const first = gatedWrite(11, "Committing", () => new Promise<null>((r) => (finish = () => r(null))));
  expect(holdWrites(11, "Switching to main")).toBeNull();
  finish();
  await first;

  const hold = holdWrites(11, "Switching to main")!;
  expect(hold).not.toBeNull();
  expect(writeInFlight(11)).toBe("Switching to main");
  // A second hold, or a write without it, is refused.
  expect(holdWrites(11, "Another")).toBeNull();
  const other = vi.fn(() => Promise.resolve(null));
  expect(await gatedWrite(11, "Staging a.txt", other)).toBeNull();
  expect(other).not.toHaveBeenCalled();

  const ids: string[] = [];
  const step = (opId: string) => {
    ids.push(opId);
    return Promise.resolve("Done");
  };
  expect(await gatedWrite(11, "Switching to main", step, { hold })).toEqual({ ok: true, value: "Done" });
  // Between two writes of the hold: still held, the last one named.
  expect(writeInFlight(11)).toBe("Switching to main");
  expect(await gatedWrite(11, "Staging a.txt", other)).toBeNull();
  expect(await gatedWrite(11, "Merging release/1.4.0", step, { hold })).toEqual({ ok: true, value: "Done" });
  expect(new Set(ids).size).toBe(2);
  expect(other).not.toHaveBeenCalled();

  // A failure under the hold is shown as any write's; the gate stays held.
  await gatedWrite(11, "Deleting x", () => Promise.reject({ kind: "GitFailed", message: "not merged", detail: null }), { hold });
  expect(shown.map((e) => e.message)).toContain("not merged");
  expect(writeInFlight(11)).toBe("Deleting x");

  hold.release();
  hold.release();
  expect(writeInFlight(11)).toBeNull();
  // A released hold runs nothing more on its own.
  expect(await gatedWrite(11, "Late", other, { hold })).toEqual({ ok: true, value: null });
  expect(other).toHaveBeenCalledOnce();
});

test("a Cancel asked between two writes of a hold cancels the next before it is sent", async () => {
  const hold = holdWrites(12, "Switching to main")!;
  await gatedWrite(12, "Switching to main", () => Promise.resolve(null), { hold });
  cancelWrite(12);
  const next = vi.fn(() => Promise.resolve(null));
  expect(await gatedWrite(12, "Merging", next, { hold })).toEqual({ ok: false, error: expect.objectContaining({ kind: "Cancelled" }) });
  expect(next).not.toHaveBeenCalled();
  hold.release();
  expect(runningWrite(12)).toBeNull();
});

test("a hold released while its write is in flight frees the gate when that write ends", async () => {
  const hold = holdWrites(13, "Switching to main")!;
  let finish!: () => void;
  const r = gatedWrite(13, "Switching to main", () => new Promise<null>((res) => (finish = () => res(null))), { hold });
  hold.release();
  expect(writeInFlight(13)).toBe("Switching to main");
  finish();
  await r;
  expect(writeInFlight(13)).toBeNull();
});

test("a Cancel pinned to a write that has ended does not cancel the write running now (B25)", async () => {
  let finish!: () => void;
  const first = gatedWrite(14, "Committing", () => new Promise<null>((r) => (finish = () => r(null))));
  const drawn = runningWrite(14)!.opId;
  finish();
  await first;
  let fail!: (e: unknown) => void;
  const second = gatedWrite(14, "Merging", () => new Promise<null>((_, rej) => (fail = rej)));
  commands.opCancel.mockClear();
  cancelWrite(14, () => {}, drawn);
  expect(commands.opCancel).not.toHaveBeenCalled();
  expect(runningWrite(14)?.cancelling).toBe(false);
  // Pinned to the write running now, it cancels it.
  cancelWrite(14, () => {}, runningWrite(14)!.opId);
  expect(commands.opCancel).toHaveBeenCalledTimes(1);
  fail({ kind: "Cancelled", message: "cancelled", detail: null });
  await second;
});

test("a Cancel pinned to one write of a hold cancels the chain while it runs a later write", async () => {
  const hold = holdWrites(15, "Switching to main")!;
  const drawn = runningWrite(15)!.opId;
  await gatedWrite(15, "Switching to main", () => Promise.resolve(null), { hold });
  commands.opCancel.mockClear();
  cancelWrite(15, () => {}, drawn);
  expect(commands.opCancel).toHaveBeenCalledTimes(1);
  const next = vi.fn(() => Promise.resolve(null));
  expect(await gatedWrite(15, "Merging", next, { hold })).toEqual({ ok: false, error: expect.objectContaining({ kind: "Cancelled" }) });
  expect(next).not.toHaveBeenCalled();
  hold.release();
});

test("a second click on the same action while it runs is refused without a notice: the band shows it running (B146)", async () => {
  let finish!: () => void;
  const first = gatedWrite(16, "Fetching origin", () => new Promise<null>((r) => (finish = () => r(null))));
  const op = vi.fn(() => Promise.resolve(null));
  expect(await gatedWrite(16, "Fetching origin", op)).toBeNull();
  expect(op).not.toHaveBeenCalled();
  expect(shown).toEqual([]);
  // Another action is still told what runs.
  expect(await gatedWrite(16, "Pushing main", op)).toBeNull();
  expect(shown).toEqual([expect.objectContaining({ kind: "Busy", message: expect.stringContaining("Fetching origin is still running") })]);
  finish();
  await first;
});

test("the busy notice names the running write on one line, with its hidden characters as code points; the write keeps its label", async () => {
  let finish!: () => void;
  const label = "Staging a\u202Eb\u200B\n.txt";
  const first = gatedWrite(11, label, () => new Promise<null>((r) => (finish = () => r(null))));
  expect(writeInFlight(11)).toBe(label);
  expect(await gatedWrite(11, "Committing", () => Promise.resolve(null))).toBeNull();
  expect(shown).toEqual([
    expect.objectContaining({ kind: "Busy", message: "Staging a[U+202E]b[U+200B][U+000A].txt is still running. Try again when it has finished." }),
  ]);
  finish();
  await first;
});
