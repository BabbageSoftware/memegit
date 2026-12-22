import { beforeEach, expect, test, vi } from "vitest";

const shown = vi.hoisted(() => [] as { kind: string; message: string }[]);
vi.mock("../oplog/Notice", () => ({ notifyError: (e: { kind: string; message: string }) => shown.push(e) }));
const refreshed = vi.hoisted(() => [] as number[]);
vi.mock("../changes/statusStore", () => ({ refreshStatus: (id: number) => refreshed.push(id) }));

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  opCancel: vi.fn(() => Promise.resolve(null)),
}));
vi.mock("../../ipc/bindings", () => ({ commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) } } }));

import { gatedWrite } from "./gatedWrite";
import { cancelWrite, runningWrite, writeInFlight } from "./writeGate";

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
