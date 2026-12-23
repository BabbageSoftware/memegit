import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { createRef } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  refsList: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({ commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) } } }));

import { currentDrag } from "../drag/drag";
import { RefsPanel, type RefsHandle } from "./RefsPanel";

const oid = (c: string) => c.repeat(40);

const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat/x", oid: oid("b"), upstream: null, upstream_configured: false, ahead: 0, behind: 0, is_head: false },
    { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, ahead: 2, behind: 1, is_head: true },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [
    { name: "v1.0", oid: oid("f") },
    { name: "on-a-blob", oid: null },
  ],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
  remote_names: [],
};

beforeEach(() => {
  vi.clearAllMocks();
  commands.refsList.mockResolvedValue(refs);
});
afterEach(cleanup);

test("RefsPanel groups Local, Remote, Tags, Stashes and marks HEAD", async () => {
  render(<RefsPanel repoId={2} onJump={() => {}} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  expect(within(local).getByText("feat/x")).toBeTruthy();
  const main = within(local).getByRole("button", { name: /^main/ });
  expect(main.getAttribute("aria-current")).toBe("true");
  expect(within(main).getByText("HEAD")).toBeTruthy();
  expect(main.textContent).toContain("↑2");
  expect(main.textContent).toContain("↓1");
  expect(within(local).getByRole("button", { name: /^feat\/x/ }).getAttribute("aria-current")).toBeNull();
  expect(within(screen.getByRole("group", { name: /Remote/ })).getByText("origin/main")).toBeTruthy();
  expect(within(screen.getByRole("group", { name: /Tags/ })).getByText("v1.0")).toBeTruthy();
  expect(within(screen.getByRole("group", { name: /Stashes/ })).getByText(/WIP on main: tidy/)).toBeTruthy();
  expect(commands.refsList).toHaveBeenCalledWith(2);
});

test("ref names render as text", async () => {
  commands.refsList.mockResolvedValue({
    ...refs,
    locals: [{ name: "<img src=x>", oid: oid("d"), upstream: null, ahead: 0, behind: 0, is_head: false }],
  });
  const { container } = render(<RefsPanel repoId={2} onJump={() => {}} />);
  expect(await screen.findByText("<img src=x>")).toBeTruthy();
  expect(container.querySelector("img")).toBeNull();
});

test("choosing a branch jumps to its commit", async () => {
  const onJump = vi.fn();
  render(<RefsPanel repoId={2} onJump={onJump} />);
  fireEvent.click(await screen.findByRole("button", { name: /^feat\/x/ }));
  expect(onJump).toHaveBeenCalledWith(oid("b"));
});

test("remote branches and tags jump to their commit; a tag with none is plain text", async () => {
  const onJump = vi.fn();
  render(<RefsPanel repoId={2} onJump={onJump} />);
  fireEvent.click(await screen.findByRole("button", { name: "origin/main" }));
  fireEvent.click(screen.getByRole("button", { name: "v1.0" }));
  expect(onJump.mock.calls).toEqual([[oid("a")], [oid("f")]]);
  expect(screen.getByText("on-a-blob")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "on-a-blob" })).toBeNull();
});

test("a detached HEAD is shown and marked", async () => {
  commands.refsList.mockResolvedValue({ ...refs, head: { Detached: oid("e") } });
  render(<RefsPanel repoId={2} onJump={() => {}} />);
  const local = await screen.findByRole("group", { name: /Local/ });
  const head = within(local).getByRole("button", { name: /detached at eeeeeee/ });
  expect(head.getAttribute("aria-current")).toBe("true");
});

test("refresh re-reads the references and a failure is reported", async () => {
  const onError = vi.fn();
  const handle = createRef<RefsHandle>();
  render(<RefsPanel repoId={2} onJump={() => {}} onError={onError} ref={handle} />);
  await screen.findByText("feat/x");
  commands.refsList.mockRejectedValue({ kind: "Io", message: "gone", detail: null });
  handle.current!.refresh();
  await vi.waitFor(() => expect(onError).toHaveBeenCalledWith({ kind: "Io", message: "gone", detail: null }));
  expect(commands.refsList).toHaveBeenCalledTimes(2);
});

test("a long list keeps only the lines in view in the document", async () => {
  const tags = Array.from({ length: 2000 }, (_, i) => ({ name: `tag-${String(i).padStart(4, "0")}`, oid: null }));
  commands.refsList.mockResolvedValue({ ...refs, tags });
  render(<RefsPanel repoId={2} onJump={() => {}} />);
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
  render(<RefsPanel repoId={2} onJump={() => {}} />);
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
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    expect(field().getAttribute("placeholder")).toBe("Filter");
    type("FEAT");
    expect(within(screen.getByRole("group", { name: "Local (1)" })).getByText("feat/x")).toBeTruthy();
    expect(within(screen.getByRole("group", { name: "Remote (1)" })).getByText("origin/Feat-y")).toBeTruthy();
    expect(within(screen.getByRole("group", { name: "Tags (1)" })).getByText("feature-freeze")).toBeTruthy();
    expect(screen.getByRole("group", { name: "Stashes (0)" })).toBeTruthy();
    for (const gone of ["main", "origin/main", "v1.0", "on-a-blob", "WIP on main: tidy"]) expect(screen.queryByText(gone)).toBeNull();
  });

  test("a stash is kept by its message", async () => {
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    type("tidy");
    expect(within(screen.getByRole("group", { name: "Stashes (1)" })).getByText(/WIP on main: tidy/)).toBeTruthy();
    expect(screen.getByRole("group", { name: "Local (0)" })).toBeTruthy();
  });

  test("sections that keep a line show open while the field has text, and go back when it is emptied", async () => {
    render(<RefsPanel repoId={2} onJump={() => {}} />);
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

  test("Escape in the field empties it", async () => {
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    await screen.findByText("feat/x");
    type("v1");
    expect(screen.queryByText("feat/x")).toBeNull();
    fireEvent.keyDown(field(), { key: "Escape" });
    expect((field() as HTMLInputElement).value).toBe("");
    expect(screen.getByText("feat/x")).toBeTruthy();
  });

  test("nothing kept", async () => {
    const { container } = render(<RefsPanel repoId={2} onJump={() => {}} />);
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
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    await screen.findByRole("group", { name: "Tags (2000)" });
    type("TAG-");
    const group = screen.getByRole("group", { name: "Tags (2000)" });
    expect(within(group).getByText("tag-0000")).toBeTruthy();
    expect(within(group).queryByText("tag-1500")).toBeNull();
    expect(group.childElementCount).toBeLessThan(100);
  });
});

test("a section heading shows its icon and its count at the right", async () => {
  render(<RefsPanel repoId={2} onJump={() => {}} />);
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
  render(<RefsPanel repoId={2} onJump={() => {}} onMenu={onMenu} />);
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
  render(<RefsPanel repoId={2} onJump={onJump} />);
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
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    const nav = await screen.findByRole("navigation", { name: "References" });
    expect(drag(screen.getByRole("button", { name: /^feat\/x/ }))).toEqual({ kind: "Ref", target: { kind: "Local", name: "feat/x", oid: oid("b"), isHead: false } });
    expect(Element.prototype.setPointerCapture).toHaveBeenLastCalledWith(1);
    expect(vi.mocked(Element.prototype.setPointerCapture).mock.contexts.at(-1)).toBe(nav);
    expect(drag(screen.getByRole("button", { name: "origin/main" }))).toEqual({ kind: "Ref", target: { kind: "Remote", name: "origin/main", oid: oid("a") } });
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
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    const local = await screen.findByRole("group", { name: /Local/ });
    const feat = screen.getByRole("button", { name: /^feat\/x/ });
    expect(pressDefaultCancelled(feat)).toBe(true);
    expect(pressDefaultCancelled(feat, { button: 2 })).toBe(false);
    for (const key of ["metaKey", "ctrlKey", "shiftKey", "altKey"]) expect(pressDefaultCancelled(feat, { [key]: true })).toBe(false);
    expect(pressDefaultCancelled(within(local).getByRole("button", { name: /^main/ }))).toBe(false);
    expect(pressDefaultCancelled(within(screen.getByRole("group", { name: /Stashes/ })).getByText(/WIP on main: tidy/))).toBe(false);
  });

  test("a press on a line that may be dragged, released within 4 px, still jumps to the branch", async () => {
    const onJump = vi.fn();
    render(<RefsPanel repoId={2} onJump={onJump} />);
    const feat = await screen.findByRole("button", { name: /^feat\/x/ });
    fireEvent.pointerDown(feat, { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.mouseDown(feat, { button: 0, clientX: 10, clientY: 10 });
    fireEvent.pointerMove(feat, { clientX: 13, clientY: 10, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(feat, { clientX: 13, clientY: 10, pointerId: 1 });
    fireEvent.mouseUp(feat, { button: 0, clientX: 13, clientY: 10 });
    fireEvent.click(feat);
    expect(onJump).toHaveBeenCalledWith(oid("b"));
  });

  test("the current branch, a stash and a tag without a commit start no drag", async () => {
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    const local = await screen.findByRole("group", { name: /Local/ });
    expect(drag(within(local).getByRole("button", { name: /^main/ }))).toBeNull();
    expect(drag(within(screen.getByRole("group", { name: /Stashes/ })).getByText(/WIP on main: tidy/))).toBeNull();
    expect(drag(screen.getByText("on-a-blob"))).toBeNull();
    expect(Element.prototype.setPointerCapture).not.toHaveBeenCalled();
  });
});

describe("the Remote heading's plus and a remote with no branches", () => {
  const bare: Refs_Serialize = { ...refs, remotes: [], remote_names: ["origin"] };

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

  test("a remote with no branch has a line with its name and no branches yet; not a button, no menu", async () => {
    commands.refsList.mockResolvedValue(bare);
    render(<RefsPanel repoId={2} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (0)" });
    const line = within(group).getByText("origin").parentElement!;
    expect(line.textContent).toBe("originno branches yet");
    expect(within(line).getByText("no branches yet").className).toContain("text-fg-muted");
    // Not a button, and nothing beside it: the group's only buttons are its heading's.
    expect(line.closest("button")).toBeNull();
    expect(within(line.parentElement!).queryAllByRole("button")).toHaveLength(0);
    expect(within(group).getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent)).toEqual(["Remote 0", "Add remote"]);
    expect(screen.queryByRole("button", { name: "Actions for origin" })).toBeNull();
  });

  test("a remote with a branch has no such line", async () => {
    commands.refsList.mockResolvedValue({ ...refs, remote_names: ["origin"] });
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (1)" });
    expect(within(group).getByText("origin/main")).toBeTruthy();
    expect(screen.queryByText("no branches yet")).toBeNull();
  });

  test("among two remotes, only the one with no branch has the line, in name order", async () => {
    commands.refsList.mockResolvedValue({ ...refs, remote_names: ["origin", "upstream"] });
    render(<RefsPanel repoId={2} onJump={() => {}} />);
    const group = await screen.findByRole("group", { name: "Remote (1)" });
    expect(group.textContent).toBe("Remote 1origin/mainupstreamno branches yet");
  });

  test("the filter keeps or drops the line by the remote's name", async () => {
    commands.refsList.mockResolvedValue(bare);
    render(<RefsPanel repoId={2} onJump={() => {}} />);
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
