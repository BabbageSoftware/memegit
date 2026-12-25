/**
 * `lazyDialog`: a dialog in its own chunk. Once loaded it renders at once; a failed open is
 * told once and closes, and the next open tries again; the background load tells nothing.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { useEffect, useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const told = vi.hoisted(() => vi.fn());
vi.mock("../oplog/Notice", () => ({ notifyError: told }));

import { DIALOG_NOT_LOADED, lazyDialog, loadDialogs, prefetchDialogs } from "./lazyDialog";

afterEach(cleanup);
beforeEach(() => told.mockReset());

type Props = { label: string; onClose: () => void };
function Real({ label }: Props) {
  const [mounts] = useState(() => ++realMounts);
  useEffect(() => document.getElementById("probe")?.focus(), []);
  return (
    <div role="dialog" aria-label={label}>
      <button id="probe">{mounts}</button>
    </div>
  );
}
let realMounts = 0;

const settle = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));

test("opened before its code is in, the dialog shows once it arrives, mounted once", async () => {
  let arrive!: () => void;
  const load = vi.fn(() => new Promise<typeof Real>((r) => (arrive = () => r(Real))));
  const Dialog = lazyDialog(load);
  realMounts = 0;
  const { rerender } = render(<Dialog label="Late" onClose={() => {}} />);
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => arrive());
  await settle();
  expect(screen.getByRole("dialog", { name: "Late" })).toBeTruthy();
  rerender(<Dialog label="Late" onClose={() => {}} />);
  expect(realMounts).toBe(1);
  expect(load).toHaveBeenCalledTimes(1);
});

test("once its code is in, the dialog renders at once and takes the focus on mount, as a dialog never split", async () => {
  const load = vi.fn(() => Promise.resolve(Real));
  const Dialog = lazyDialog(load);
  await loadDialogs();
  render(<Dialog label="Now" onClose={() => {}} />);
  expect(screen.getByRole("dialog", { name: "Now" })).toBeTruthy();
  expect(document.activeElement?.id).toBe("probe");
  expect(load).toHaveBeenCalledTimes(1);
});

test("a failed open is told once and closes the dialog; the next open tries again", async () => {
  const load = vi.fn<() => Promise<typeof Real>>().mockRejectedValueOnce(new Error("chunk gone")).mockResolvedValue(Real);
  const Dialog = lazyDialog(load);
  let open = true;
  const onClose = vi.fn(() => (open = false));
  const { rerender } = render(<>{open && <Dialog label="Retry" onClose={onClose} />}</>);
  await settle();
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(told).toHaveBeenCalledTimes(1);
  expect(told.mock.calls[0][0]).toMatchObject({ kind: "Internal", message: DIALOG_NOT_LOADED });
  rerender(<>{open && <Dialog label="Retry" onClose={onClose} />}</>);
  expect(screen.queryByRole("dialog")).toBeNull();

  open = true;
  rerender(<>{open && <Dialog label="Retry" onClose={onClose} />}</>);
  await settle();
  expect(screen.getByRole("dialog", { name: "Retry" })).toBeTruthy();
  expect(load).toHaveBeenCalledTimes(2);
  expect(told).toHaveBeenCalledTimes(1);
});

test("the background load fetches each dialog once, one per idle moment, and tells nothing when one fails", async () => {
  const failing = vi.fn(() => Promise.reject(new Error("no")));
  const fine = vi.fn(() => Promise.resolve(Real));
  lazyDialog(failing);
  lazyDialog(fine);
  vi.useFakeTimers();
  try {
    prefetchDialogs();
    expect(failing).not.toHaveBeenCalled();
    expect(fine).not.toHaveBeenCalled();
    await vi.runAllTimersAsync();
  } finally {
    vi.useRealTimers();
  }
  expect(failing).toHaveBeenCalledTimes(1);
  expect(fine).toHaveBeenCalledTimes(1);
  expect(told).not.toHaveBeenCalled();
});

test("a load that fails after its dialog was closed is told once, and the very next open loads again", async () => {
  let fail!: (e: unknown) => void;
  const load = vi
    .fn<() => Promise<typeof Real>>()
    .mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)))
    .mockResolvedValue(Real);
  const Dialog = lazyDialog(load);
  const { rerender } = render(<Dialog label="Gone" onClose={() => {}} />);
  // Withdrawn while its code loads.
  rerender(<></>);
  await act(async () => fail(new Error("chunk gone")));
  await settle();
  expect(told).toHaveBeenCalledTimes(1);
  expect(told.mock.calls[0][0]).toMatchObject({ message: DIALOG_NOT_LOADED });

  const onClose = vi.fn();
  rerender(<Dialog label="Gone" onClose={onClose} />);
  await settle();
  expect(load).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("dialog", { name: "Gone" })).toBeTruthy();
  expect(onClose).not.toHaveBeenCalled();
  expect(told).toHaveBeenCalledTimes(1);
});
