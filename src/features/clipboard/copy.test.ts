/**
 * Tests of `copyText`: the text reaches the clipboard (a stand-in, never the real one), and a
 * refusal is one notice.
 */
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const notice = vi.hoisted(() => ({ notifyError: vi.fn(), notifyInfo: vi.fn() }));
vi.mock("../oplog/Notice", () => notice);

import { copyText, notCopied } from "./copy";

const writeText = vi.fn();
beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal("navigator", { clipboard: { writeText } });
});
afterEach(() => vi.unstubAllGlobals());

test("copyText writes through navigator.clipboard.writeText", async () => {
  writeText.mockResolvedValue(undefined);
  expect(await copyText("a\nb")).toBe(true);
  expect(writeText).toHaveBeenCalledWith("a\nb");
  expect(notice.notifyError).not.toHaveBeenCalled();
});

test("a refusal gives false and one error notice with the sentence", async () => {
  writeText.mockRejectedValue(new Error("denied"));
  expect(await copyText("a")).toBe(false);
  // On macOS (the tests' system) the sentence names ⌘C.
  expect(notCopied()).toBe("Could not copy. Select the text and press ⌘C.");
  expect(notice.notifyError).toHaveBeenCalledTimes(1);
  expect(notice.notifyError.mock.calls[0][0]).toMatchObject({ message: "Could not copy. Select the text and press ⌘C." });
});
