/**
 * Tests of the references sidebar (`RefsPanel.tsx`) against stand-in core commands: its
 * sections and lines, HEAD, folds and folders, the filter, menus and double-clicks, drags and
 * drops, remotes, priority branches and worktrees.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createRef } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  refsList: vi.fn(),
  // Over the current branch's line a drag asks for the ghost.
  forecast: vi.fn(() => Promise.resolve("Unknown")),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: quiet, repoChanged: quiet } };
});

import { currentDrag, dropAt, setDropTarget, type DropAt } from "../drag/drag";
import { forgetFolds, foldsOf } from "./folds";
import { RefsPanel, type RefsHandle } from "./RefsPanel";

const oid = (c: string) => c.repeat(40);

const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat/x", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 2, behind: 1, is_head: true, worktree: null },
  ],
  // Shown under origin as `trunk`: no line of Remote reads like a local one.
  remotes: [{ name: "origin/trunk", oid: oid("a") }],
  tags: [
    { name: "v1.0", oid: oid("f") },
    { name: "on-a-blob", oid: null },
  ],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};

beforeEach(() => {
  vi.clearAllMocks();
  commands.refsList.mockResolvedValue(refs);
});
afterEach(cleanup);

test("RefsPanel groups Local, Remote, Tags, Stashes and marks HEAD", async () => {
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  expect(within(local).getByText("feat/x")).toBeTruthy();
  const main = within(local).getByRole("button", { name: /^main/ });
  expect(main.getAttribute("aria-current")).toBe("true");
  expect(within(main).getByText("HEAD")).toBeTruthy();
  expect(main.textContent).toContain("↑2");
  expect(main.textContent).toContain("↓1");
  expect(within(local).getByRole("button", { name: /^feat\/x/ }).getAttribute("aria-current")).toBeNull();
  expect(within(screen.getByRole("group", { name: /Remote/ })).getByText("trunk")).toBeTruthy();
  expect(within(screen.getByRole("group", { name: /Tags/ })).getByText("v1.0")).toBeTruthy();
  expect(within(screen.getByRole("group", { name: /Stashes/ })).getByText(/WIP on main: tidy/)).toBeTruthy();
  expect(commands.refsList).toHaveBeenCalledWith(2);
});

test("ref names render as text", async () => {
  commands.refsList.mockResolvedValue({
    ...refs,
    locals: [{ name: "<img src=x>", oid: oid("d"), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null }],
  });
  const { container } = render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  expect(await screen.findByText("<img src=x>")).toBeTruthy();
  expect(container.querySelector("img")).toBeNull();
});

test("names from Git reach the lines, their tips and their spoken names only as one visible line", async () => {
  const rlo = String.fromCodePoint(0x202e);
  commands.refsList.mockResolvedValue({
    ...refs,
    head: { Branch: "main" },
    locals: [
      { name: `a${rlo}b`, oid: oid("d"), upstream: `origin/u${rlo}p`, upstream_configured: true, upstream_remote: "origin", upstream_branch: `u${rlo}p`, ahead: 1, behind: 0, is_head: false, worktree: null },
      refs.locals[1],
    ],
    remotes: [{ name: `gone/s${rlo}t`, oid: oid("a") }],
    tags: [{ name: `t${rlo}1`, oid: oid("f") }],
    stashes: [{ index: 0, message: `WIP${rlo}\nsecond`, oid: oid("c") }],
  });
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  const line = within(local).getByRole("button", { name: /^a\[U\+202E\]b/ });
  expect(line.textContent).not.toContain(rlo);
  expect(line.getAttribute("title")).toBe("origin/u[U+202E]p");
  expect(within(line).getByText("↑1").getAttribute("title")).toBe("1 ahead of and 0 behind origin/u[U+202E]p");
  expect(screen.getByRole("button", { name: "Actions for a[U+202E]b" })).toBeTruthy();
  const tags = screen.getByRole("group", { name: /Tags/ });
  expect(within(tags).getByText("t[U+202E]1")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Actions for t[U+202E]1" })).toBeTruthy();
  const remote = screen.getByRole("group", { name: /Remote/ });
  expect(within(remote).getByText("gone/s[U+202E]t")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Actions for gone/s[U+202E]t" })).toBeTruthy();
  const stashes = screen.getByRole("group", { name: /Stashes/ });
  const message = within(stashes).getByText("WIP[U+202E][U+000A]second");
  expect(message.closest("[title]")?.getAttribute("title")).toBe("WIP[U+202E][U+000A]second");
});

test("an unborn branch's name is one visible line", async () => {
  const rlo = String.fromCodePoint(0x202e);
  commands.refsList.mockResolvedValue({ ...refs, head: { Unborn: `n${rlo}w` }, locals: [] });
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  expect(within(local).getByText("n[U+202E]w")).toBeTruthy();
});

test("choosing a branch jumps to its commit", async () => {
  const onJump = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={onJump} />);
  fireEvent.click(await screen.findByRole("button", { name: /^feat\/x/ }));
  expect(onJump).toHaveBeenCalledWith(oid("b"));
});

test("remote branches and tags jump to their commit; a tag with none is plain text", async () => {
  const onJump = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={onJump} />);
  fireEvent.click(await screen.findByRole("button", { name: "trunk" }));
  fireEvent.click(screen.getByRole("button", { name: "v1.0" }));
  expect(onJump.mock.calls).toEqual([[oid("a")], [oid("f")]]);
  expect(screen.getByText("on-a-blob")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "on-a-blob" })).toBeNull();
});

test("a double-click on a local or a remote branch's line asks to switch to it; each click of the pair still jumps", async () => {
  const onJump = vi.fn();
  const onSwitch = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={onJump} onSwitch={onSwitch} onMenu={() => {}} />);
  const feat = await screen.findByRole("button", { name: /^feat\/x/ });
  fireEvent.click(feat);
  fireEvent.click(feat);
  fireEvent.doubleClick(feat);
  expect(onJump.mock.calls).toEqual([[oid("b")], [oid("b")]]);
  expect(onSwitch.mock.calls).toEqual([[{ kind: "Local", name: "feat/x", oid: oid("b"), isHead: false }]]);
  // The current branch's line hands itself over too: the menu's switch, which it has not, decides.
  fireEvent.doubleClick(screen.getByRole("button", { name: /^main/ }));
  expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Local", name: "main", oid: oid("a"), isHead: true });
  fireEvent.doubleClick(screen.getByRole("button", { name: "trunk" }));
  expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Remote", name: "origin/trunk", oid: oid("a") });
  expect(onSwitch).toHaveBeenCalledTimes(3);
});

test("a double-click on a tag, a stash, a line's menu button, a heading or the plus asks for nothing", async () => {
  const onSwitch = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onSwitch={onSwitch} onMenu={() => {}} />);
  fireEvent.doubleClick(await screen.findByRole("button", { name: "v1.0" }));
  fireEvent.doubleClick(screen.getByRole("button", { name: /WIP on main: tidy/ }));
  fireEvent.doubleClick(screen.getByRole("button", { name: "Actions for feat/x" }));
  fireEvent.doubleClick(screen.getByRole("button", { name: /^Local/ }));
  fireEvent.doubleClick(screen.getByRole("button", { name: "Add remote" }));
  expect(onSwitch).not.toHaveBeenCalled();
});

test("a double-click on the detached HEAD's line asks for nothing; a remote's line hands the remote over", async () => {
  commands.refsList.mockResolvedValue({ ...refs, head: { Detached: oid("e") }, remotes: [], remote_names: ["origin"], active_remote: "origin" });
  const onSwitch = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onSwitch={onSwitch} onMenu={() => {}} />);
  fireEvent.doubleClick(await screen.findByRole("button", { name: /detached at eeeeeee/ }));
  expect(onSwitch).not.toHaveBeenCalled();
  // The menu's own entry decides: on the active remote, as here, it does nothing.
  fireEvent.doubleClick(screen.getByText("no branches yet"));
  expect(onSwitch.mock.calls).toEqual([[{ kind: "RemoteRepo", name: "origin" }]]);
});

test("a detached HEAD is shown and marked", async () => {
  commands.refsList.mockResolvedValue({ ...refs, head: { Detached: oid("e") } });
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  const head = within(local).getByRole("button", { name: /detached at eeeeeee/ });
  expect(head.getAttribute("aria-current")).toBe("true");
});

/** The current branch's highlight: a tint and a 2 px bar on the left edge, inside the line. */
const HIGHLIGHT = ["bg-accent/15", "before:absolute", "before:inset-y-0", "before:left-0", "before:w-0.5", "before:bg-accent"];
/** The positioned box of the line whose button is named `name`. */
const lineBox = (name: RegExp) => screen.getByRole("button", { name }).closest<HTMLElement>("div.absolute")!;
const lit = (box: HTMLElement) => HIGHLIGHT.every((c) => box.classList.contains(c));

test("the current branch's line is highlighted along its whole width; another line is not", async () => {
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} />);
  await screen.findByText("feat/x");
  const main = lineBox(/^main/);
  expect(lit(main)).toBe(true);
  // The whole line: the box that holds the line's button and its menu button.
  expect(within(main).getByRole("button", { name: "Actions for main" })).toBeTruthy();
  expect(lit(lineBox(/^feat\/x/))).toBe(false);
  expect(lit(lineBox(/^v1\.0/))).toBe(false);
  // The name stays semibold; the HEAD chip stays.
  expect(screen.getByRole("button", { name: /^main/ }).className).toContain("font-semibold");
  expect(within(main).getByText("HEAD")).toBeTruthy();
});

test("on the current branch's line the counts and the menu button are fg; on another line they stay fg-muted", async () => {
  commands.refsList.mockResolvedValue({ ...refs, locals: refs.locals.map((b) => ({ ...b, ahead: 1, behind: 1 })) });
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} />);
  await screen.findByText("feat/x");
  const counts = (name: RegExp) => within(lineBox(name)).getByText("↑1 ↓1");
  const menu = (label: string) => screen.getByRole("button", { name: label });
  expect(counts(/^main/).classList.contains("text-fg")).toBe(true);
  expect(counts(/^main/).classList.contains("text-fg-muted")).toBe(false);
  expect(menu("Actions for main").classList.contains("text-fg")).toBe(true);
  expect(menu("Actions for main").classList.contains("text-fg-muted")).toBe(false);
  expect(counts(/^feat\/x/).classList.contains("text-fg-muted")).toBe(true);
  expect(counts(/^feat\/x/).classList.contains("text-fg")).toBe(false);
  expect(menu("Actions for feat/x").classList.contains("text-fg-muted")).toBe(true);
  expect(menu("Actions for feat/x").classList.contains("text-fg")).toBe(false);
});

test("with HEAD detached no line is highlighted", async () => {
  commands.refsList.mockResolvedValue({ ...refs, head: { Detached: oid("e") }, locals: refs.locals.map((b) => ({ ...b, is_head: false, worktree: null })) });
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  await screen.findByText("feat/x");
  for (const name of [/detached at eeeeeee/, /^main/, /^feat\/x/]) expect(lit(lineBox(name)), String(name)).toBe(false);
});

test("refresh re-reads the references and a failure is reported", async () => {
  const onError = vi.fn();
  const handle = createRef<RefsHandle>();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onError={onError} ref={handle} />);
  await screen.findByText("feat/x");
  commands.refsList.mockRejectedValue({ kind: "Io", message: "gone", detail: null });
  handle.current!.refresh();
  await vi.waitFor(() => expect(onError).toHaveBeenCalledWith({ kind: "Io", message: "gone", detail: null }));
  expect(commands.refsList).toHaveBeenCalledTimes(2);
});

test("a long list keeps only the lines in view in the document", async () => {
  const tags = Array.from({ length: 2000 }, (_, i) => ({ name: `tag-${String(i).padStart(4, "0")}`, oid: null }));
  commands.refsList.mockResolvedValue({ ...refs, tags });
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  const group = await screen.findByRole("group", { name: "Tags (2000)" });
  expect(within(group).getByText("tag-0000")).toBeTruthy();
  expect(within(group).queryByText("tag-1500")).toBeNull();
  expect(group.childElementCount).toBeLessThan(100);
  const nav = screen.getByRole("navigation", { name: "References" });
  nav.scrollTop = 1500 * 26;
  fireEvent.scroll(nav);
  expect(await screen.findByText("tag-1500")).toBeTruthy();
  expect(screen.queryByText("tag-0000")).toBeNull();
});

test("a section folds away", async () => {
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /Tags/, expanded: true }));
  expect(screen.queryByText("v1.0")).toBeNull();
  expect(screen.getByRole("button", { name: /Tags/, expanded: false })).toBeTruthy();
});

describe("the filter", () => {
  const filterRefs: Refs_Serialize = {
    ...refs,
    remotes: [
      { name: "origin/main", oid: oid("a") },
      { name: "origin/Feat-y", oid: oid("d") },
    ],
    tags: [
      { name: "v1.0", oid: oid("f") },
      { name: "feature-freeze", oid: oid("e") },
      { name: "on-a-blob", oid: null },
    ],
  };
  const field = () => screen.getByRole("searchbox", { name: "Filter references" });
  const type = (text: string) => fireEvent.change(field(), { target: { value: text } });

  test("a filter keeps the lines whose name contains the text, whatever the case", async () => {
    commands.refsList.mockResolvedValue(filterRefs);
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    expect(field().getAttribute("placeholder")).toBe("Filter");
    type("FEAT");
    expect(within(screen.getByRole("group", { name: "Local (1)" })).getByText("feat/x")).toBeTruthy();
    expect(within(screen.getByRole("group", { name: "Remote (1)" })).getByText("Feat-y")).toBeTruthy();
    expect(within(screen.getByRole("group", { name: "Tags (1)" })).getByText("feature-freeze")).toBeTruthy();
    expect(screen.getByRole("group", { name: "Stashes (0)" })).toBeTruthy();
    for (const gone of ["main", "origin/main", "v1.0", "on-a-blob", "WIP on main: tidy"]) expect(screen.queryByText(gone)).toBeNull();
  });

  test("a stash is kept by its message", async () => {
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    type("tidy");
    expect(within(screen.getByRole("group", { name: "Stashes (1)" })).getByText(/WIP on main: tidy/)).toBeTruthy();
    expect(screen.getByRole("group", { name: "Local (0)" })).toBeTruthy();
  });

  test("sections that keep a line show open while the field has text, and go back when it is emptied", async () => {
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    fireEvent.click(screen.getByRole("button", { name: /Tags/, expanded: true }));
    expect(screen.queryByText("v1.0")).toBeNull();
    type("v1");
    expect(screen.getByText("v1.0")).toBeTruthy();
    expect(screen.getByRole("button", { name: /Tags/, expanded: true })).toBeTruthy();
    // While the text stays, a heading still folds its section.
    fireEvent.click(screen.getByRole("button", { name: /Tags/, expanded: true }));
    expect(screen.queryByText("v1.0")).toBeNull();
    type("");
    expect(screen.queryByText("v1.0")).toBeNull();
    expect(screen.getByRole("button", { name: /Tags/, expanded: false })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Local/, expanded: true })).toBeTruthy();
    expect(screen.getByText("feat/x")).toBeTruthy();
    // New text starts with every section open again.
    type("v1");
    expect(screen.getByText("v1.0")).toBeTruthy();
  });

  test("an unborn branch's line is kept by its name, and dropped when the text is not in it", async () => {
    commands.refsList.mockResolvedValue({ ...refs, head: { Unborn: "trunk" }, locals: [] });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const local = () => screen.getByRole("group", { name: /Local/ });
    await screen.findByRole("group", { name: /Local/ });
    expect(within(local()).getByText("trunk")).toBeTruthy();
    type("RUN");
    expect(within(local()).getByText("trunk")).toBeTruthy();
    type("zzz");
    expect(within(local()).queryByText("trunk")).toBeNull();
  });

  test("Escape in the field empties it", async () => {
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    type("v1");
    expect(screen.queryByText("feat/x")).toBeNull();
    fireEvent.keyDown(field(), { key: "Escape" });
    expect((field() as HTMLInputElement).value).toBe("");
    expect(screen.getByText("feat/x")).toBeTruthy();
  });

  test("nothing kept", async () => {
    const { container } = render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    // Said through a polite live region that is always in the document, empty while something is kept.
    const live = () => container.querySelectorAll('[aria-live="polite"]');
    expect(live()).toHaveLength(1);
    const region = live()[0];
    expect(region.className).toContain("sr-only");
    expect(region.hasAttribute("role")).toBe(false);
    expect(region.textContent).toBe("");
    type("feat");
    expect(live()[0]).toBe(region);
    expect(region.textContent).toBe("");
    type("zzz");
    expect(live()[0]).toBe(region);
    expect(region.textContent).toBe("No reference matches.");
    // The visible sentence is plain text, without a role.
    const shown = screen.getAllByText("No reference matches.").filter((e) => e !== region);
    expect(shown).toHaveLength(1);
    expect(shown[0].hasAttribute("role")).toBe(false);
    expect(screen.queryByRole("status")).toBeNull();
    type("");
    expect(live()[0]).toBe(region);
    expect(region.textContent).toBe("");
    expect(screen.queryAllByText("No reference matches.")).toEqual([]);
  });

  test("2,000 tags and a filter matching all of them render no more lines than the view holds", async () => {
    const tags = Array.from({ length: 2000 }, (_, i) => ({ name: `tag-${String(i).padStart(4, "0")}`, oid: null }));
    commands.refsList.mockResolvedValue({ ...refs, tags });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByRole("group", { name: "Tags (2000)" });
    type("TAG-");
    const group = screen.getByRole("group", { name: "Tags (2000)" });
    expect(within(group).getByText("tag-0000")).toBeTruthy();
    expect(within(group).queryByText("tag-1500")).toBeNull();
    expect(group.childElementCount).toBeLessThan(100);
  });
});

test("a section heading shows its icon and its count at the right", async () => {
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
  await screen.findByText("feat/x");
  for (const [name, count] of [["Local", 2], ["Remote", 1], ["Tags", 2], ["Stashes", 1]] as const) {
    const heading = screen.getByRole("button", { name: `${name} ${count}`, expanded: true });
    // The chevron and the section's icon, both hidden: the words name the heading.
    expect(heading.querySelectorAll("svg").length).toBe(2);
    expect(heading.querySelectorAll("svg[aria-hidden]").length).toBe(2);
    expect(heading.lastElementChild?.textContent).toBe(String(count));
    expect(heading.lastElementChild?.className).toContain("ml-auto");
  }
});

test("rows with a menu have a visible button that opens it; only that button says it opens a menu", async () => {
  const onMenu = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={onMenu} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  const jump = within(local).getByRole("button", { name: /^feat\/x/ });
  expect(jump.getAttribute("aria-haspopup")).toBeNull();
  const more = within(local).getByRole("button", { name: "Actions for feat/x" });
  expect(more.getAttribute("aria-haspopup")).toBe("menu");
  fireEvent.click(more);
  expect(onMenu).toHaveBeenCalledWith({ kind: "Local", name: "feat/x", oid: oid("b"), isHead: false }, expect.any(Number), expect.any(Number));
  fireEvent.click(within(screen.getByRole("group", { name: /Stashes/ })).getByRole("button", { name: "Actions for stash 0" }));
  expect(onMenu).toHaveBeenLastCalledWith({ kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" }, expect.any(Number), expect.any(Number));
  // A tag that names no commit has no menu.
  expect(screen.queryByRole("button", { name: "Actions for on-a-blob" })).toBeNull();
});

test("a stash jumps to its commit, which no graph walk reaches (the graph says nothing of a limit)", async () => {
  const onJump = vi.fn();
  render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={onJump} />);
  const stashes = await screen.findByRole("group", { name: /Stashes/ });
  fireEvent.click(within(stashes).getByText(/WIP on main: tidy/));
  expect(onJump).toHaveBeenCalledWith(oid("c"));
});

describe("dragging from the list", () => {
  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
  });
  afterEach(() => {
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    vi.restoreAllMocks();
  });

  /** Presses `el` and moves the pointer 20 px; returns what is dragged, if anything. */
  function drag(el: Element) {
    fireEvent.pointerDown(el, { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(el, { clientX: 30, clientY: 10, pointerId: 1, buttons: 1 });
    const source = currentDrag()?.source ?? null;
    fireEvent.pointerUp(el, { clientX: 30, clientY: 10, pointerId: 1 });
    return source;
  }

  test("another branch, a remote branch and a tag with a commit are dragged, held by the list", async () => {
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const nav = await screen.findByRole("navigation", { name: "References" });
    expect(drag(screen.getByRole("button", { name: /^feat\/x/ }))).toEqual({ kind: "Ref", target: { kind: "Local", name: "feat/x", oid: oid("b"), isHead: false } });
    expect(Element.prototype.setPointerCapture).toHaveBeenLastCalledWith(1);
    expect(vi.mocked(Element.prototype.setPointerCapture).mock.contexts.at(-1)).toBe(nav);
    expect(drag(screen.getByRole("button", { name: "trunk" }))).toEqual({ kind: "Ref", target: { kind: "Remote", name: "origin/trunk", oid: oid("a") } });
    expect(drag(screen.getByRole("button", { name: "v1.0" }))).toEqual({ kind: "Ref", target: { kind: "Tag", name: "v1.0", oid: oid("f") } });
  });

  /** A press on `el` with its `mousedown`; true when that mousedown's default was cancelled. */
  function pressDefaultCancelled(el: Element, over: Partial<PointerEventInit> = {}) {
    fireEvent.pointerDown(el, { button: 0, clientX: 10, clientY: 10, pointerId: 1, ...over });
    const kept = fireEvent.mouseDown(el, { button: 0, clientX: 10, clientY: 10, ...over });
    fireEvent.pointerUp(el, { clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.mouseUp(el, { button: over.button ?? 0, clientX: 10, clientY: 10 });
    return !kept;
  }

  test("a press on a line that may be dragged cancels its mousedown's default; other presses keep it", async () => {
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const local = await screen.findByRole("group", { name: /Local/ });
    const feat = screen.getByRole("button", { name: /^feat\/x/ });
    expect(pressDefaultCancelled(feat)).toBe(true);
    expect(pressDefaultCancelled(feat, { button: 2 })).toBe(false);
    for (const key of ["metaKey", "ctrlKey", "shiftKey", "altKey"]) expect(pressDefaultCancelled(feat, { [key]: true })).toBe(false);
    // The current branch can be dragged too.
    expect(pressDefaultCancelled(within(local).getByRole("button", { name: /^main/ }))).toBe(true);
    expect(pressDefaultCancelled(within(screen.getByRole("group", { name: /Stashes/ })).getByText(/WIP on main: tidy/))).toBe(false);
  });

  test("a press on a line that may be dragged, released within 4 px, still jumps to the branch", async () => {
    const onJump = vi.fn();
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={onJump} />);
    const feat = await screen.findByRole("button", { name: /^feat\/x/ });
    fireEvent.pointerDown(feat, { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.mouseDown(feat, { button: 0, clientX: 10, clientY: 10 });
    fireEvent.pointerMove(feat, { clientX: 13, clientY: 10, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(feat, { clientX: 13, clientY: 10, pointerId: 1 });
    fireEvent.mouseUp(feat, { button: 0, clientX: 13, clientY: 10 });
    fireEvent.click(feat);
    expect(onJump).toHaveBeenCalledWith(oid("b"));
  });

  test("the current branch is dragged by name; a stash and a tag without a commit start no drag", async () => {
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const local = await screen.findByRole("group", { name: /Local/ });
    expect(drag(within(local).getByRole("button", { name: /^main/ }))).toEqual({ kind: "Ref", target: { kind: "Local", name: "main", oid: oid("a"), isHead: true } });
    vi.mocked(Element.prototype.setPointerCapture).mockClear();
    expect(drag(within(screen.getByRole("group", { name: /Stashes/ })).getByText(/WIP on main: tidy/))).toBeNull();
    expect(drag(screen.getByText("on-a-blob"))).toBeNull();
    expect(Element.prototype.setPointerCapture).not.toHaveBeenCalled();
  });
});

describe("the Remote heading's plus and a remote with no branches", () => {
  const bare: Refs_Serialize = { ...refs, remotes: [], remote_names: ["origin"], active_remote: "origin" };

  test("the fold button keeps its name, state and folding; the plus beside it adds a remote and does not fold", async () => {
    const onAddRemote = vi.fn();
    commands.refsList.mockResolvedValue(bare);
    render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={onAddRemote} />);
    const fold = await screen.findByRole("button", { name: "Remote 0", expanded: true });
    const plus = screen.getByRole("button", { name: "Add remote" });
    expect(plus.getAttribute("title")).toBe("Add remote");
    expect(plus.querySelectorAll("svg").length).toBe(1);
    expect(fold.contains(plus)).toBe(false);
    expect(plus.contains(fold)).toBe(false);
    expect(fold.parentElement).toBe(plus.parentElement);
    fireEvent.click(plus);
    expect(onAddRemote).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Remote 0", expanded: true })).toBe(fold);
    expect(screen.getByText("no branches yet")).toBeTruthy();
    fireEvent.click(fold);
    expect(screen.getByRole("button", { name: "Remote 0", expanded: false })).toBeTruthy();
    expect(screen.queryByText("no branches yet")).toBeNull();
    // Only the Remote heading has a plus.
    expect(screen.getAllByRole("button", { name: "Add remote" })).toHaveLength(1);
  });

  test("Tab reaches the fold button, then the plus", async () => {
    commands.refsList.mockResolvedValue(bare);
    render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={() => {}} />);
    const fold = await screen.findByRole("button", { name: "Remote 0" });
    const plus = screen.getByRole("button", { name: "Add remote" });
    const order = Array.from(document.querySelectorAll<HTMLElement>("button, input"));
    expect(order.indexOf(plus)).toBe(order.indexOf(fold) + 1);
    expect(plus.tabIndex).toBe(0);
    expect(fold.tabIndex).toBe(0);
  });

  test("a remote with no branch has a line with its name, no branches yet and its chip; not a button, only its menu's", async () => {
    commands.refsList.mockResolvedValue(bare);
    render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (0)" });
    const line = within(group).getByText("origin").parentElement!;
    expect(line.textContent).toBe("originno branches yetactive");
    expect(within(line).getByText("no branches yet").className).toContain("text-fg-muted");
    // Not a button; beside it only its menu's button.
    expect(line.closest("button")).toBeNull();
    expect(within(group).getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent)).toEqual([
      "Remote 0",
      "Add remote",
      "Actions for remote origin",
    ]);
  });

  test("a remote's line has as its tip the address the core gives, shown as text; none when the core gives none", async () => {
    commands.refsList.mockResolvedValue({
      ...bare,
      remote_names: ["origin", "bare"],
      remote_addresses: [
        { name: "origin", address: "git@github.com:o/app.git", separate_push: false },
        { name: "bare", address: null, separate_push: false },
      ],
    });
    render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (0)" });
    expect(within(group).getByText("origin").parentElement!.getAttribute("title")).toBe("git@github.com:o/app.git");
    expect(within(group).getByText("bare").parentElement!.getAttribute("title")).toBeNull();
  });

  test("a remote's name and address with control characters show them as text", async () => {
    commands.refsList.mockResolvedValue({
      ...bare,
      remote_names: ["or\u202Eigin"],
      active_remote: null,
      remote_addresses: [{ name: "or\u202Eigin", address: "https://github.com/o/\u202Er", separate_push: false }],
    });
    render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (0)" });
    const name = within(group).getByText("or[U+202E]igin");
    expect(name.parentElement!.getAttribute("title")).not.toContain("\u202E");
    expect(within(group).getByRole("button", { name: "Actions for remote or[U+202E]igin" })).toBeTruthy();
  });

  test("a remote with a branch does not say no branches yet", async () => {
    commands.refsList.mockResolvedValue({ ...refs, remote_names: ["origin"], active_remote: "origin" });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (1)" });
    expect(within(group).getByText("trunk")).toBeTruthy();
    expect(screen.queryByText("no branches yet")).toBeNull();
  });

  test("a remote's line says its branch count in words to a screen reader", async () => {
    commands.refsList.mockResolvedValue({ ...refs, remotes: [...refs.remotes, { name: "upstream/a", oid: oid("a") }, { name: "upstream/b", oid: oid("a") }], remote_names: ["origin", "upstream"], active_remote: "origin" });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (3)" });
    expect(within(group).getByText("origin").parentElement!.textContent).toBe("originactive1 branch");
    expect(within(group).getByText("upstream").parentElement!.textContent).toBe("upstream2 branches");
    // The words are for a screen reader; the line shows the number alone.
    expect(within(group).getAllByText(/^branch(es)?$/, { selector: ".sr-only" })).toHaveLength(2);
  });

  test("among two remotes, each has a line above its branches; only the one with no branch says so", async () => {
    commands.refsList.mockResolvedValue({ ...refs, remote_names: ["origin", "upstream"], active_remote: "origin" });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (1)" });
    expect(group.textContent).toBe("Remote 1originactive1 branchtrunkupstreamno branches yet");
  });

  test("the filter keeps or drops the line by the remote's name", async () => {
    commands.refsList.mockResolvedValue(bare);
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByText("no branches yet");
    const field = screen.getByRole("searchbox", { name: "Filter references" });
    fireEvent.change(field, { target: { value: "ORIG" } });
    expect(screen.getByText("no branches yet")).toBeTruthy();
    fireEvent.change(field, { target: { value: "feat" } });
    expect(screen.queryByText("no branches yet")).toBeNull();
  });

  test("with 2,000 tags the panel still draws fewer than 100 children", async () => {
    const tags = Array.from({ length: 2000 }, (_, i) => ({ name: `tag-${String(i).padStart(4, "0")}`, oid: null }));
    commands.refsList.mockResolvedValue({ ...bare, tags });
    render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={() => {}} />);
    await screen.findByText("no branches yet");
    const group = screen.getByRole("group", { name: "Tags (2000)" });
    expect(group.childElementCount).toBeLessThan(100);
    const all = screen.getByRole("navigation", { name: "References" }).firstElementChild!;
    const drawn = Array.from(all.children).reduce((n, g) => n + g.childElementCount, 0);
    expect(drawn).toBeLessThan(100);
  });
});

describe("the list as a place to drop", () => {
  /** The list's box in the window: 200 px wide, from y = 100. */
  const TOP = 100;
  const lineY = (index: number) => TOP + index * 26 + 5;
  const branch = (name: string, current = false): DropAt => ({ kind: "Branch", name, current });
  const nav = () => screen.getByRole("navigation", { name: "References" });

  async function show(r: Refs_Serialize = refs) {
    commands.refsList.mockResolvedValue(r);
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    await screen.findByRole("group", { name: /Local/ });
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
  }

  test("a local branch's line and a remote branch's line answer; headings and other sections do not", async () => {
    await show();
    // 0 Local, 1 feat/x, 2 main, 3 Remote, 4 origin, 5 origin/trunk, 6 Tags, 7 v1.0, 8 on-a-blob, 9 Stashes, 10 the stash.
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("feat/x"));
    expect(dropAt(2, 50, lineY(2))).toEqual(branch("main", true));
    // A remote branch takes a local branch's push (remotes design).
    expect(dropAt(2, 50, lineY(5))).toEqual({ kind: "RemoteBranch", name: "origin/trunk" });
    for (const i of [0, 3, 4, 6, 7, 8, 9, 10]) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toBeNull();
    // Outside the list's box.
    expect(dropAt(2, 250, lineY(1))).toBeNull();
    expect(dropAt(2, 50, TOP - 5)).toBeNull();
    expect(dropAt(2, 50, TOP + 400)).toBeNull();
    // Unregistered with the panel.
    cleanup();
    expect(dropAt(2, 50, lineY(1))).toBeNull();
  });

  test("the list answers only inside its visible box: not above, below, left or right of it; not while inert", async () => {
    await show();
    nav().getBoundingClientRect = () => new DOMRect(10, TOP, 200, 400);
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("feat/x"));
    // Scrolled one line: feat/x is hidden above the box, and a point above it maps to it.
    nav().scrollTop = 2 * 26;
    for (const [x, y] of [
      [50, TOP - 5],
      [50, TOP + 400],
      [9, lineY(0)],
      [210, lineY(0)],
    ]) {
      expect(dropAt(2, x, y), `at ${x}, ${y}`).toBeNull();
    }
    nav().scrollTop = 0;
    // Under a dialog the panel is inert.
    nav().parentElement!.setAttribute("inert", "");
    expect(dropAt(2, 50, lineY(1))).toBeNull();
    nav().parentElement!.removeAttribute("inert");
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("feat/x"));
  });

  test("the lines answer where they are drawn: scrolled, filtered, folded", async () => {
    await show();
    nav().scrollTop = 26;
    expect(dropAt(2, 50, lineY(0))).toEqual(branch("feat/x"));
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("main", true));
    nav().scrollTop = 0;
    // The filter keeps main only.
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: "mai" } });
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("main", true));
    expect(dropAt(2, 50, lineY(2))).toBeNull();
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: "" } });
    // Local folded: its lines are gone, the Remote heading moves up to line 1.
    fireEvent.click(screen.getByRole("button", { name: /^Local/ }));
    expect(dropAt(2, 50, lineY(1))).toBeNull();
    expect(dropAt(2, 50, lineY(2))).toBeNull();
    // Opened again, under a folded Remote section: as before.
    fireEvent.click(screen.getByRole("button", { name: /^Local/ }));
    fireEvent.click(screen.getByRole("button", { name: /^Remote/ }));
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("feat/x"));
    expect(dropAt(2, 50, lineY(4))).toBeNull();
  });

  test("a remote with no branches is one line of Remote: local lines answer as before, it and the plus answer nothing", async () => {
    commands.refsList.mockResolvedValue({ ...refs, remotes: [], remote_names: ["origin"], active_remote: "origin" });
    render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={() => {}} />);
    await screen.findByText("no branches yet");
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
    // 0 Local, 1 feat/x, 2 main, 3 Remote (fold and plus), 4 origin: no branches yet, 5 Tags, 6 v1.0, 7 on-a-blob, 8 Stashes, 9 the stash, 10 Worktrees.
    const top = (text: string) => screen.getByText(text).closest<HTMLElement>("div.absolute")!.style.top;
    expect(top("no branches yet")).toBe(`${4 * 26}px`);
    expect(top("v1.0")).toBe(`${6 * 26}px`);
    expect(nav().firstElementChild!.getAttribute("style")).toContain(`height: ${11 * 26}px`);
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("feat/x"));
    expect(dropAt(2, 50, lineY(2))).toEqual(branch("main", true));
    for (const i of [3, 4, 5, 6, 9]) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toBeNull();
    expect(dropAt(2, 190, lineY(3))).toBeNull();
    // Remote folded: its line goes, Tags moves up; the local lines answer the same.
    fireEvent.click(screen.getByRole("button", { name: "Remote 0" }));
    expect(screen.queryByText("no branches yet")).toBeNull();
    expect(top("v1.0")).toBe(`${5 * 26}px`);
    expect(dropAt(2, 50, lineY(1))).toEqual(branch("feat/x"));
    expect(dropAt(2, 50, lineY(2))).toEqual(branch("main", true));
    for (const i of [3, 4, 5]) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toBeNull();
    // Unfolded again: as at first.
    fireEvent.click(screen.getByRole("button", { name: "Remote 0" }));
    expect(top("no branches yet")).toBe(`${4 * 26}px`);
    expect(dropAt(2, 50, lineY(2))).toEqual(branch("main", true));
    expect(dropAt(2, 50, lineY(4))).toBeNull();
  });

  test("with HEAD detached its line answers nothing and the branches follow it", async () => {
    await show({ ...refs, head: { Detached: oid("e") }, locals: refs.locals.map((b) => ({ ...b, is_head: false, worktree: null })) });
    expect(dropAt(2, 50, lineY(1))).toBeNull();
    expect(dropAt(2, 50, lineY(2))).toEqual(branch("feat/x"));
    expect(dropAt(2, 50, lineY(3))).toEqual(branch("main"));
  });

  describe("while dragging", () => {
    let stop: () => void;
    beforeEach(() => {
      vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
      vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
      vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
      const bench = { repoId: 2, refs: () => refs, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog() {} };
      stop = setDropTarget(2, { bench, row: () => null, drop: vi.fn() });
    });
    afterEach(() => {
      fireEvent.blur(window);
      fireEvent.pointerDown(document.body);
      stop();
      vi.restoreAllMocks();
    });

    const MARK = ["outline-2", "-outline-offset-2", "outline-accent", "bg-(--mg-selection)"];
    /** The positioned box of the line whose button is named `name`. */
    const box = (name: RegExp) => screen.getByRole("button", { name }).closest<HTMLElement>("div.absolute")!;
    const marked = (name: RegExp) => MARK.every((c) => box(name).classList.contains(c));
    const move = (y: number) => fireEvent.pointerMove(nav(), { clientX: 50, clientY: y, pointerId: 1, buttons: 1 });

    test("the line under the pointer is marked only while it is the target", async () => {
      await show();
      const tag = screen.getByRole("button", { name: "v1.0" });
      fireEvent.pointerDown(tag, { button: 0, clientX: 50, clientY: lineY(6), pointerId: 1 });
      move(lineY(6) + 10);
      expect(marked(/^feat\/x/)).toBe(false);
      move(lineY(1));
      expect(currentDrag()?.over).toEqual(branch("feat/x"));
      expect(marked(/^feat\/x/)).toBe(true);
      expect(marked(/^main/)).toBe(false);
      move(lineY(2));
      expect(marked(/^feat\/x/)).toBe(false);
      expect(marked(/^main/)).toBe(true);
      move(lineY(4));
      expect(marked(/^main/)).toBe(false);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(4), pointerId: 1 });
      expect(marked(/^feat\/x/) || marked(/^main/)).toBe(false);
    });

    test("over a remote with no branches nothing is marked; the Remote heading's fold and plus still work after", async () => {
      const onAddRemote = vi.fn();
      commands.refsList.mockResolvedValue({ ...refs, remotes: [], remote_names: ["origin"], active_remote: "origin" });
      render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={onAddRemote} />);
      await screen.findByText("no branches yet");
      nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
      fireEvent.pointerDown(screen.getByRole("button", { name: "v1.0" }), { button: 0, clientX: 50, clientY: lineY(6), pointerId: 1 });
      move(lineY(6) + 10);
      move(lineY(4));
      expect(currentDrag()?.over).toBeNull();
      const empty = screen.getByText("no branches yet").closest<HTMLElement>("div.absolute")!;
      expect(MARK.some((c) => empty.classList.contains(c))).toBe(false);
      move(lineY(3));
      expect(currentDrag()?.over).toBeNull();
      move(lineY(1));
      expect(marked(/^feat\/x/)).toBe(true);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(4), pointerId: 1 });
      // The heading as the panel tests say: the plus adds and does not fold; the fold button
      // folds. (A real click starts with a press, which ends the wait for a drag's own click.)
      fireEvent.pointerDown(screen.getByRole("button", { name: "Add remote" }), { button: 0, pointerId: 2 });
      fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
      expect(onAddRemote).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("button", { name: "Remote 0", expanded: true })).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Remote 0" }));
      expect(screen.getByRole("button", { name: "Remote 0", expanded: false })).toBeTruthy();
      expect(screen.queryByText("no branches yet")).toBeNull();
    });

    test("the current branch's line under a drag carries the drop mark over its highlight", async () => {
      await show();
      fireEvent.pointerDown(screen.getByRole("button", { name: "v1.0" }), { button: 0, clientX: 50, clientY: lineY(6), pointerId: 1 });
      move(lineY(6) + 10);
      move(lineY(2));
      expect(currentDrag()?.over).toEqual(branch("main", true));
      expect(marked(/^main/)).toBe(true);
      // The bar stays; the drop mark's background replaces the tint.
      for (const c of HIGHLIGHT.slice(1)) expect(box(/^main/).classList.contains(c), c).toBe(true);
      expect(box(/^main/).classList.contains("bg-accent/15")).toBe(false);
      move(lineY(1));
      expect(marked(/^main/)).toBe(false);
      expect(lit(box(/^main/))).toBe(true);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(4), pointerId: 1 });
    });

    test("no inert check per move; something turning inert mid-drag clears the mark at once and takes no drop (B243)", async () => {
      await show();
      const dropped = vi.fn();
      const bench = { repoId: 2, refs: () => refs, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog() {} };
      const unset = setDropTarget(2, { bench, row: () => null, drop: dropped });
      const closest = vi.spyOn(Element.prototype, "closest");
      const inertAsks = () => closest.mock.calls.filter(([selector]) => selector === "[inert]").length;
      fireEvent.pointerDown(screen.getByRole("button", { name: "v1.0" }), { button: 0, clientX: 50, clientY: lineY(6), pointerId: 1 });
      move(lineY(6) + 10);
      const started = inertAsks();
      for (let i = 0; i < 10; i++) move(lineY(i % 2 === 0 ? 1 : 2) + (i % 3));
      expect(inertAsks() - started).toBeLessThanOrEqual(1);
      expect(currentDrag()?.over).toEqual(branch("main", true));
      move(lineY(1));
      expect(marked(/^feat\/x/)).toBe(true);
      // A dialog opens over the window mid-drag: the list turns inert, under a still pointer.
      const cover = nav().parentElement!;
      cover.setAttribute("inert", "");
      await act(async () => {});
      expect(currentDrag()?.over).toBeNull();
      expect(marked(/^feat\/x/)).toBe(false);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(1), pointerId: 1 });
      expect(dropped).not.toHaveBeenCalled();
      cover.removeAttribute("inert");
      unset();
    });

    test("the current branch's line dragged onto another branch's line marks it; onto itself, nothing", async () => {
      await show();
      fireEvent.pointerDown(screen.getByRole("button", { name: /^main/ }), { button: 0, clientX: 50, clientY: lineY(2), pointerId: 1 });
      move(lineY(2) + 10);
      expect(currentDrag()?.source).toEqual({ kind: "Ref", target: { kind: "Local", name: "main", oid: oid("a"), isHead: true } });
      expect(currentDrag()?.over).toBeNull();
      expect(marked(/^main/)).toBe(false);
      move(lineY(1));
      expect(marked(/^feat\/x/)).toBe(true);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(4), pointerId: 1 });
    });
  });
});

test("the panel needs a way to add a remote: onAddRemote is required", () => {
  // @ts-expect-error onAddRemote is missing
  const panel = <RefsPanel repoId={2} onJump={() => {}} />;
  expect(panel).toBeTruthy();
});

describe("right-clicking the list", () => {
  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
  });
  afterEach(() => {
    fireEvent.blur(window);
  });

  /** A right-click at (x, y) as WebKit sends it; true when the browser's menu was cancelled. */
  function rightClick(target: Element, x: number, y: number) {
    fireEvent.pointerDown(target, { button: 2, buttons: 2, clientX: x, clientY: y, pointerId: 1 });
    fireEvent.mouseDown(target, { button: 2, buttons: 2, clientX: x, clientY: y });
    const shown = fireEvent.contextMenu(target, { button: 2, clientX: x, clientY: y });
    fireEvent.pointerUp(target, { button: 2, clientX: x, clientY: y, pointerId: 1 });
    return !shown;
  }

  test("every line with a menu opens it at the pointer, on the line and on its ⋯ alike", async () => {
    const onMenu = vi.fn();
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={onMenu} />);
    await screen.findByRole("group", { name: /Local/ });
    const cases: [string, string, unknown][] = [
      ["feat/x", "Actions for feat/x", { kind: "Local", name: "feat/x", oid: oid("b"), isHead: false }],
      ["main", "Actions for main", { kind: "Local", name: "main", oid: oid("a"), isHead: true }],
      ["trunk", "Actions for origin/trunk", { kind: "Remote", name: "origin/trunk", oid: oid("a") }],
      ["v1.0", "Actions for v1.0", { kind: "Tag", name: "v1.0", oid: oid("f") }],
      ["0", "Actions for stash 0", { kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" }],
    ];
    for (const [line, more, target] of cases) {
      const name = new RegExp(`^${line.replace("/", "\\/")}`);
      expect(rightClick(screen.getByRole("button", { name }), 31, 41), line).toBe(true);
      expect(onMenu).toHaveBeenLastCalledWith(target, 31, 41);
      expect(rightClick(screen.getByRole("button", { name: more }), 52, 62), more).toBe(true);
      expect(onMenu).toHaveBeenLastCalledWith(target, 52, 62);
    }
    expect(onMenu).toHaveBeenCalledTimes(cases.length * 2);
  });

  test("a heading, a tag with no commit, the add-remote plus and the list's empty part open nothing", async () => {
    const onMenu = vi.fn();
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={onMenu} />);
    await screen.findByRole("group", { name: /Local/ });
    rightClick(screen.getByRole("button", { name: /^Local/ }), 5, 5);
    rightClick(screen.getByText("on-a-blob"), 5, 5);
    rightClick(screen.getByRole("button", { name: "Add remote" }), 5, 5);
    rightClick(screen.getByRole("navigation", { name: "References" }), 5, 500);
    expect(onMenu).not.toHaveBeenCalled();
  });

  test("a right-click or a Control-press jumps to nothing, folds nothing and starts no drag", async () => {
    const onJump = vi.fn();
    const onSwitch = vi.fn();
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={onJump} onSwitch={onSwitch} onMenu={() => {}} />);
    const line = within(await screen.findByRole("group", { name: /Local/ })).getByRole("button", { name: /^feat\/x/ });
    fireEvent.pointerDown(line, { button: 2, buttons: 2, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(line, { buttons: 2, clientX: 40, clientY: 10, pointerId: 1 });
    expect(currentDrag()).toBeNull();
    fireEvent.contextMenu(line, { button: 2, clientX: 40, clientY: 10 });
    fireEvent.pointerUp(line, { button: 2, pointerId: 1 });
    fireEvent.pointerDown(line, { button: 0, buttons: 1, ctrlKey: true, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(line, { buttons: 1, clientX: 40, clientY: 10, pointerId: 1 });
    expect(currentDrag()).toBeNull();
    fireEvent.pointerUp(line, { pointerId: 1 });
    rightClick(screen.getByRole("button", { name: /^Local/ }), 5, 5);
    expect(screen.getByRole("button", { name: /^Local/ }).getAttribute("aria-expanded")).toBe("true");
    expect(onJump).not.toHaveBeenCalled();
    expect(onSwitch).not.toHaveBeenCalled();
  });
});

describe("a section heading's control and menu", () => {
  test("a heading shows its control before its count, and its menu opens on a right-click and from the keyboard", async () => {
    const onMenu = vi.fn();
    const onPick = vi.fn();
    render(
      <RefsPanel
        repoId={2}
        onJump={() => {}}
        onAddRemote={() => {}}
        headings={{ Tags: { control: <button onClick={onPick}>Mine</button>, onMenu } }}
      />,
    );
    const fold = await screen.findByRole("button", { name: "Tags 2", expanded: true });
    const control = screen.getByRole("button", { name: "Mine" });
    // Beside the fold button, not in it (a button holds no button), and in the column before the count.
    expect(fold.contains(control)).toBe(false);
    expect(fold.parentElement!.contains(control)).toBe(true);
    expect(fold.parentElement!.className).toContain("grid-cols-[minmax(0,1fr)_auto_auto_auto]");
    expect(control.parentElement!.className).toContain("col-start-3");
    expect(within(fold).getByText("2").className).toContain("col-start-4");
    fireEvent.click(control);
    expect(onPick).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Tags 2", expanded: true })).toBe(fold);

    // The browser's own menu gives way to the heading's, at the pointer; nothing folds.
    expect(fireEvent.contextMenu(fold, { button: 2, clientX: 31, clientY: 41 })).toBe(false);
    expect(onMenu).toHaveBeenLastCalledWith(31, 41);
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    fireEvent.keyDown(fold, { key: "F10", shiftKey: true });
    fireEvent.keyDown(fold, { key: "ContextMenu" });
    expect(onMenu).toHaveBeenCalledTimes(3);
    // Right-clicking the control is the control's, not the heading's.
    fireEvent.contextMenu(control, { button: 2, clientX: 5, clientY: 5 });
    expect(onMenu).toHaveBeenCalledTimes(3);

    // Every other heading is as it was: no control, no menu.
    const local = screen.getByRole("button", { name: /^Local/ });
    expect(local.parentElement!.className).toContain("grid-cols-[minmax(0,1fr)_auto_auto]");
    expect(local.parentElement!.className).not.toContain("auto_auto_auto");
    expect(fireEvent.contextMenu(local, { button: 2, clientX: 5, clientY: 5 })).toBe(true);
    fireEvent.keyDown(local, { key: "F10", shiftKey: true });
    expect(onMenu).toHaveBeenCalledTimes(3);
  });
});

describe("a line per remote", () => {
  /** `up` is a prefix of `upstream`; `stale` is no longer configured; `empty` has no branch. */
  const several: Refs_Serialize = {
    ...refs,
    remotes: [
      { name: "stale/old", oid: oid("e") },
      { name: "up/main", oid: oid("a") },
      { name: "upstream/main", oid: oid("d") },
      { name: "upstream/up/x", oid: oid("d") },
    ],
    remote_names: ["empty", "up", "upstream"],
    active_remote: "up",
  };
  const TOP = 100;
  const lineY = (index: number) => TOP + index * 26 + 5;
  const nav = () => screen.getByRole("navigation", { name: "References" });
  const top = (text: string) => screen.getByText(text, { exact: true }).closest<HTMLElement>("div.absolute")!.style.top;
  /** Where the line of remote branch `name` is: its tip is its full name. */
  const topOf = (name: string) => screen.getByTitle(name).closest<HTMLElement>("div.absolute")!.style.top;
  const type = (text: string) => fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: text } });

  async function show(props: Partial<Parameters<typeof RefsPanel>[0]> = {}) {
    commands.refsList.mockResolvedValue(several);
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} {...props} />);
    await screen.findByRole("group", { name: /Remote/ });
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 800);
  }

  test("every configured remote has a line, in the order given, above its own branches; a branch of no remote comes last", async () => {
    await show();
    const group = screen.getByRole("group", { name: "Remote (4)" });
    // Each remote's branches without its name; one of no remote with its full name.
    expect(group.textContent).toBe("Remote 4emptyno branches yetupactive1 branchmainupstream2 branchesmainup/xstale/old");
    // 0 Local, 1 feat/x, 2 main, 3 Remote, 4 empty, 5 up, 6 up/main, 7 upstream, 8 upstream/main, 9 upstream/up/x, 10 stale/old, 11 Tags.
    expect([...["empty", "up", "upstream"].map(top), ...["up/main", "upstream/main", "upstream/up/x"].map(topOf), top("stale/old"), top("v1.0")]).toEqual(
      [4, 5, 7, 6, 8, 9, 10, 12].map((i) => `${i * 26}px`),
    );
    // The heading's count is the remote branches'.
    expect(screen.getByRole("button", { name: "Remote 4", expanded: true })).toBeTruthy();
  });

  test("only the active remote's line carries the active chip, in the HEAD chip's shape, from the theme's tokens; no tint, no bar", async () => {
    await show();
    const chips = screen.getAllByText("active", { exact: true });
    expect(chips).toHaveLength(1);
    const line = screen.getByText("up", { exact: true }).closest<HTMLElement>("div.absolute")!;
    expect(line.contains(chips[0])).toBe(true);
    for (const c of ["ml-auto", "shrink-0", "rounded-sm", "px-1", "text-[10px]", "leading-4", "font-semibold", "text-accent", "ring-1", "ring-inset", "ring-accent"]) {
      expect(chips[0].classList.contains(c), c).toBe(true);
    }
    expect(lit(line)).toBe(false);
    expect(line.className).not.toContain("bg-accent");
    expect(line.className).not.toContain("before:");
    expect(screen.getByText("up", { exact: true }).closest("[aria-current]")).toBeNull();
  });

  test("a remote's line opens its menu from its ⋯ and a right-click, and a double-click hands it over; it neither jumps nor drags", async () => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    const onMenu = vi.fn();
    const onSwitch = vi.fn();
    const onJump = vi.fn();
    await show({ onMenu, onSwitch, onJump });
    const target = { kind: "RemoteRepo", name: "upstream" };
    fireEvent.click(screen.getByRole("button", { name: "Actions for remote upstream" }));
    expect(onMenu).toHaveBeenLastCalledWith(target, expect.any(Number), expect.any(Number));
    const name = screen.getByText("upstream", { exact: true });
    expect(fireEvent.contextMenu(name, { button: 2, clientX: 31, clientY: 41 })).toBe(false);
    expect(onMenu).toHaveBeenLastCalledWith(target, 31, 41);
    fireEvent.click(name);
    fireEvent.doubleClick(name);
    expect(onSwitch.mock.calls).toEqual([[target]]);
    expect(onJump).not.toHaveBeenCalled();
    fireEvent.pointerDown(name, { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(name, { clientX: 40, clientY: 10, pointerId: 1, buttons: 1 });
    expect(currentDrag()).toBeNull();
    fireEvent.pointerUp(name, { clientX: 40, clientY: 10, pointerId: 1 });
    vi.restoreAllMocks();
  });

  test("the hit test answers nothing on a remote's line, finds its branches, and still finds the local lines", async () => {
    await show();
    expect(dropAt(2, 50, lineY(1))).toEqual({ kind: "Branch", name: "feat/x", current: false });
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "main", current: true });
    const remote = (name: string) => ({ kind: "RemoteBranch", name });
    const BRANCHES: Record<number, string> = { 6: "up/main", 8: "upstream/main", 9: "upstream/up/x", 10: "stale/old" };
    for (let i = 3; i <= 12; i++) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toEqual(BRANCHES[i] ? remote(BRANCHES[i]) : null);
  });

  test("with a filter, a remote's line shows when its name matches or one of its branches is kept; each branch stays under its own remote", async () => {
    await show();
    // `x`: feat/x, and upstream/up/x under upstream, whose name does not match.
    type("x");
    expect(screen.getByRole("group", { name: "Remote (1)" }).textContent).toBe("Remote 1upstream1 branchup/x");
    // 0 Local, 1 feat/x, 2 Remote, 3 upstream, 4 upstream/up/x, 5 Tags.
    expect([top("upstream"), topOf("upstream/up/x")]).toEqual([`${3 * 26}px`, `${4 * 26}px`]);
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 800);
    expect(dropAt(2, 50, lineY(1))).toEqual({ kind: "Branch", name: "feat/x", current: false });
    expect(dropAt(2, 50, lineY(4))).toEqual({ kind: "RemoteBranch", name: "upstream/up/x" });
    for (const i of [2, 3, 5]) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toBeNull();
    // `main`: up/main under up, upstream/main under upstream, and the local main.
    type("main");
    expect(screen.getByRole("group", { name: "Remote (2)" }).textContent).toBe("Remote 2upactive1 branchmainupstream1 branchmain");
    expect(dropAt(2, 50, lineY(1))).toEqual({ kind: "Branch", name: "main", current: true });
    expect([4, 6].map((i) => dropAt(2, 50, lineY(i)))).toEqual([
      { kind: "RemoteBranch", name: "up/main" },
      { kind: "RemoteBranch", name: "upstream/main" },
    ]);
    for (const i of [2, 3, 5]) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toBeNull();
    // `empt`: a remote kept by its name alone, still with no branches yet.
    type("empt");
    expect(screen.getByRole("group", { name: "Remote (0)" }).textContent).toBe("Remote 0emptyno branches yet");
    // `stale`: a branch of no configured remote, with no remote's line.
    type("stale");
    expect(screen.getByRole("group", { name: "Remote (1)" }).textContent).toBe("Remote 1stale/old");
  });

  test("folded, the Remote section draws no remote line and the lines below move up; the hit test follows", async () => {
    await show();
    fireEvent.click(screen.getByRole("button", { name: "Remote 4" }));
    for (const name of ["empty", "up", "upstream", "main", "stale/old"]) expect(within(screen.getByRole("group", { name: /^Remote/ })).queryByText(name, { exact: true }), name).toBeNull();
    expect(screen.queryByText("active", { exact: true })).toBeNull();
    // 0 Local, 1 feat/x, 2 main, 3 Remote (folded), 4 Tags, 5 v1.0.
    expect(top("v1.0")).toBe(`${5 * 26}px`);
    expect(dropAt(2, 50, lineY(1))).toEqual({ kind: "Branch", name: "feat/x", current: false });
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "main", current: true });
    for (const i of [3, 4, 5]) expect(dropAt(2, 50, lineY(i)), `line ${i}`).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Remote 4" }));
    expect(top("up")).toBe(`${5 * 26}px`);
    expect(top("v1.0")).toBe(`${12 * 26}px`);
  });

  test("with many remotes only the lines in view are drawn; a remote's line scrolled into view has its chip and its place", async () => {
    const names = Array.from({ length: 100 }, (_, i) => `r${String(i).padStart(3, "0")}`);
    commands.refsList.mockResolvedValue({
      ...refs,
      remotes: names.flatMap((n) => [
        { name: `${n}/a`, oid: oid("a") },
        { name: `${n}/b`, oid: oid("b") },
      ]),
      remote_names: names,
      active_remote: "r050",
    });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (200)" });
    // 0 Local, 1 feat/x, 2 main, 3 Remote, then r<k> at 4 + 3k, its branches after it.
    expect(screen.getByText("r000", { exact: true })).toBeTruthy();
    expect(screen.queryByText("r050", { exact: true })).toBeNull();
    expect(group.childElementCount).toBeLessThan(100);
    const nav = screen.getByRole("navigation", { name: "References" });
    nav.scrollTop = (4 + 3 * 50) * 26;
    fireEvent.scroll(nav);
    const r050 = await screen.findByText("r050", { exact: true });
    expect(r050.closest<HTMLElement>("div.absolute")!.style.top).toBe(`${(4 + 3 * 50) * 26}px`);
    expect(topOf("r050/a")).toBe(`${(5 + 3 * 50) * 26}px`);
    expect(r050.parentElement!.textContent).toBe("r050active2 branches");
    expect(screen.getAllByText("active", { exact: true })).toHaveLength(1);
    expect(screen.queryByText("r000", { exact: true })).toBeNull();
    expect(screen.getByRole("group", { name: "Remote (200)" }).childElementCount).toBeLessThan(100);
  });

  test("a branch under a remote is indented under its line; a branch of no remote is not", async () => {
    await show();
    expect(screen.getByTitle("up/main").style.paddingLeft).toBe("46px");
    expect(screen.getByRole("button", { name: "stale/old" }).className).toContain("pl-6");
    expect(screen.getByRole("button", { name: "stale/old" }).style.paddingLeft).toBe("");
    expect(screen.getByText("up", { exact: true }).parentElement!.className).toContain("pl-6");
  });

  test("LOCAL's lines do not move", async () => {
    await show();
    const group = within(screen.getByRole("group", { name: /^Local/ }));
    const main = group.getByRole("button", { name: /^main/ });
    expect(main.className).toContain("pl-6");
    expect(main.style.paddingLeft).toBe("");
    const feat = group.getByRole("button", { name: /^feat\/x/ });
    expect(feat.className).toContain("pl-6");
    expect(feat.style.paddingLeft).toBe("");
    // In a folder, LOCAL's lines keep the section's 24 px and a step each: see "folders".
  });
});

describe("priority branches", () => {
  const TOP = 100;
  const lineY = (index: number) => TOP + index * 26 + 5;
  const nav = () => screen.getByRole("navigation", { name: "References" });
  const local = (name: string, isHead = false): Refs_Serialize["locals"][number] => ({
    name,
    oid: oid(name === "main" ? "a" : "b"),
    upstream: null,
    upstream_configured: false,
    upstream_remote: null,
    upstream_branch: null,
    ahead: 0,
    behind: 0,
    is_head: isHead,
    worktree: null,
  });
  /** The names of the lines under LOCAL, top to bottom. */
  const localNames = () => [...screen.getByRole("group", { name: /^Local/ }).querySelectorAll("span.truncate")].map((s) => s.textContent);
  /** The positioned box of the line that shows `name`. */
  const boxOf = (name: string) => within(screen.getByRole("group", { name: /^Local/ })).getByText(name, { selector: "span.truncate" }).closest<HTMLElement>("div.absolute")!;

  /** The references as last shown, for the drop target's workbench. */
  let shown: Refs_Serialize = refs;
  async function show(r: Refs_Serialize, priority: readonly string[]) {
    shown = r;
    commands.refsList.mockResolvedValue(r);
    const view = render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} priority={priority} />);
    await screen.findByRole("group", { name: /Local/ });
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
    return view;
  }

  test("priority branches come first under LOCAL with their numbers", async () => {
    await show({ ...refs, locals: [local("a"), local("develop"), local("main", true)] }, ["main", "develop"]);
    expect(localNames()).toEqual(["main", "develop", "a"]);
    expect(within(boxOf("main")).getByLabelText("Priority 1").textContent).toBe("1");
    expect(within(boxOf("develop")).getByLabelText("Priority 2").textContent).toBe("2");
    expect(within(boxOf("a")).queryByLabelText(/^Priority/)).toBeNull();
    // The other lines keep a slot of the same width, so the names line up; it says nothing.
    const slot = (name: string) => boxOf(name).querySelector<HTMLElement>("span.w-4")!;
    expect(slot("a")).toBeTruthy();
    expect(slot("a").getAttribute("aria-hidden")).toBe("true");
    expect(slot("a").textContent).toBe("");
    expect(slot("main").className).toBe(slot("a").className.replace("text-fg-muted", "text-fg"));
    // On the current branch's tint the number is fg; elsewhere fg-muted.
    expect(slot("main").classList.contains("text-fg")).toBe(true);
    expect(slot("develop").classList.contains("text-fg-muted")).toBe(true);
    // The current branch's line is still the one highlighted, wherever it moved.
    expect(lit(boxOf("main"))).toBe(true);
    expect(lit(boxOf("a"))).toBe(false);
  });

  test("with no branch ranked the lines are today's: by name, no slot", async () => {
    await show({ ...refs, locals: [local("a"), local("develop"), local("main", true)] }, ["staging"]);
    expect(localNames()).toEqual(["a", "develop", "main"]);
    expect(screen.getByRole("group", { name: /^Local/ }).querySelector("span.w-4")).toBeNull();
    // A number is a place among the branches that exist: a missing name takes none.
    cleanup();
    await show({ ...refs, locals: [local("a"), local("develop"), local("main", true)] }, ["staging", "develop"]);
    expect(within(boxOf("develop")).getByLabelText("Priority 1")).toBeTruthy();
  });

  test("a pattern puts the branches it matches first, in name order, numbered", async () => {
    const locals = [local("a"), local("main", true), local("release/1.0"), local("release/1.1")];
    await show({ ...refs, locals }, ["release/1.1", "release/*", "nope/*", "main"]);
    expect(localNames()).toEqual(["release/1.1", "release/1.0", "main", "a"]);
    expect(within(boxOf("release/1.1")).getByLabelText("Priority 1")).toBeTruthy();
    expect(within(boxOf("release/1.0")).getByLabelText("Priority 2")).toBeTruthy();
    expect(within(boxOf("main")).getByLabelText("Priority 3")).toBeTruthy();
    expect(within(boxOf("a")).queryByLabelText(/^Priority/)).toBeNull();
  });

  test("a detached HEAD's line stays above the priority branches", async () => {
    await show({ ...refs, head: { Detached: oid("e") }, locals: [local("a"), local("main")] }, ["main"]);
    expect(localNames()).toEqual(["detached at eeeeeee", "main", "a"]);
    expect(dropAt(2, 50, lineY(1))).toBeNull();
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "main", current: false });
  });

  test("the filter keeps priority order among the lines it keeps", async () => {
    await show({ ...refs, locals: [local("a"), local("develop"), local("feature"), local("main", true), local("release")] }, ["release", "develop"]);
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: "e" } });
    expect(localNames()).toEqual(["release", "develop", "feature"]);
    // The numbers are the branches' places, not the lines'.
    expect(within(boxOf("release")).getByLabelText("Priority 1")).toBeTruthy();
    expect(within(boxOf("develop")).getByLabelText("Priority 2")).toBeTruthy();
  });

  test("a drop on the second line lands on the second priority branch", async () => {
    // By name the second line would be b; with the filter, release.
    await show({ ...refs, locals: [local("a"), local("b"), local("develop"), local("release", true)] }, ["release", "develop"]);
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "develop", current: false });
    expect(dropAt(2, 50, lineY(1))).toEqual({ kind: "Branch", name: "release", current: true });
    expect(dropAt(2, 50, lineY(3))).toEqual({ kind: "Branch", name: "a", current: false });
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: "e" } });
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
    expect(localNames()).toEqual(["release", "develop"]);
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "develop", current: false });
  });

  test("a change of the list reorders the lines and moves what the drop finds", async () => {
    const r = { ...refs, locals: [local("a"), local("develop"), local("main", true)] };
    const { rerender } = await show(r, ["main"]);
    expect(localNames()).toEqual(["main", "a", "develop"]);
    rerender(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} priority={["develop"]} />);
    expect(localNames()).toEqual(["develop", "a", "main"]);
    expect(dropAt(2, 50, lineY(1))).toEqual({ kind: "Branch", name: "develop", current: false });
    expect(lit(boxOf("main"))).toBe(true);
  });

  describe("while dragging", () => {
    let stop: () => void;
    beforeEach(() => {
      vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
      vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
      vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
      const bench = { repoId: 2, refs: () => shown, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog() {} };
      stop = setDropTarget(2, { bench, row: () => null, drop: vi.fn() });
    });
    afterEach(() => {
      fireEvent.blur(window);
      fireEvent.pointerDown(document.body);
      stop();
      vi.restoreAllMocks();
    });

    test("the drag mark is on the priority branch under the pointer", async () => {
      await show({ ...refs, locals: [local("a"), local("b"), local("develop"), local("release", true)] }, ["release", "develop"]);
      const MARK = "outline-accent";
      fireEvent.pointerDown(screen.getByRole("button", { name: /^a$/ }), { button: 0, clientX: 50, clientY: lineY(3), pointerId: 1 });
      fireEvent.pointerMove(nav(), { clientX: 50, clientY: lineY(3) + 10, pointerId: 1, buttons: 1 });
      fireEvent.pointerMove(nav(), { clientX: 50, clientY: lineY(2), pointerId: 1, buttons: 1 });
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "develop", current: false });
      expect(boxOf("develop").classList.contains(MARK)).toBe(true);
      expect(boxOf("b").classList.contains(MARK)).toBe(false);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(2), pointerId: 1 });
    });
  });
});

describe("remote branches nest under their remote", () => {
  const nested: Refs_Serialize = {
    ...refs,
    remotes: [
      { name: "origin/features/login", oid: oid("b") },
      { name: "origin/features/search", oid: oid("c") },
      { name: "origin/main", oid: oid("a") },
      { name: "stale/old", oid: oid("e") },
    ],
    remote_names: ["origin", "upstream"],
    active_remote: "origin",
  };
  const remote = () => screen.getByRole("group", { name: /^Remote/ });
  const arrow = () => screen.getByRole("button", { name: "Branches of origin" });
  afterEach(() => forgetFolds(2, new Set()));

  async function show(props: Partial<Parameters<typeof RefsPanel>[0]> = {}) {
    commands.refsList.mockResolvedValue(nested);
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} {...props} />);
    await screen.findByRole("group", { name: "Remote (4)" });
  }

  test("a line under a remote starts under the remote's name: its indent, its icon and the gap after it; a folder adds a step", async () => {
    await show();
    // The remote's line: pl-6 (24 px), the server's icon size-3.5 (14 px), then gap-2 (8 px).
    const remoteLine = screen.getByText("origin", { exact: true }).parentElement!;
    expect(remoteLine.className).toContain("pl-6");
    expect(remoteLine.className).toContain("gap-2");
    const icon = remoteLine.querySelector(":scope > svg")!;
    expect(icon.getAttribute("class")).toContain("size-3.5");
    const underName = 24 + 14 + 8;
    // Depth 0: a branch and a folder under the remote.
    expect(within(remote()).getByTitle("origin/main").style.paddingLeft).toBe(`${underName}px`);
    const folder = screen.getByRole("button", { name: /^features, folder, / });
    expect(folder.style.paddingLeft).toBe(`${underName}px`);
    expect(folder.className).not.toMatch(/\bpl-/);
    // The folder's arrow still hangs in the indent, left of its name.
    expect(folder.querySelector("svg")!.getAttribute("class")).toContain("-ml-5");
    // Depth 1: one step (12 px) more.
    expect(within(remote()).getByTitle("origin/features/login").style.paddingLeft).toBe(`${underName + 12}px`);
    // A branch of no configured remote does not move.
    expect(screen.getByRole("button", { name: "stale/old" }).className).toContain("pl-6");
    expect(screen.getByRole("button", { name: "stale/old" }).style.paddingLeft).toBe("");
  });

  test("a remote's line has a fold arrow and, after active, its branch count; no branches yet has neither", async () => {
    await show();
    const line = screen.getByText("origin", { exact: true }).parentElement!;
    expect(line.firstElementChild).toBe(arrow());
    expect(arrow().getAttribute("aria-expanded")).toBe("true");
    expect(line.textContent).toBe("originactive3 branches");
    expect(line.lastElementChild!.firstChild!.textContent).toBe("3");
    const empty = screen.getByText("upstream", { exact: true }).parentElement!;
    expect(empty.textContent).toBe("upstreamno branches yet");
    expect(within(empty).queryByRole("button")).toBeNull();
    expect(empty.firstElementChild!.tagName.toLowerCase()).toBe("svg");
  });

  test("the arrow's hit target is inside its line, its glyph in the column of LOCAL's folder arrows", async () => {
    await show();
    // The line is pl-6 (24 px). The button: -ml-6 (back 24 px, to the line's edge), w-5
    // (20 px wide), its 12 px glyph centred (4..16 px), then -mr-1 (with the line's gap-2, 4 px
    // to the icon, which stays at 24 px as before the arrow).
    const line = screen.getByText("origin", { exact: true }).parentElement!;
    expect(line.className).toContain("pl-6");
    expect(line.className).toContain("gap-2");
    for (const c of ["-ml-6", "-mr-1", "w-5", "justify-center"]) expect(arrow().classList.contains(c), c).toBe(true);
    expect(arrow().querySelector("svg")!.getAttribute("class")).toContain("size-3");
    // A LOCAL folder's arrow at depth 0: pl-6, glyph -ml-5 after the line's gap: 4..16 px too.
    cleanup();
    commands.refsList.mockResolvedValue({ ...nested, locals: [...refs.locals, { ...refs.locals[0], name: "feat/y" }] });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} />);
    const folder = await screen.findByRole("button", { name: /^feat, folder, / });
    expect(folder.className).toContain("pl-6");
    expect(folder.querySelector("svg")!.getAttribute("class")).toContain("-ml-5");
    expect(folder.querySelector("svg")!.getAttribute("class")).toContain("size-3");
  });

  test("the arrow, and Left / Right on the line, fold and open it; its menu and double-click stay", async () => {
    const onMenu = vi.fn();
    const onSwitch = vi.fn();
    await show({ onMenu, onSwitch });
    fireEvent.click(arrow());
    expect(arrow().getAttribute("aria-expanded")).toBe("false");
    expect(within(remote()).queryByText("main", { exact: true })).toBeNull();
    // The heading's count stays the remote branches'.
    expect(screen.getByRole("group", { name: "Remote (4)" })).toBeTruthy();
    expect(within(remote()).getByText("stale/old")).toBeTruthy();
    fireEvent.keyDown(arrow(), { key: "ArrowRight" });
    expect(arrow().getAttribute("aria-expanded")).toBe("true");
    expect(within(remote()).getByText("main", { exact: true })).toBeTruthy();
    // Left on the line's menu button folds it too; Right opens it.
    const more = screen.getByRole("button", { name: "Actions for remote origin" });
    fireEvent.keyDown(more, { key: "ArrowLeft" });
    expect(arrow().getAttribute("aria-expanded")).toBe("false");
    fireEvent.keyDown(more, { key: "ArrowLeft" });
    expect(arrow().getAttribute("aria-expanded")).toBe("false");
    fireEvent.keyDown(more, { key: "ArrowRight" });
    expect(arrow().getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(more);
    expect(onMenu).toHaveBeenLastCalledWith({ kind: "RemoteRepo", name: "origin" }, expect.any(Number), expect.any(Number));
    fireEvent.doubleClick(screen.getByText("origin", { exact: true }));
    expect(onSwitch.mock.calls).toEqual([[{ kind: "RemoteRepo", name: "origin" }]]);
    // A double-click on the arrow folds twice and switches nothing.
    fireEvent.doubleClick(arrow());
    expect(onSwitch).toHaveBeenCalledTimes(1);
  });

  test("a branch under its remote reads main; its tip, menu label and every action keep the full name", async () => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    const onMenu = vi.fn();
    const onSwitch = vi.fn();
    const onJump = vi.fn();
    await show({ onMenu, onSwitch, onJump });
    const main = within(remote()).getByRole("button", { name: "main" });
    expect(within(remote()).queryByText("origin/main")).toBeNull();
    expect(main.getAttribute("title")).toBe("origin/main");
    const target = { kind: "Remote", name: "origin/main", oid: oid("a") };
    fireEvent.click(within(remote()).getByRole("button", { name: "Actions for origin/main" }));
    expect(onMenu).toHaveBeenLastCalledWith(target, expect.any(Number), expect.any(Number));
    fireEvent.click(main);
    expect(onJump).toHaveBeenLastCalledWith(oid("a"));
    fireEvent.doubleClick(main);
    expect(onSwitch).toHaveBeenLastCalledWith(target);
    fireEvent.pointerDown(main, { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(main, { clientX: 40, clientY: 10, pointerId: 1, buttons: 1 });
    expect(currentDrag()?.source).toEqual({ kind: "Ref", target });
    fireEvent.pointerUp(main, { clientX: 40, clientY: 10, pointerId: 1 });
    // The drag's own click is swallowed until the next press.
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    // A remote's branches follow the folder rules; a branch of no remote stays flat, full name, last.
    expect(remote().textContent!.replaceAll("⋯", "")).toBe("Remote 4originactive3 branchesfeatures2loginsearchmainupstreamno branches yetstale/old");
    const login = within(remote()).getByRole("button", { name: "login" });
    expect(login.getAttribute("title")).toBe("origin/features/login");
    expect(within(remote()).getByRole("button", { name: "Actions for origin/features/login" })).toBeTruthy();
    vi.restoreAllMocks();
  });

  test("a nested remote branch's tip shows its full name on one line, a control character marked", async () => {
    commands.refsList.mockResolvedValue({ ...nested, remotes: [{ name: "origin/features/lo\u202Egin", oid: oid("b") }, ...nested.remotes.slice(1)] });
    render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} />);
    await screen.findByRole("group", { name: /^Remote/ });
    const line = within(remote()).getByRole("button", { name: "lo[U+202E]gin" });
    expect(line.getAttribute("title")).toBe("origin/features/lo[U+202E]gin");
  });

  test("with the filter a remote's branches are flat and still without the remote's name", async () => {
    await show();
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: "s" } });
    expect(remote().textContent!.replaceAll("⋯", "")).toBe("Remote 3originactive2 branchesfeatures/loginfeatures/searchupstreamno branches yetstale/old");
  });
});

describe("folders", () => {
  const TOP = 100;
  const lineY = (index: number) => TOP + index * 26 + 5;
  const nav = () => screen.getByRole("navigation", { name: "References" });
  const local = (name: string, isHead = false): Refs_Serialize["locals"][number] => ({
    name,
    oid: oid(isHead ? "a" : "b"),
    upstream: null,
    upstream_configured: false,
    upstream_remote: null,
    upstream_branch: null,
    ahead: 0,
    behind: 0,
    is_head: isHead,
    worktree: null,
  });
  const grouped: Refs_Serialize = {
    ...refs,
    locals: [local("features/login"), local("features/search", true), local("hotfix-1"), local("main"), local("sdd/mem-probe")],
    remotes: [],
    remote_names: [],
    active_remote: null,
  };
  const folder = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}, folder, `) });
  /** The texts of the lines under LOCAL, top to bottom. */
  const localTexts = () => [...screen.getByRole("group", { name: /^Local/ }).querySelectorAll("div.absolute")].slice(1).map((d) => d.textContent!.replaceAll("⋯", ""));
  afterEach(() => {
    forgetFolds(2, new Set());
    forgetFolds(3, new Set());
  });

  async function show(r: Refs_Serialize = grouped, props: Partial<Parameters<typeof RefsPanel>[0]> = {}) {
    commands.refsList.mockResolvedValue(r);
    const view = render(<RefsPanel onAddRemote={() => {}} repoId={2} onJump={() => {}} onMenu={() => {}} {...props} />);
    await screen.findByRole("group", { name: /^Local/ });
    nav().getBoundingClientRect = () => new DOMRect(0, TOP, 200, 400);
    return view;
  }

  test("a branch inside a folder shows the part after the prefix; its tip starts with the full name", async () => {
    await show({ ...grouped, locals: grouped.locals.map((b) => (b.name === "features/login" ? { ...b, upstream: "origin/features/login" } : b)) });
    expect(localTexts()).toEqual(["features2", "login", "searchHEAD", "hotfix-1", "main", "sdd/mem-probe"]);
    const login = screen.getByRole("button", { name: "login" });
    expect(login.getAttribute("title")).toBe("features/login\norigin/features/login");
    expect(screen.getByRole("button", { name: /^search/ }).getAttribute("title")).toBe("features/search");
    // A flat line's tip is as before.
    expect(screen.getByRole("button", { name: "hotfix-1" }).getAttribute("title")).toBeNull();
    expect(screen.getByRole("button", { name: "Actions for features/login" })).toBeTruthy();
    // Indented one step (12 px) under the folder, on top of the section's.
    expect(login.style.paddingLeft).toBe("36px");
    expect(screen.getByRole("button", { name: "hotfix-1" }).style.paddingLeft).toBe("");
  });

  test("a nested branch's tip shows its full name on one line, a control character marked", async () => {
    await show({ ...grouped, locals: grouped.locals.map((b) => (b.name === "features/login" ? { ...b, name: "features/lo\u202Egin" } : b)) });
    const line = screen.getByRole("button", { name: "lo[U+202E]gin" });
    expect(line.getAttribute("title")).toBe("features/lo[U+202E]gin");
  });

  test("a folder's line is a named button that folds by click, Enter, Space, Left and Right", async () => {
    const user = userEvent.setup();
    await show();
    const f = folder("features");
    expect(f.getAttribute("aria-label")).toBe("features, folder, 2 branches");
    expect(f.getAttribute("aria-expanded")).toBe("true");
    expect(f.textContent).toBe("features2");
    fireEvent.click(f);
    expect(folder("features").getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("button", { name: "login" })).toBeNull();
    fireEvent.click(folder("features"));
    expect(screen.getByRole("button", { name: "login" })).toBeTruthy();
    folder("features").focus();
    await user.keyboard("{Enter}");
    expect(folder("features").getAttribute("aria-expanded")).toBe("false");
    await user.keyboard(" ");
    expect(folder("features").getAttribute("aria-expanded")).toBe("true");
    fireEvent.keyDown(folder("features"), { key: "ArrowLeft" });
    expect(folder("features").getAttribute("aria-expanded")).toBe("false");
    fireEvent.keyDown(folder("features"), { key: "ArrowLeft" });
    expect(folder("features").getAttribute("aria-expanded")).toBe("false");
    fireEvent.keyDown(folder("features"), { key: "ArrowRight" });
    expect(folder("features").getAttribute("aria-expanded")).toBe("true");
  });

  test("a folder has no menu, is not dragged and takes no drop", async () => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    const onMenu = vi.fn();
    const onSwitch = vi.fn();
    await show(grouped, { onMenu, onSwitch });
    const f = folder("features");
    expect(f.closest("div.absolute")!.querySelectorAll("button")).toHaveLength(1);
    fireEvent.contextMenu(f, { button: 2, clientX: 5, clientY: 5 });
    fireEvent.keyDown(f, { key: "ContextMenu" });
    fireEvent.doubleClick(f);
    expect(onMenu).not.toHaveBeenCalled();
    expect(onSwitch).not.toHaveBeenCalled();
    fireEvent.pointerDown(f, { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(f, { clientX: 40, clientY: 10, pointerId: 1, buttons: 1 });
    expect(currentDrag()).toBeNull();
    fireEvent.pointerUp(f, { clientX: 40, clientY: 10, pointerId: 1 });
    fireEvent.pointerDown(document.body);
    // 0 Local, 1 features, 2 login, 3 search, 4 hotfix-1.
    expect(dropAt(2, 50, lineY(1))).toBeNull();
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "features/login", current: false });
    vi.restoreAllMocks();
  });

  test("a folded folder holding the current branch carries the tint and the bar and says so", async () => {
    await show();
    const box = () => folder("features").closest<HTMLElement>("div.absolute")!;
    expect(lit(box())).toBe(false);
    expect(lit(screen.getByRole("button", { name: /^search/ }).closest<HTMLElement>("div.absolute")!)).toBe(true);
    fireEvent.click(folder("features"));
    expect(lit(box())).toBe(true);
    expect(folder("features").getAttribute("aria-label")).toBe("features, folder, 2 branches, holds the current branch");
    // On the tint its count is fg.
    expect(within(folder("features")).getByText("2").classList.contains("text-fg")).toBe(true);
    // No other line is lit.
    expect([...screen.getByRole("navigation").querySelectorAll<HTMLElement>("div.absolute")].filter(lit)).toHaveLength(1);
    fireEvent.click(folder("features"));
    expect(lit(box())).toBe(false);
    expect(folder("features").getAttribute("aria-label")).toBe("features, folder, 2 branches");
  });

  test("an open folder above a folded one holding the current branch is not marked", async () => {
    await show({ ...grouped, locals: [local("a/b/1", true), local("a/b/2"), local("a/c"), local("main")] });
    fireEvent.click(folder("b"));
    expect(folder("a").getAttribute("aria-label")).toBe("a, folder, 3 branches");
    expect(folder("b").getAttribute("aria-label")).toBe("b, folder, 2 branches, holds the current branch");
    expect(lit(folder("a").closest<HTMLElement>("div.absolute")!)).toBe(false);
    expect(lit(folder("b").closest<HTMLElement>("div.absolute")!)).toBe(true);
  });

  test("priority branches stay first, flat and numbered, outside every folder", async () => {
    await show(grouped, { priority: ["features/login", "main"] });
    // `features/search` is then alone under its prefix: no folder.
    expect(localTexts()).toEqual(["1features/login", "2main", "features/searchHEAD", "hotfix-1", "sdd/mem-probe"]);
    expect(screen.queryByRole("button", { name: /folder/ })).toBeNull();
    cleanup();
    await show({ ...grouped, locals: [...grouped.locals, local("features/x")] }, { priority: ["main"] });
    expect(localTexts()).toEqual(["1main", "features3", "login", "searchHEAD", "x", "hotfix-1", "sdd/mem-probe"]);
    expect(folder("features").getAttribute("aria-label")).toBe("features, folder, 3 branches");
  });

  test("the filter flattens the lists; emptying it brings back the folds", async () => {
    await show();
    fireEvent.click(folder("features"));
    const field = screen.getByRole("searchbox", { name: "Filter references" });
    fireEvent.change(field, { target: { value: "e" } });
    expect(localTexts()).toEqual(["features/login", "features/searchHEAD", "sdd/mem-probe"]);
    expect(screen.queryByRole("button", { name: /folder/ })).toBeNull();
    expect(dropAt(2, 50, lineY(2))).toEqual({ kind: "Branch", name: "features/search", current: true });
    fireEvent.change(field, { target: { value: "" } });
    expect(localTexts()).toEqual(["features2", "hotfix-1", "main", "sdd/mem-probe"]);
    expect(folder("features").getAttribute("aria-expanded")).toBe("false");
  });

  test("a fold outlives the panel: shown again, the folder is still folded", async () => {
    const { unmount } = await show();
    fireEvent.click(folder("features"));
    unmount();
    await show();
    expect(folder("features").getAttribute("aria-expanded")).toBe("false");
    // Another repository's folders are its own.
    cleanup();
    commands.refsList.mockResolvedValue(grouped);
    render(<RefsPanel onAddRemote={() => {}} repoId={3} onJump={() => {}} />);
    await screen.findByRole("group", { name: /^Local/ });
    expect(folder("features").getAttribute("aria-expanded")).toBe("true");
  });

  test("a fold whose folder is gone is forgotten", async () => {
    const handle = createRef<RefsHandle>();
    await show(grouped, { ref: handle });
    fireEvent.click(folder("features"));
    expect(foldsOf(2).size).toBe(1);
    // One `features/…` branch left: no folder, and its fold goes.
    commands.refsList.mockResolvedValue({ ...grouped, locals: grouped.locals.filter((b) => b.name !== "features/login") });
    handle.current!.refresh();
    await vi.waitFor(() => expect(screen.getByRole("button", { name: /^features\/search/ })).toBeTruthy());
    await vi.waitFor(() => expect(foldsOf(2).size).toBe(0));
    // Back again, it starts open.
    commands.refsList.mockResolvedValue(grouped);
    handle.current!.refresh();
    await vi.waitFor(() => expect(folder("features").getAttribute("aria-expanded")).toBe("true"));
  });

  test("a fold whose folder still exists, though folded inside another, is kept", async () => {
    const handle = createRef<RefsHandle>();
    await show({ ...grouped, locals: [local("a/b/1"), local("a/b/2"), local("a/c"), local("main", true)] }, { ref: handle });
    fireEvent.click(folder("b"));
    fireEvent.click(folder("a"));
    handle.current!.refresh();
    await vi.waitFor(() => expect(commands.refsList).toHaveBeenCalledTimes(2));
    await Promise.resolve();
    expect(foldsOf(2).size).toBe(2);
    fireEvent.click(folder("a"));
    expect(folder("b").getAttribute("aria-expanded")).toBe("false");
  });

  test("only the lines in view are in the document with 7,000 branches", async () => {
    const locals: Refs_Serialize["locals"] = [];
    for (let i = 0; i < 2000; i++) locals.push(local(`team-${String(i % 20).padStart(2, "0")}/topic-${String(i).padStart(4, "0")}`, i === 0));
    const remotes = Array.from({ length: 5000 }, (_, i) => ({ name: `origin/deep/a${i % 5}/b${i % 25}/leaf-${String(i).padStart(4, "0")}`, oid: oid("c") }));
    locals.sort((a, b) => (a.name < b.name ? -1 : 1));
    remotes.sort((a, b) => (a.name < b.name ? -1 : 1));
    await show({ ...grouped, locals, remotes, remote_names: ["origin"], active_remote: "origin" });
    const all = nav().firstElementChild!;
    const drawn = () => Array.from(all.children).reduce((n, g) => n + g.childElementCount, 0);
    expect(drawn()).toBeLessThan(100);
    expect(screen.getByRole("group", { name: "Local (2000)" })).toBeTruthy();
    // Folding a folder shortens the list by its lines.
    const height = () => parseInt((all as HTMLElement).style.height, 10) / 26;
    const before = height();
    fireEvent.click(folder("team-00"));
    expect(height()).toBe(before - 100);
    expect(drawn()).toBeLessThan(100);
  });

  describe("while dragging", () => {
    let stop: () => void;
    beforeEach(() => {
      vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
      vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
      vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
      const bench = { repoId: 2, refs: () => grouped, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog() {} };
      stop = setDropTarget(2, { bench, row: () => null, drop: vi.fn() });
    });
    afterEach(() => {
      fireEvent.blur(window);
      fireEvent.pointerDown(document.body);
      stop();
      vi.restoreAllMocks();
    });
    const move = (y: number) => fireEvent.pointerMove(nav(), { clientX: 50, clientY: y, pointerId: 1, buttons: 1 });
    const MARK = "outline-accent";

    test("folded, then opened by the keyboard mid-drag: the drop lands on the line under the pointer", async () => {
      await show();
      fireEvent.click(folder("features"));
      // 0 Local, 1 features (folded), 2 hotfix-1, 3 main, 4 sdd/mem-probe.
      fireEvent.pointerDown(screen.getByRole("button", { name: "v1.0" }), { button: 0, clientX: 50, clientY: lineY(7), pointerId: 1 });
      move(lineY(7) + 10);
      move(lineY(2));
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "hotfix-1", current: false });
      expect(screen.getByRole("button", { name: "hotfix-1" }).closest("div.absolute")!.classList.contains(MARK)).toBe(true);
      move(lineY(1));
      expect(currentDrag()?.over).toBeNull();
      expect(folder("features").closest("div.absolute")!.classList.contains(MARK)).toBe(false);
      // Opened mid-drag: line 2 is now login, line 4 hotfix-1.
      fireEvent.keyDown(folder("features"), { key: "ArrowRight" });
      move(lineY(2));
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "features/login", current: false });
      expect(screen.getByRole("button", { name: "login" }).closest("div.absolute")!.classList.contains(MARK)).toBe(true);
      move(lineY(4));
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "hotfix-1", current: false });
      move(lineY(3));
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "features/search", current: true });
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(3), pointerId: 1 });
    });

    test("opened by the keyboard under a still pointer: the mark moves to the line now under it at once (B118)", async () => {
      await show();
      fireEvent.click(folder("features"));
      fireEvent.pointerDown(screen.getByRole("button", { name: "v1.0" }), { button: 0, clientX: 50, clientY: lineY(7), pointerId: 1 });
      move(lineY(7) + 10);
      move(lineY(2));
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "hotfix-1", current: false });
      // No move after the key: line 2 is now login.
      fireEvent.keyDown(folder("features"), { key: "ArrowRight" });
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "features/login", current: false });
      expect(screen.getByRole("button", { name: "login" }).closest("div.absolute")!.classList.contains(MARK)).toBe(true);
      expect(screen.getByRole("button", { name: "hotfix-1" }).closest("div.absolute")!.classList.contains(MARK)).toBe(false);
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(2), pointerId: 1 });
    });

    test("a wheel scroll under a still pointer: the mark moves to the line now under it at once (B118, B139)", async () => {
      await show();
      fireEvent.pointerDown(screen.getByRole("button", { name: "v1.0" }), { button: 0, clientX: 50, clientY: lineY(9), pointerId: 1 });
      move(lineY(9) + 10);
      // 0 Local, 1 features, 2 login, 3 search, 4 hotfix-1, 5 main.
      move(lineY(4));
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "hotfix-1", current: false });
      nav().scrollTop = 26;
      fireEvent.scroll(nav());
      expect(currentDrag()?.over).toEqual({ kind: "Branch", name: "main", current: false });
      fireEvent.pointerUp(nav(), { clientX: 50, clientY: lineY(4), pointerId: 1 });
    });
  });
});
