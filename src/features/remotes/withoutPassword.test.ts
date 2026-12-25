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
  // An "@" in the query or fragment is never the user part's end: the host stays.
  ["https://host?q=u:p@x", "https://host?q=u:p@x"],
  ["https://host/x#u:p@y", "https://host/x#u:p@y"],
  // As a URL parser reads these, there is no user part ("u" is the host, "p" its port, the
  // rest a query or fragment): kept as typed. The core refuses both ("?" or "#" before the
  // first "/"), so neither reaches Git.
  ["https://u:p?w@host/x", "https://u:p?w@host/x"],
  ["https://u:p#w@host?q=a@b", "https://u:p#w@host?q=a@b"],
  ["git@host:team/app.git", "git@host:team/app.git"],
  ["u:pw@host:team/app.git", "host:team/app.git"],
])("%s is retried as %s", (address, retried) => {
  expect(withoutPassword(address)).toBe(retried);
});

test("what an http(s) address carries before the host", () => {
  expect(userInfoShape("https://u:pw@host?q=a@b")).toBe("password");
  expect(userInfoShape("https://host?q=u:p@x")).toBe("none");
  expect(userInfoShape("https://host/app.git")).toBe("none");
});
