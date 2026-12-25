/**
 * The palette in its own chunk (UI-8, late step L4): the app does not load its code with the
 * first screen; Cmd+K before that code is in shows the palette once it arrives, with focus in
 * its input; a failed load is told once and closes the palette, and the next Cmd+K loads
 * again; once the code is in (the background load after the first frame) the palette opens at
 * once.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const shown = vi.hoisted(() => [] as { message: string }[]);
vi.mock("../oplog/Notice", async (actual) => ({
  ...(await actual<typeof import("../oplog/Notice")>()),
  notifyError: (e: { message: string }) => shown.push(e),
}));
// The palette's chunk: fails while `chunk.fails` is set, arrives only once `chunk.gate`
// resolves; each load counted.
const chunk = vi.hoisted(() => ({ fails: false, loads: 0, gate: Promise.resolve() }));
vi.mock("./PaletteDialog", async (importOriginal) => {
  chunk.loads++;
  if (chunk.fails) throw new Error("chunk gone");
  await chunk.gate;
  return importOriginal();
});

import { resetBindings } from "../../test/bindings";
import { DIALOG_NOT_LOADED, loadDialogs } from "../layout/lazyDialog";
import { Palette } from "./Palette";
import { installPaletteShortcut } from "./shortcut";
import { closePalette } from "./store";

const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

let uninstall: () => void = () => {};
beforeEach(() => {
  resetBindings();
  shown.length = 0;
  uninstall = installPaletteShortcut();
});
afterEach(() => {
  uninstall();
  act(() => closePalette());
  cleanup();
});

const pressK = () => act(() => void fireEvent.keyDown(window, { key: "k", metaKey: true }));
const combobox = () => screen.queryByRole("combobox");

/** The app's place for the palette, with a field that has the focus before it opens. */
function Shell() {
  return (
    <>
      <input aria-label="Before" autoFocus />
      <Palette />
    </>
  );
}

// The tests run in order: the palette's code is in from the second on.

test("the palette's place does not load its code; a failed load is told once and closes it; the next Cmd+K loads again and shows it once it arrives", async () => {
  render(<Shell />);
  await settle();
  expect(chunk.loads).toBe(0);

  chunk.fails = true;
  pressK();
  await settle();
  expect(chunk.loads).toBe(1);
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
  expect(combobox()).toBeNull();

  // Closed by the failure, so Cmd+K opens it again (an open palette would ignore it).
  chunk.fails = false;
  let arrive!: () => void;
  chunk.gate = new Promise<void>((r) => (arrive = r));
  const before = screen.getByRole("textbox", { name: "Before" });
  before.focus();
  pressK();
  await settle();
  expect(chunk.loads).toBe(2);
  // Before the code is in: nothing in its place, and the focus stays where it was, so a
  // key typed meanwhile goes there, as with every dialog in its own chunk.
  expect(combobox()).toBeNull();
  expect(document.activeElement).toBe(before);
  // Cmd+K again meanwhile: the palette is open (waiting), so the shortcut opens nothing more.
  pressK();
  await settle();
  expect(chunk.loads).toBe(2);
  await act(async () => arrive());
  const input = await screen.findByRole("combobox");
  expect(document.activeElement).toBe(input);
  expect((input as HTMLInputElement).value).toBe("");
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
  // Escape closes it and gives the focus back to where it was.
  fireEvent.keyDown(input, { key: "Escape" });
  expect(combobox()).toBeNull();
  expect(document.activeElement).toBe(before);
});

test("once the background load has brought the code in, Cmd+K opens the palette at once", async () => {
  await loadDialogs();
  render(<Shell />);
  await settle();
  pressK();
  expect(document.activeElement).toBe(combobox());
  expect(chunk.loads).toBe(2);
});
