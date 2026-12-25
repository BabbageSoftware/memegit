/** The clone address's user part: `withoutPassword` and the hint `userInfoShape` gives. */
import { expect, test } from "vitest";
import { userInfoShape, withoutPassword } from "./CloneDialog";

test("withoutPassword drops the whole user part of an http(s) address: a token is often written as the user name", () => {
  expect(withoutPassword("https://alice:s3cret@git.example.com/team/app.git")).toBe("https://git.example.com/team/app.git");
  // A scheme only at the very start: the dialog hands over the address trimmed.
  expect(withoutPassword("  HTTP://bob:p%40ss@host/x  ")).toBe("host/x  ");
  expect(withoutPassword("HTTP://bob:p%40ss@host/x")).toBe("HTTP://host/x");
  expect(withoutPassword("https://:only@host/x")).toBe("https://host/x");
  expect(withoutPassword("https://alice@host/x")).toBe("https://host/x");
  expect(withoutPassword("git@host:team/app.git")).toBe("git@host:team/app.git");
  expect(withoutPassword("ssh://git@host/x")).toBe("ssh://git@host/x");
});

test("the user part ends at the address's last @, wherever it stands; nothing before it is kept", () => {
  expect(withoutPassword("https://alice:p@ss@host/x")).toBe("https://host/x");
  expect(withoutPassword("https://alice:p:a@ss@host:8443/x.git")).toBe("https://host:8443/x.git");
  // An @ after the first / takes the host with it: over-hidden, never under.
  expect(withoutPassword("https://host/x@y")).toBe("https://y");
  expect(withoutPassword("https://alice:pw@host/x@y")).toBe("https://y");
  expect(withoutPassword("ssh://git:secret@host/x")).toBe("ssh://host/x");
  expect(withoutPassword("git@host:path")).toBe("git@host:path");
  expect(withoutPassword("alice:pw@host:path")).toBe("host:path");
  expect(withoutPassword("https://h?x:y@host/x")).toBe("https://host/x");
  // A local path is kept whole.
  expect(withoutPassword("/Users/me/a@b:c")).toBe("/Users/me/a@b:c");
});

test("userInfoShape reads the user part the same way", () => {
  expect(userInfoShape("https://alice:p@ss@host/x")).toBe("password");
  expect(userInfoShape("https://a@b:c@host/x")).toBe("password");
  expect(userInfoShape("https://alice@host/x")).toBe("user");
  expect(userInfoShape("https://al@ice@host/x")).toBe("user");
  // An @ in the path is no user name: no hint.
  expect(userInfoShape("https://host/x@y")).toBe("none");
  expect(userInfoShape("https://@host/x")).toBe("none");
  expect(userInfoShape("https://host/x:y@z")).toBe("password");
  expect(userInfoShape("https://host/x")).toBe("none");
  expect(userInfoShape("https://alice:pw@host/x")).toBe("password");
});
