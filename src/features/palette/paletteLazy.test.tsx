/**
 * The palette in its own chunk: the app does not load its code with the first screen. Cmd+K
 * before that code is in holds the palette's layer at once, empty: keys go to no handler
 * behind it (letters are dropped, Cmd+Z undoes nothing), a second Cmd+K closes it, and the
 * palette shows, with focus in its input, once the code arrives. A failed load is told once
 * and closes the palette, and the next Cmd+K loads again; once the code is in (the background
 * load after the first frame) the palette opens at once.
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
import { onUndoRequest } from "../steps/store";
import { installUndoShortcut } from "../undo/shortcut";
import { installPaletteShortcut } from "./shortcut";
import { closePalette } from "./store";

const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

/** The app's window listeners, as the app installs them, and what they reach. */
let uninstall: (() => void)[] = [];
const behind = { keys: [] as string[], undos: 0 };
beforeEach(() => {
  resetBindings();
  shown.length = 0;
  behind.keys = [];
  behind.undos = 0;
  // A workspace key handler (bubble phase on the window, as the app's are) and Cmd+Z.
  const workspaceKey = (e: KeyboardEvent) => behind.keys.push(e.key);
  window.addEventListener("keydown", workspaceKey);
  uninstall = [
    installPaletteShortcut(),
    installUndoShortcut(() => 1),
    onUndoRequest(() => behind.undos++),
    () => window.removeEventListener("keydown", workspaceKey),
  ];
});
afterEach(() => {
  for (const stop of uninstall) stop();
  act(() => closePalette());
  cleanup();
});

const pressK = () => act(() => void fireEvent.keyDown(window, { key: "k", metaKey: true }));
const combobox = () => screen.queryByRole("combobox");
/** A key pressed where the focus is, as the window gets it. */
const press = (init: { key: string; metaKey?: boolean }) => act(() => void fireEvent.keyDown(document.activeElement ?? document.body, init));

/** The app's place for the palette, with a button that has the focus before it opens. */
function Shell() {
  return (
    <>
      <button>Behind</button>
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
  const before = screen.getByRole("button", { name: "Behind" });
  before.focus();
  pressK();
  await settle();
  expect(chunk.loads).toBe(2);
  // Before the code is in: no palette yet, but its layer is held, so nothing behind it gets a
  // key: a letter is dropped, Cmd+Z undoes nothing.
  expect(combobox()).toBeNull();
  behind.keys = [];
  press({ key: "a" });
  press({ key: "z", metaKey: true });
  expect(behind.keys).toEqual([]);
  expect(behind.undos).toBe(0);
  // Cmd+K again closes it, as on the open palette.
  press({ key: "k", metaKey: true });
  await settle();
  expect(document.querySelector("[data-mg-layer]")).toBeNull();
  expect(document.activeElement).toBe(before);

  // Opened once more, still waiting: it shows once the code arrives, focus in its input.
  pressK();
  await settle();
  expect(combobox()).toBeNull();
  await act(async () => arrive());
  const input = await screen.findByRole("combobox");
  expect(document.activeElement).toBe(input);
  expect((input as HTMLInputElement).value).toBe("");
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
  expect(chunk.loads).toBe(2);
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
