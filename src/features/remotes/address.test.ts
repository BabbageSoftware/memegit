import { expect, test } from "vitest";
import { withoutPassword } from "./CloneDialog";

test("withoutPassword drops only the password of an http(s) address", () => {
  expect(withoutPassword("https://alice:s3cret@git.example.com/team/app.git")).toBe("https://alice@git.example.com/team/app.git");
  expect(withoutPassword("  HTTP://bob:p%40ss@host/x  ")).toBe("  HTTP://bob@host/x  ");
  expect(withoutPassword("https://:only@host/x")).toBe("https://host/x");
  expect(withoutPassword("https://alice@host/x")).toBe("https://alice@host/x");
  expect(withoutPassword("git@host:team/app.git")).toBe("git@host:team/app.git");
  expect(withoutPassword("ssh://git@host/x")).toBe("ssh://git@host/x");
});
