/** Which remote names a write's label may show (`shownName`). */
import { expect, test } from "vitest";
import { shownName } from "./shownName";

test("a remote name is shown in a label only when it is letters, digits, \".\", \"_\" and \"-\"", () => {
  expect(shownName("origin")).toBe(true);
  expect(shownName("up.stream_2-x")).toBe(true);
  expect(shownName("")).toBe(false);
  expect(shownName("https://tok@x")).toBe(false);
  expect(shownName("a b")).toBe(false);
  expect(shownName("a".repeat(256))).toBe(false);
});
