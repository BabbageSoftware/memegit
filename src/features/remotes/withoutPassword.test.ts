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
  ["https://host:8080/x?m=a@b", "https://host:8080/x?m=a@b"],
  // No "@" in the authority, but a ":" not followed by a port and an "@" later: a password
  // holding "?", "#" or "/" unencoded. The reading that hides more wins: the user part runs to
  // the address's last "@" and is dropped whole.
  ["https://u:p?w@host/x", "https://host/x"],
  ["https://u:p/w@host/x", "https://host/x"],
  // An all-digit password reads as a port and is kept as typed: an accepted limit.
  ["https://u:12345?w@host/x", "https://u:12345?w@host/x"],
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

test("hiding too much, never too little: the last \"@\" is in the query, so the host goes with the password", () => {
  expect(withoutPassword("https://u:p#w@host?q=a@b")).toBe("https://b");
});

test("a password with an unencoded \"?\" is said to be a password", () => {
  expect(userInfoShape("https://u:p?w@host/x")).toBe("password");
});

test("no \":\" in the authority, but one before an \"@\" that comes before the first \"/\": the reading that hides more wins", () => {
  expect(withoutPassword("https://h#x:y@host/x")).toBe("https://host/x");
  expect(userInfoShape("https://h?x:y@host/x")).toBe("password");
  // No "/" after the "@": a query's "@", the host kept (B129).
  expect(withoutPassword("https://host?q=u:p@x")).toBe("https://host?q=u:p@x");
});
