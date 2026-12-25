/** The clone retry's address: a password never kept, the host never lost. */
import { expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { userInfoShape, withoutPassword } from "./CloneDialog";

test.each([
  ["https://u:pw@host/team/app.git", "https://u@host/team/app.git"],
  ["https://u@host/app.git", "https://u@host/app.git"],
  ["https://:pw@host/app.git", "https://host/app.git"],
  // A password holding "@": the user part ends at the last "@" before the path.
  ["https://u:p@w@host/app.git", "https://u@host/app.git"],
  // A query or fragment ends the host too: an "@" after it is not the user part's.
  ["https://u:pw@host?q=a@b", "https://u@host?q=a@b"],
  ["https://u:pw@host#a@b", "https://u@host#a@b"],
  // A user part read either way with a password in it: dropped whole, the password with it.
  ["https://u:p?w@host/x", "https://host/x"],
  ["https://u:p#w@host?q=a@b", "https://b"],
  ["git@host:team/app.git", "git@host:team/app.git"],
  ["u:pw@host:team/app.git", "host:team/app.git"],
])("%s is retried as %s", (address, retried) => {
  expect(withoutPassword(address)).toBe(retried);
});

test("what an http(s) address carries before the host", () => {
  expect(userInfoShape("https://u:pw@host?q=a@b")).toBe("password");
  expect(userInfoShape("https://host/app.git")).toBe("none");
});
