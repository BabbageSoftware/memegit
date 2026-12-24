/**
 * The sign-in layer's listeners: one of each while mounted (StrictMode's double mount
 * included), none after unmount, and none left when one of them cannot be listened to.
 */
import { StrictMode } from "react";
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

type Listener = (e: { payload: unknown }) => void;
const hub = vi.hoisted(() => ({
  live: new Map<string, Set<(e: { payload: unknown }) => void>>(),
  refuse: null as string | null,
}));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      if (hub.refuse === name) return Promise.reject(new Error("no"));
      let set = hub.live.get(name);
      if (!set) hub.live.set(name, (set = new Set()));
      set.add(cb);
      return Promise.resolve(() => void hub.live.get(name)?.delete(cb));
    },
  });
  return {
    commands: {},
    events: {
      githubSignInNeeded: event("githubSignInNeeded"),
      githubSignInBlocked: event("githubSignInBlocked"),
      githubSignInPushBlocked: event("githubSignInPushBlocked"),
    },
  };
});

import { clearAll, notifications } from "../notify/store";
import { NEEDED, SignInLayer } from "./SignInLayer";

const NAMES = ["githubSignInNeeded", "githubSignInBlocked", "githubSignInPushBlocked"];
const counts = () => NAMES.map((n) => hub.live.get(n)?.size ?? 0);
const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

beforeEach(() => {
  hub.live.clear();
  hub.refuse = null;
  clearAll();
  vi.spyOn(console, "error").mockImplementation(() => {});
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("one listener of each while mounted, none after unmount", async () => {
  const { unmount } = render(<SignInLayer />);
  await settle();
  expect(counts()).toEqual([1, 1, 1]);
  unmount();
  await settle();
  expect(counts()).toEqual([0, 0, 0]);
});

test("StrictMode's double mount listens once: one event, one notice", async () => {
  render(
    <StrictMode>
      <SignInLayer />
    </StrictMode>,
  );
  await settle();
  expect(counts()).toEqual([1, 1, 1]);
  act(() => hub.live.get("githubSignInNeeded")!.forEach((l) => l({ payload: { id: 1, op_id: "x" } })));
  expect(notifications().map((n) => [n.message, n.count])).toEqual([[NEEDED, 1]]);
});

test("one that cannot be listened to: the others are stopped too, and the failure is logged", async () => {
  hub.refuse = "githubSignInBlocked";
  render(<SignInLayer />);
  await settle();
  expect(counts()).toEqual([0, 0, 0]);
  expect(console.error).toHaveBeenCalledTimes(1);
});
