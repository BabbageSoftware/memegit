import { expect, test } from "vitest";
import { userInfoShape, withoutPassword } from "./CloneDialog";

test("withoutPassword drops only the password of an http(s) address", () => {
  expect(withoutPassword("https://alice:s3cret@git.example.com/team/app.git")).toBe("https://alice@git.example.com/team/app.git");
  expect(withoutPassword("  HTTP://bob:p%40ss@host/x  ")).toBe("  HTTP://bob@host/x  ");
  expect(withoutPassword("https://:only@host/x")).toBe("https://host/x");
  expect(withoutPassword("https://alice@host/x")).toBe("https://alice@host/x");
  expect(withoutPassword("git@host:team/app.git")).toBe("git@host:team/app.git");
  expect(withoutPassword("ssh://git@host/x")).toBe("ssh://git@host/x");
});

test("the user part ends at the last @ before the first / (as the core reads it); the password is all after its first :", () => {
  expect(withoutPassword("https://alice:p@ss@host/x")).toBe("https://alice@host/x");
  expect(withoutPassword("https://alice:p:a@ss@host:8443/x.git")).toBe("https://alice@host:8443/x.git");
  expect(withoutPassword("https://alice@host/x")).toBe("https://alice@host/x");
  // An @ after the first / is path.
  expect(withoutPassword("https://host/x@y")).toBe("https://host/x@y");
  expect(withoutPassword("https://alice:pw@host/x@y")).toBe("https://alice@host/x@y");
  expect(withoutPassword("ssh://git:secret@host/x")).toBe("ssh://git@host/x");
  expect(withoutPassword("git@host:path")).toBe("git@host:path");
  // Shapes that cannot be split with certainty keep none of their user part.
  expect(withoutPassword("alice:pw@host:path")).toBe("host:path");
  expect(withoutPassword("https://h?x:y@host/x")).toBe("https://host/x");
});

test("userInfoShape reads the user part the same way", () => {
  expect(userInfoShape("https://alice:p@ss@host/x")).toBe("password");
  expect(userInfoShape("https://a@b:c@host/x")).toBe("password");
  expect(userInfoShape("https://alice@host/x")).toBe("user");
  expect(userInfoShape("https://al@ice@host/x")).toBe("user");
  expect(userInfoShape("https://host/x@y")).toBe("none");
  expect(userInfoShape("https://host/x:y@z")).toBe("none");
  expect(userInfoShape("  https://alice:pw@host/x ")).toBe("password");
});
