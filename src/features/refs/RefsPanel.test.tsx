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
  nav.scrollTop = 1500 * 22;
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
