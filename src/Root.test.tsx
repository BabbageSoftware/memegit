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
