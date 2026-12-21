/**
 * Test helper: moves the clock past the arming delay of the dialogs shown now, so a
 * press on a danger action or a prompt's Send counts. Only `Date` is faked (timers keep
 * running); `vi.useRealTimers()` in `afterEach` puts the real clock back.
 */
import { vi } from "vitest";
import { ARMING_MS } from "../features/layout/layers";

export function passArming(): void {
  if (!vi.isFakeTimers()) vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(Date.now() + ARMING_MS);
}
