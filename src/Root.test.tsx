/**
 * Tests for the root component's launch order: the core hears that the window is visible
 * only after the first frame is marked, once; and the dialogs' code is not fetched while only
 * the first frame is marked, is fetched once the first graph rows are marked too, and is not
 * fetched again when the root mounts again. The wait that also releases it when the rows
 * never come (`PREFETCH_WAIT_MS` in `Root.tsx`) is not tested here.
 */
import { StrictMode } from "react";
import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

// Each call to the core, in the order made.
const calls = vi.hoisted(() => [] as string[]);
const commands = vi.hoisted(() => ({
  measureMark: vi.fn((name: string) => {
    calls.push(`mark ${name}`);
    return Promise.resolve(null);
  }),
  windowVisible: vi.fn((visible: boolean) => {
    calls.push(`windowVisible ${visible}`);
    return Promise.resolve(null);
  }),
}));
vi.mock("./ipc/bindings", () => ({
  commands,
  events: {
    fetchStatusChanged: { listen: () => Promise.resolve(() => {}) },
    autoFetchFailed: { listen: () => Promise.resolve(() => {}) },
  },
}));
vi.mock("./App", () => ({ default: () => <p>app</p> }));
const prefetchDialogs = vi.hoisted(() => vi.fn());
vi.mock("./features/layout/lazyDialog", () => ({ prefetchDialogs }));

import { Root } from "./Root";
import { startAutoFetch } from "./features/remotes/autoFetch";

/** A manual frame clock: `frame()` runs the callbacks queued for the next frame. */
let queued: FrameRequestCallback[] = [];
async function frame() {
  const run = queued;
  queued = [];
  await act(async () => {
    for (const cb of run) cb(0);
    await Promise.resolve();
  });
}

beforeEach(() => {
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => queued.push(cb));
});
afterEach(() => {
  vi.unstubAllGlobals();
});

test("the core hears the window is visible only after the first frame is marked, once, with the effect run twice", async () => {
  startAutoFetch(() => {});
  // StrictMode runs the effect twice in development.
  render(
    <StrictMode>
      <Root />
    </StrictMode>,
  );
  await act(async () => {});
  expect(calls).toEqual([]);
  await frame();
  expect(calls).toEqual([]);
  await frame();
  await act(async () => {});
  expect(calls).toEqual(["mark FirstFrame", "windowVisible true"]);
});

test("the dialogs' code is fetched once, only after the first frame and the first graph rows are marked", async () => {
  // A fresh root and measurement module: the first frame not yet marked, nothing prefetched.
  vi.resetModules();
  prefetchDialogs.mockClear();
  calls.length = 0;
  const { Root: FreshRoot } = await import("./Root");
  const measure = await import("./measure/measure");
  render(
    <StrictMode>
      <FreshRoot />
    </StrictMode>,
  );
  await act(async () => {});
  await frame();
  await frame();
  await act(async () => {});
  expect(calls).toContain("mark FirstFrame");
  // The first frame is marked; the graph's first rows not yet.
  expect(prefetchDialogs).not.toHaveBeenCalled();
  const rows = measure.markFirstGraphRows();
  await frame();
  await frame();
  await act(async () => rows);
  await act(async () => {});
  expect(calls).toContain("mark FirstGraphRows");
  expect(prefetchDialogs).toHaveBeenCalledTimes(1);
  // Mounted again: not fetched again.
  render(<FreshRoot />);
  await frame();
  await frame();
  await act(async () => {});
  expect(prefetchDialogs).toHaveBeenCalledTimes(1);
});
