/** Which server a remote's address points at (`hostOf`) and what it is called (`serverName`). */
import { expect, test } from "vitest";
import { hostOf, serverName } from "./host";

const github = { kind: "github", host: "github.com" };

test("an SSH address in Git's short form gives its host", () => {
  expect(hostOf("git@github.com:owner/repo.git")).toEqual(github);
  expect(hostOf("git@gitlab.com:group/sub/repo.git")).toEqual({ kind: "gitlab", host: "gitlab.com" });
  expect(hostOf("git@bitbucket.org:team/repo.git")).toEqual({ kind: "bitbucket", host: "bitbucket.org" });
  // No user part.
  expect(hostOf("github.com:owner/repo.git")).toEqual(github);
  expect(hostOf("git@git.example.com:team/app.git")).toEqual({ kind: "other", host: "git.example.com" });
});

test("an ssh:// address gives its host, with or without a port", () => {
  expect(hostOf("ssh://git@github.com/owner/repo.git")).toEqual(github);
  expect(hostOf("ssh://git@github.com:22/owner/repo.git")).toEqual(github);
  expect(hostOf("ssh://git@gitlab.com:2222/owner/repo")).toEqual({ kind: "gitlab", host: "gitlab.com" });
  expect(hostOf("git+ssh://git@bitbucket.org/team/repo.git")).toEqual({ kind: "bitbucket", host: "bitbucket.org" });
});

test("an https:// address gives its host, with a port and with a user part already cut", () => {
  expect(hostOf("https://github.com/owner/repo.git")).toEqual(github);
  expect(hostOf("https://github.com:443/owner/repo.git")).toEqual(github);
  expect(hostOf("https://alice@github.com/owner/repo.git")).toEqual(github);
  expect(hostOf("http://git.example.com:8080/x.git")).toEqual({ kind: "other", host: "git.example.com" });
  expect(hostOf("https://github.com")).toEqual(github);
  expect(hostOf("https://github.com?x#y")).toEqual(github);
});

test("letter case is ignored and one trailing dot is dropped", () => {
  expect(hostOf("https://GitHub.COM/owner/repo.git")).toEqual(github);
  expect(hostOf("GIT@GITLAB.COM:o/r.git")).toEqual({ kind: "gitlab", host: "gitlab.com" });
  expect(hostOf("https://github.com./owner/repo.git")).toEqual(github);
  expect(hostOf("git@bitbucket.org.:o/r.git")).toEqual({ kind: "bitbucket", host: "bitbucket.org" });
  expect(hostOf("HTTPS://Git.Example.COM/x")).toEqual({ kind: "other", host: "git.example.com" });
});

test("only an exact host counts: look-alikes are another server", () => {
  expect(hostOf("https://github.com.evil.example/o/r.git")).toEqual({ kind: "other", host: "github.com.evil.example" });
  expect(hostOf("https://notgithub.com/o/r.git")).toEqual({ kind: "other", host: "notgithub.com" });
  expect(hostOf("https://www.github.com/o/r.git")).toEqual({ kind: "other", host: "www.github.com" });
  expect(hostOf("https://github.com@evil.example/o/r.git")).toEqual({ kind: "other", host: "evil.example" });
  expect(hostOf("github.com@evil.example:o/r.git")).toEqual({ kind: "other", host: "evil.example" });
  expect(hostOf("ssh://github.com@evil.example/o/r.git")).toEqual({ kind: "other", host: "evil.example" });
  expect(hostOf("https://github.com..")).toEqual({ kind: "other", host: null });
  expect(hostOf("https://evil.example/github.com")).toEqual({ kind: "other", host: "evil.example" });
  expect(hostOf("https://evil.example#@github.com")).toEqual({ kind: "other", host: "evil.example" });
  expect(hostOf("https://evil.example?@github.com/")).toEqual({ kind: "other", host: "evil.example" });
  expect(hostOf("https://evil.example\\@github.com/")).toEqual({ kind: "other", host: null });
  // A Kelvin sign is not a k, though it lowercases to one.
  expect(hostOf("https://bitbuc\u212Aet.org/o/r.git")).toEqual({ kind: "other", host: null });
  // A name an object has by inheritance is not a known server.
  expect(hostOf("https://constructor/o/r.git")).toEqual({ kind: "other", host: "constructor" });
  expect(hostOf("git@__proto__:o/r.git")).toEqual({ kind: "other", host: "__proto__" });
});

test("an IPv6 literal is another server, its host the bracketed literal", () => {
  expect(hostOf("ssh://git@[::1]:22/o/r.git")).toEqual({ kind: "other", host: "[::1]" });
  expect(hostOf("https://[2001:DB8::1]/o/r.git")).toEqual({ kind: "other", host: "[2001:db8::1]" });
  expect(hostOf("git@[fe80::1]:o/r.git")).toEqual({ kind: "other", host: "[fe80::1]" });
  expect(hostOf("https://[github.com]/o/r.git")).toEqual({ kind: "other", host: null });
  expect(hostOf("https://[::1/o/r.git")).toEqual({ kind: "other", host: null });
});

test("a local path is another server with no host", () => {
  for (const path of ["/Users/me/repos/app.git", "./app", "../app.git", "~/app.git", "app.git", "file:///Users/me/app.git", "file://localhost/x", "FILE:///x"]) {
    expect(hostOf(path), path).toEqual({ kind: "other", host: null });
  }
  // A colon after the first slash is part of a path.
  expect(hostOf("/tmp/github.com:o/r.git")).toEqual({ kind: "other", host: null });
  expect(hostOf("./github.com:o/r.git")).toEqual({ kind: "other", host: null });
});

test("empty, missing and garbage text is another server with no host", () => {
  for (const text of [null, undefined, "", " ", ":", "@", "@:", "git@:o/r", "https://", "https:///o/r", "https://:443/x", "https://github.com:x/o", "https://github.com:443x/o", "ssh://git@/o", "https://exa mple.com/x", " https://github.com/o/r", "https://github.com/o/r\n", "https://-github.com/x", "https://github-.com/x", "https://gith\u00fcb.com/x", "a@b@github.com:x", "\u0000", "git@github.com"]) {
    expect(hostOf(text), JSON.stringify(text)).toEqual({ kind: "other", host: null });
  }
  // Far longer than any host name.
  expect(hostOf(`https://${"a".repeat(300)}.com/x`)).toEqual({ kind: "other", host: null });
});

test("serverName names a known server, else its host, else nothing", () => {
  expect(serverName({ kind: "github", host: "github.com" })).toBe("GitHub");
  expect(serverName({ kind: "gitlab", host: "gitlab.com" })).toBe("GitLab");
  expect(serverName({ kind: "bitbucket", host: "bitbucket.org" })).toBe("Bitbucket");
  expect(serverName({ kind: "other", host: "git.example.com" })).toBe("git.example.com");
  expect(serverName({ kind: "other", host: null })).toBeNull();
});
