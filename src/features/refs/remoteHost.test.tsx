/**
 * Tests of the server icon on each remote's line in the sidebar (`RefsPanel.tsx`).
 */
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  refsList: vi.fn(),
  forecast: vi.fn(() => Promise.resolve("Unknown")),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: quiet, repoChanged: quiet } };
});

import { HOST_MARKS, SERVER_GLYPH } from "../icons/hostPaths";
import { RefsPanel } from "./RefsPanel";

const at = (name: string, address: string | null) => ({ name, address, separate_push: false, holds_secret: false });
const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: ["disk", "lab", "mirror", "origin", "team", "v6"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
  remote_addresses: [
    at("disk", "/srv/app.git"),
    at("lab", "https://GitLab.com/g/app.git"),
    at("mirror", "ssh://git@git.example.com:2222/app.git"),
    at("origin", "git@github.com:o/app.git"),
    at("team", "git@bitbucket.org:t/app.git"),
    at("v6", "https://github.com.evil.example/o/app.git"),
  ],
};

beforeEach(() => {
  vi.clearAllMocks();
  commands.refsList.mockResolvedValue(refs);
});
afterEach(cleanup);

/** A remote's line: the element its name sits in. */
async function line(name: string) {
  const group = await screen.findByRole("group", { name: "Remote (0)" });
  return within(group).getByText(name).parentElement!;
}

test("each remote's line starts with its server's icon, hidden from assistive technology", async () => {
  render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
  const expected: [string, string][] = [
    ["origin", HOST_MARKS.github],
    ["lab", HOST_MARKS.gitlab],
    ["team", HOST_MARKS.bitbucket],
    ["mirror", SERVER_GLYPH],
    ["disk", SERVER_GLYPH],
    // A look-alike host is another server.
    ["v6", SERVER_GLYPH],
  ];
  for (const [name, d] of expected) {
    const l = await line(name);
    const icon = l.firstElementChild!;
    expect(icon.tagName.toLowerCase(), name).toBe("svg");
    expect(icon.getAttribute("aria-hidden"), name).toBe("true");
    expect(icon.querySelector("path")!.getAttribute("d"), name).toBe(d);
    expect(icon.nextElementSibling!.textContent, name).toBe(name);
  }
});

test("the line says the server's name to a screen reader: a known server's, else its host; nothing for a local path", async () => {
  render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
  const said = async (name: string) => [...(await line(name)).querySelectorAll(".sr-only")].map((e) => e.textContent).join("");
  expect(await said("origin")).toBe(", on GitHub");
  expect(await said("lab")).toBe(", on GitLab");
  expect(await said("team")).toBe(", on Bitbucket");
  expect(await said("mirror")).toBe(", on git.example.com");
  expect(await said("v6")).toBe(", on github.com.evil.example");
  expect(await said("disk")).toBe("");
  // Read in order: `origin, on GitHub`, then the active chip.
  expect((await line("origin")).textContent).toBe("origin, on GitHubno branches yetactive");
});

test("the line's tip is the address as before", async () => {
  render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
  expect((await line("origin")).getAttribute("title")).toBe("git@github.com:o/app.git");
});
