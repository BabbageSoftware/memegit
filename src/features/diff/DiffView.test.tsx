import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { FileDiff_Serialize } from "../../ipc/bindings";

// The real editor is CodeMirror; here a stand-in shows what it was given.
vi.mock("./DiffEditor", () => ({
  default: ({ text }: { text: string }) => <pre data-testid="diff-editor">{text}</pre>,
}));

import { DiffView } from "./DiffView";

afterEach(cleanup);

const base: FileDiff_Serialize = {
  path: "img/logo.png",
  old_path: null,
  kind: "Modified",
  body: "Binary",
  truncated: false,
  crlf: false,
  stamp: "opaque",
};

const text: FileDiff_Serialize["body"] = {
  Text: [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: "hello", no_newline: false }] }],
};

// First in this file: the editor's code is not loaded yet.
test("the editor shows as soon as its code is in, without React's 300 ms hold on revealing suspended content", async () => {
  const started = performance.now();
  render(<DiffView diff={{ ...base, path: "b.txt", body: text }} />);
  await screen.findByTestId("diff-editor", {}, { timeout: 1000, interval: 5 });
  expect(performance.now() - started).toBeLessThan(150);
});

test("Binary and TooLarge bodies render a notice, not an editor", async () => {
  const { rerender } = render(<DiffView diff={base} />);
  expect(screen.getByRole("note").textContent).toMatch(/binary/i);
  rerender(<DiffView diff={{ ...base, path: "big.bin", body: { TooLarge: { bytes: 52_428_800 } } }} />);
  expect(screen.getByRole("note").textContent).toMatch(/too large/i);
  expect(screen.getByRole("note").textContent).toContain("52.4 MB");
  await new Promise((r) => setTimeout(r, 0));
  expect(screen.queryByTestId("diff-editor")).toBeNull();
});

test("truncated diffs show a truncation notice", async () => {
  render(<DiffView diff={{ ...base, path: "a.txt", body: text, truncated: true }} />);
  expect(screen.getByRole("note").textContent).toMatch(/only the first .* lines/i);
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("hello");
});

test("a text diff shows the editor without a notice; a rename names both paths", async () => {
  render(<DiffView diff={{ ...base, path: "new.txt", old_path: "old.txt", kind: "Renamed", body: text }} />);
  expect(await screen.findByTestId("diff-editor")).toBeTruthy();
  expect(screen.queryByRole("note")).toBeNull();
  expect(screen.getByText("old.txt")).toBeTruthy();
  expect(screen.getByText("new.txt")).toBeTruthy();
});

test("a diff without line changes says so instead of showing an empty editor", () => {
  render(<DiffView diff={{ ...base, path: "mode.sh", body: { Text: [] } }} />);
  expect(screen.getByRole("note").textContent).toMatch(/no changes to the content/i);
});
