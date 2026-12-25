/**
 * The palette opened before its code is in, then closed with Escape while it waits: the
 * code arriving afterwards shows nothing, and the next Cmd+K opens the palette at once. In a
 * file of its own, so the palette's code is not in yet when it starts.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
// The palette's chunk, arriving only once `chunk.gate` resolves.
const chunk = vi.hoisted(() => ({ gate: Promise.resolve() }));
vi.mock("./PaletteDialog", async (importOriginal) => {
  await chunk.gate;
  return importOriginal();
});

import { resetBindings } from "../../test/bindings";
import { loadDialogs } from "../layout/lazyDialog";
import { Palette } from "./Palette";
import { installPaletteShortcut } from "./shortcut";
import { closePalette } from "./store";

const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

let uninstall: () => void = () => {};
beforeEach(() => {
  resetBindings();
  uninstall = installPaletteShortcut();
});
afterEach(() => {
  uninstall();
  act(() => closePalette());
  cleanup();
});

test("Escape while the palette waits for its code closes it; the code arriving later shows nothing", async () => {
  let arrive!: () => void;
  chunk.gate = new Promise<void>((r) => (arrive = r));
  render(
    <>
      <button>Behind</button>
      <Palette />
    </>,
  );
  const before = screen.getByRole("button", { name: "Behind" });
  before.focus();
  act(() => void fireEvent.keyDown(window, { key: "k", metaKey: true }));
  await settle();
  expect(document.querySelector("[data-mg-layer]")).not.toBeNull();
  act(() => void fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" }));
  expect(document.querySelector("[data-mg-layer]")).toBeNull();
  expect(document.activeElement).toBe(before);

  // The code arrives (and is in, as `loadDialogs` waits for the same load).
  await act(async () => {
    arrive();
    await loadDialogs();
  });
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(document.querySelector("[data-mg-layer]")).toBeNull();

  act(() => void fireEvent.keyDown(window, { key: "k", metaKey: true }));
  expect(document.activeElement).toBe(screen.getByRole("combobox"));
});
