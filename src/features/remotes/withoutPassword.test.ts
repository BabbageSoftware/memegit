/** The clone retry's address: a password never kept, the host never lost. */
import { expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { userInfoShape, withoutPassword } from "./CloneDialog";

test.each([
  // The whole user part goes, the user name too: a token is often written there.
  ["https://u:pw@host/team/app.git", "https://host/team/app.git"],
  ["https://u@host/app.git", "https://host/app.git"],
  ["https://:pw@host/app.git", "https://host/app.git"],
  ["https://u:p@w@host/app.git", "https://host/app.git"],
  // The user part ends at the address's last "@", wherever it stands: an "@" in a path, a
  // query or a fragment takes the host with it (over-hidden, never under).
  ["https://u:pw@host?q=a@b", "https://b"],
  ["https://u:pw@host#a@b", "https://b"],
  ["https://host?q=u:p@x", "https://x"],
  ["https://host/x#u:p@y", "https://y"],
  ["https://host:8080/x?m=a@b", "https://b"],
  ["https://u:p?w@host/x", "https://host/x"],
  ["https://u:p/w@host/x", "https://host/x"],
  ["https://u:12345?w@host/x", "https://host/x"],
  ["https://u:12/sec@host/x", "https://host/x"],
  // No scheme at the very start: read from the start.
  ["foo_bar://u:p@h/x", "h/x"],
  // A plain sign-in name over a scheme that is not http(s) or ftp(s) is kept.
  ["git@host:team/app.git", "git@host:team/app.git"],
  ["ssh://deploy@host/app.git", "ssh://deploy@host/app.git"],
  ["u:pw@host:team/app.git", "host:team/app.git"],
  ["u:p@host:a://b", "host:a://b"],
])("%s is retried as %s", (address, retried) => {
  expect(withoutPassword(address)).toBe(retried);
});

test("what an http(s) address carries before the host", () => {
  expect(userInfoShape("https://u:pw@host?q=a@b")).toBe("password");
  expect(userInfoShape("https://host?q=u:p@x")).toBe("password");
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
  // No "/" after the "@": read the same way, the host goes with the user part (an "@" in a
  // query is an accepted limit; `https://h?x:y@host` holds a password).
  expect(withoutPassword("https://host?q=u:p@x")).toBe("https://x");
  expect(withoutPassword("https://h?x:y@host")).toBe("https://host");
});
