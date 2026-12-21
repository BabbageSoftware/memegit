import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ConfirmDialog } from "./ConfirmDialog";
import { confirm } from "./confirm";

afterEach(cleanup);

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
