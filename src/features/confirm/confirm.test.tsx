/**
 * Tests of the confirmation queue and its dialog: focus, Enter and Tab, waiting
 * confirmations, withdrawal by signal, the danger look, repository text in the title and
 * body, the undo line, and the same confirmation asked twice.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ConfirmDialog } from "./ConfirmDialog";
import { confirm } from "./confirm";
import { passArming } from "../../test/clock";
import { setOsForTests } from "../../platform";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
const ask = (title: string) => confirm({ title, body: `${title} body`, action: "Delete", danger: true });

function invoker() {
  render(
    <>
      <button>invoker</button>
      <ConfirmDialog />
    </>,
  );
  const button = screen.getByRole("button", { name: "invoker" });
  button.focus();
  return button;
}

test("focus starts on Cancel, Escape cancels, and focus returns to the invoking control", async () => {
  const button = invoker();
  let answer: boolean | undefined;
  act(() => void ask("First").then((a) => (answer = a)));
  await settle();
  const dialog = screen.getByRole("alertdialog", { name: "First" });
  expect(dialog.textContent).toContain("First body");
  expect(screen.getByText("First body").classList).toContain("select-text");
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" }));
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
  expect(answer).toBe(false);
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(document.activeElement).toBe(button);
});

test("Enter does not confirm unless the action has focus; Tab stays inside the dialog", async () => {
  invoker();
  let answer: boolean | undefined;
  act(() => void ask("Enter").then((a) => (answer = a)));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  fireEvent.keyDown(dialog, { key: "Enter" });
  await settle();
  expect(answer).toBeUndefined();
  fireEvent.keyDown(dialog, { key: "Tab" });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Delete" }));
  fireEvent.keyDown(dialog, { key: "Tab" });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" }));
  fireEvent.keyDown(dialog, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Delete" }));
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  await settle();
  expect(answer).toBe(true);
});

test("a second confirmation waits, said on screen, until the first is answered", async () => {
  invoker();
  const answers: boolean[] = [];
  act(() => {
    void ask("One").then((a) => answers.push(a));
    void ask("Two").then((a) => answers.push(a));
  });
  await settle();
  expect(screen.getAllByRole("alertdialog")).toHaveLength(1);
  expect(screen.getByRole("alertdialog", { name: "One" }).textContent).toMatch(/1 more waiting/);
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  await settle();
  expect(answers).toEqual([true]);
  const second = screen.getByRole("alertdialog", { name: "Two" });
  expect(second.textContent).not.toMatch(/waiting/);
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" }));
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(answers).toEqual([true, false]);
});

test("focus returns to the pressed control even when pressing it did not focus it", async () => {
  render(
    <>
      <button>pressed</button>
      <ConfirmDialog />
    </>,
  );
  const button = screen.getByRole("button", { name: "pressed" });
  (document.activeElement as HTMLElement | null)?.blur();
  fireEvent.pointerDown(button);
  act(() => void ask("Pressed"));
  await settle();
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  expect(document.activeElement).toBe(button);
});

test("an already-aborted signal settles false and shows nothing", async () => {
  invoker();
  const controller = new AbortController();
  controller.abort();
  let answer: boolean | undefined;
  act(() => void confirm({ title: "Never", body: "b", action: "Delete", danger: true, signal: controller.signal }).then((a) => (answer = a)));
  await settle();
  expect(answer).toBe(false);
  expect(screen.queryByRole("alertdialog")).toBeNull();
});

test("aborting the open confirmation withdraws it: it settles false and a late press cannot confirm it", async () => {
  const button = invoker();
  const controller = new AbortController();
  let answer: boolean | undefined;
  act(() => void confirm({ title: "Open", body: "b", action: "Delete", danger: true, signal: controller.signal }).then((a) => (answer = a)));
  await settle();
  const action = screen.getByRole("button", { name: "Delete" });
  act(() => controller.abort());
  // A press already on its way when it was withdrawn.
  fireEvent.click(action);
  await settle();
  expect(answer).toBe(false);
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(document.activeElement).toBe(button);
});

test("aborting a queued confirmation leaves the open one and updates the count", async () => {
  invoker();
  const controller = new AbortController();
  const answers: [string, boolean][] = [];
  act(() => {
    void ask("Open").then((a) => answers.push(["Open", a]));
    void confirm({ title: "Queued", body: "b", action: "Delete", danger: true, signal: controller.signal }).then((a) => answers.push(["Queued", a]));
    void ask("Last").then((a) => answers.push(["Last", a]));
  });
  await settle();
  expect(screen.getByRole("alertdialog", { name: "Open" }).textContent).toMatch(/2 more waiting/);
  act(() => controller.abort());
  await settle();
  expect(answers).toEqual([["Queued", false]]);
  expect(screen.getByRole("alertdialog", { name: "Open" }).textContent).toMatch(/1 more waiting/);
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  await settle();
  expect(screen.getByRole("alertdialog", { name: "Last" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(answers).toEqual([["Queued", false], ["Open", true], ["Last", false]]);
});

test("the danger action looks different and is described as destructive", async () => {
  invoker();
  act(() => void ask("Danger"));
  await settle();
  const action = screen.getByRole("button", { name: "Delete" });
  expect(action.className).toContain("bg-danger");
  const described = document.getElementById(action.getAttribute("aria-describedby") ?? "");
  expect(described?.textContent).toMatch(/cannot be undone/i);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
});

test("a confirmation's title is neutralised and bounded, and its body shows hidden characters", async () => {
  invoker();
  act(() => void confirm({ title: "Drop stash 0\n\u202Eok?" + "y".repeat(3000), body: "The stash “a\u2066b” is lost.\n\nGone.", action: "Drop", danger: true }));
  await settle();
  const title = screen.getByRole("heading");
  expect(title.textContent).toContain("Drop stash 0[U+000A][U+202E]ok?");
  expect(title.className).toContain("max-h-24");
  expect(title.className).toContain("overflow-y-auto");
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("The stash “a[U+2066]b” is lost.\n\nGone.");
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
});

test("the line above the title says whether the action can be undone", async () => {
  invoker();
  const line = () => {
    const action = screen.getByRole("button", { name: "Delete" });
    return document.getElementById(action.getAttribute("aria-describedby") ?? "")!;
  };
  act(() => void confirm({ title: "Undoable", body: "b", action: "Delete", danger: true, undo: { kind: "undoable" } }));
  await settle();
  expect(line().textContent).toBe("You can undo this with ⌘Z.");
  expect(line().className).toContain("text-fg-muted");
  expect(screen.getByRole("button", { name: "Delete" }).className).toContain("bg-danger");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  act(() => void confirm({ title: "Final", body: "b", action: "Delete", danger: true, undo: { kind: "final", reason: "a merge is in progress" } }));
  await settle();
  expect(line().textContent).toBe("⚠This cannot be undone: a merge is in progress.");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  act(() => void confirm({ title: "Plain", body: "b", action: "Delete", danger: true, undo: { kind: "final", reason: null } }));
  await settle();
  expect(line().textContent).toBe("⚠This cannot be undone.");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
});

test("the same confirmation asked again while it is waiting or open is not queued twice: the second settles false (B99)", async () => {
  invoker();
  const answers: boolean[] = [];
  act(() => {
    void ask("Discard changes to a.txt?").then((a) => answers.push(a));
    void ask("Discard changes to a.txt?").then((a) => answers.push(a));
  });
  await settle();
  expect(answers).toEqual([false]);
  expect(screen.getByRole("alertdialog").textContent).not.toContain("waiting");
  // Another confirmation still waits its turn.
  act(() => void ask("Discard changes to b.txt?").then((a) => answers.push(a)));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("1 more");
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  expect(answers).toEqual([false, false, false]);
});

test("a confirmation for a repository waits while a write of it runs: its action disabled with the reason, then usable", async () => {
  invoker();
  const { runWrite } = await import("../layout/writeGate");
  let release!: (v: null) => void;
  act(() => void runWrite(41, "Pushing main", () => new Promise<null>((r) => (release = r))));
  let answer: boolean | undefined;
  act(() => void confirm({ title: "Reset", body: "Reset body", action: "Reset", danger: true, repoId: 41 }).then((a) => (answer = a)));
  await settle();
  passArming();
  const dialog = screen.getByRole("alertdialog");
  const action = screen.getByRole("button", { name: "Reset" });
  expect(action.getAttribute("aria-disabled")).toBe("true");
  expect(action.title).toBe("Wait for “Pushing main” to finish");
  expect(dialog.textContent).toContain("Wait for “Pushing main” to finish.");
  action.focus();
  fireEvent.click(action);
  fireEvent.keyDown(action, { key: "Enter" });
  await settle();
  expect(answer).toBeUndefined();
  // Another repository's write does not block it.
  await act(async () => release(null));
  await settle();
  act(() => void runWrite(42, "Merging feat", () => new Promise<null>((r) => (release = r))));
  expect(action.getAttribute("aria-disabled")).toBeNull();
  expect(action.hasAttribute("title")).toBe(false);
  fireEvent.click(action);
  await settle();
  expect(answer).toBe(true);
  await act(async () => release(null));
});

test("on Windows and Linux the line names Ctrl+Z", async () => {
  for (const which of ["windows", "linux"] as const) {
    setOsForTests(which);
    try {
      render(<ConfirmDialog />);
      act(() => void confirm({ title: "Undoable", body: "b", action: "Delete", danger: true, undo: { kind: "undoable" } }));
      await act(async () => void (await new Promise((r) => setTimeout(r, 0))));
      const dialog = screen.getByRole("alertdialog");
      expect(dialog.textContent).toContain("You can undo this with Ctrl+Z.");
      expect(dialog.textContent).not.toContain("⌘");
      fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      await act(async () => void (await new Promise((r) => setTimeout(r, 0))));
      cleanup();
    } finally {
      setOsForTests("macos");
    }
  }
});
