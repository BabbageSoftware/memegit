/**
 * Push, pull and fetch follow each branch's upstream, as the interface offers them: the
 * Pull button and its menu, the first push's dialog, `Set upstream…` and `Remove upstream`, `Fetch NAME`, `Delete REMOTE/NAME…`, the
 * drop menu's push, and tips that name where each goes. Everything shown is built from the
 * references the interface holds; the core is called only by what is chosen.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import { dropEntries } from "../actions/pairActions";
import { paletteActions } from "../actions/paletteActions";
import { refMenuEntries } from "../actions/refActions";
import { toolbarActions } from "../actions/repoActions";
import type { WorkspaceContext } from "../actions/context";
import type { Action, Entry, PaletteEntry } from "../actions/types";
import { pullsKey } from "../pulls/store";
import type { DialogRequest, Workbench } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";
import { readPullMode, resetPullModeForTests } from "../settings/pullMode";
import { DeleteRemoteBranchDialog } from "./DeleteRemoteBranchDialog";
import { pullsRemote } from "./upstream";
import { cancelOp, remoteOps, resetOpsForTests } from "./ops";
import { asksWhere, pushOrAsk, pushPlan } from "./push";
import { NAME_NOT_SHOWN, PushDialog } from "./PushDialog";
import { Toolbar } from "./Toolbar";
import { UpstreamDialog } from "./UpstreamDialog";

const oid = (c: string) => c.repeat(40);
const UUID = expect.stringMatching(/^[0-9a-f-]{36}$/);
const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

const branch = (name: string, over: object = {}) => ({
  name,
  oid: oid("b"),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  upstream_kind: null,
  ahead: 0,
  behind: 0,
  is_head: false,
  worktree: null,
  ...over,
});

/** `main` tracks origin/main; `feat` has no upstream; `dev` tracks local main; `side` tracks fork/trunk; `x` tracks origin/x. */
const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    branch("dev", { upstream: "main", upstream_configured: true, upstream_remote: ".", upstream_branch: "main", upstream_kind: { Local: { branch: "main" } } }),
    branch("feat"),
    branch("main", { oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", upstream_kind: { Remote: { remote: "origin", branch: "main" } }, is_head: true }),
    branch("side", { upstream: "fork/trunk", upstream_configured: true, upstream_remote: "fork", upstream_branch: "trunk", upstream_kind: { Remote: { remote: "fork", branch: "trunk" } } }),
    branch("x", { oid: oid("e"), upstream: "origin/x", upstream_configured: true, upstream_remote: "origin", upstream_branch: "x", upstream_kind: { Remote: { remote: "origin", branch: "x" } } }),
  ],
  remotes: [
    { name: "fork/trunk", oid: oid("d") },
    { name: "origin/HEAD", oid: oid("a") },
    { name: "origin/feat-old", oid: oid("c") },
    { name: "origin/main", oid: oid("a") },
    { name: "origin/x", oid: oid("e") },
  ],
  tags: [],
  stashes: [],
  remote_names: ["fork", "origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};

/** REFS with HEAD on `name`. */
const on = (name: string): Refs_Serialize => ({ ...REFS, head: { Branch: name }, locals: REFS.locals.map((b) => ({ ...b, is_head: b.name === name })) });

let refsNow: Refs_Serialize = REFS;
const opened: DialogRequest[] = [];
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: (r) => void opened.push(r),
};

const entry = (entries: Entry[] | PaletteEntry[], id: string) => (entries as (Entry | PaletteEntry)[]).find((e) => e !== "separator" && e.id === id) as Action | undefined;
const local = (name: string): RefTarget => ({ kind: "Local", name, oid: oid("b"), isHead: refsNow.head && "Branch" in refsNow.head ? refsNow.head.Branch === name : false });

function showToolbar(refs: Refs_Serialize) {
  refsNow = refs;
  render(<Toolbar bench={bench} refs={refs} name="alpha" head={refs.head} />);
  const bar = screen.getByRole("toolbar", { name: "Repository" });
  const button = (text: string) => [...bar.querySelectorAll("button")].find((b) => b.textContent === text) as HTMLButtonElement;
  return { bar, button };
}

beforeEach(() => {
  resetBindings();
  resetPullModeForTests();
  notices.notifyError.mockReset();
  opened.length = 0;
  refsNow = REFS;
});
afterEach(async () => {
  cleanup();
  await settle();
  resetOpsForTests();
});

describe("Push", () => {
  test("with an upstream on a remote it pushes at once, and its tip names the target", async () => {
    const { button } = showToolbar(REFS);
    expect(button("Push").title).toBe("Push main to origin/main");
    fireEvent.click(button("Push"));
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, null, null, null, UUID);
    expect(opened).toEqual([]);
  });

  test("a push that went through but could not set the upstream shows the core's notice, on one line", async () => {
    commands.pushBranch.mockResolvedValue({ kind: "GitFailed", message: "Pushed ma\nin to origin, but could not make it the upstream.", detail: "git config failed", log_entry: 4 });
    const { button } = showToolbar(REFS);
    fireEvent.click(button("Push"));
    await settle();
    expect(notices.notifyError).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ message: "Pushed ma[U+000A]in to origin, but could not make it the upstream.", detail: "git config failed", log_entry: 4 }));
  });

  test("a push with nothing after it to tell shows no notice", async () => {
    commands.pushBranch.mockResolvedValue(null);
    const { button } = showToolbar(REFS);
    fireEvent.click(button("Push"));
    await settle();
    expect(notices.notifyError).not.toHaveBeenCalled();
  });

  test("an upstream on a remote under another name is not pushed to unasked: Push asks where", async () => {
    const [, , push] = toolbarActions(bench, on("side"), "alpha", null);
    expect(push.title).toBe("Push side… (choose where)");
    // The dialog will make the branch chosen the upstream.
    expect(push.preview).toBe("PushSetUpstream");
    expect(push.command).toBeNull();
    refsNow = on("side");
    await act(async () => push.run());
    expect(opened).toEqual([{ kind: "Push", branch: null, local: "side", label: "alpha" }]);
    expect(commands.pushBranch).not.toHaveBeenCalled();
  });

  test("pushPlan: at once only to an upstream on a remote under the branch's own name; every other case asks, and says which", () => {
    expect(pushPlan(REFS, "main")).toEqual({ kind: "Upstream", local: "main", remote: "origin", branch: "main" });
    expect(pushPlan(REFS, "x")).toEqual({ kind: "Upstream", local: "x", remote: "origin", branch: "x" });
    // No upstream.
    expect(pushPlan(REFS, "feat")).toEqual({ kind: "Ask", local: "feat", keeps: false, elsewhere: null });
    // A local branch as upstream, kept.
    expect(pushPlan(REFS, "dev")).toEqual({ kind: "Ask", local: "dev", keeps: true, elsewhere: null });
    // On a remote under another name: carried in the plan.
    expect(pushPlan(REFS, "side")).toEqual({ kind: "Ask", local: "side", keeps: false, elsewhere: { remote: "fork", branch: "trunk" } });
    // The same name on another remote than the active one still pushes at once.
    const onFork: Refs_Serialize = {
      ...REFS,
      locals: [...REFS.locals, branch("y", { upstream: "fork/y", upstream_configured: true, upstream_remote: "fork", upstream_branch: "y", upstream_kind: { Remote: { remote: "fork", branch: "y" } } })],
    };
    expect(pushPlan(onFork, "y")).toEqual({ kind: "Upstream", local: "y", remote: "fork", branch: "y" });
    expect(asksWhere(onFork, "y")).toBe(false);
    for (const name of ["feat", "dev", "side"]) expect(asksWhere(REFS, name)).toBe(true);
    expect(asksWhere(REFS, "main")).toBe(false);
  });

  test("without an upstream it asks where, and pushes nothing yet", async () => {
    const { button } = showToolbar(on("feat"));
    expect(button("Push").title).toBe("Push feat… (choose where)");
    fireEvent.click(button("Push"));
    await settle();
    expect(opened).toEqual([{ kind: "Push", branch: null, local: "feat", label: "alpha" }]);
    expect(commands.pushBranch).not.toHaveBeenCalled();
  });

  test("an upstream that is a local branch asks every time", async () => {
    const { button } = showToolbar(on("dev"));
    expect(button("Push").title).toBe("Push dev… (choose where)");
    fireEvent.click(button("Push"));
    fireEvent.click(button("Push"));
    await settle();
    expect(opened).toEqual([
      { kind: "Push", branch: null, local: "dev", label: "alpha" },
      { kind: "Push", branch: null, local: "dev", label: "alpha" },
    ]);
    expect(commands.pushBranch).not.toHaveBeenCalled();
  });

  test("a branch's own Push NAME follows the same rule", async () => {
    const pushOf = (name: string) => entry(refMenuEntries(bench, local(name), null), "ref.push")!;
    expect(pushOf("x").title).toBe("Push x to origin/x");
    expect(pushOf("side").title).toBe("Push side… (choose where)");
    expect(pushOf("feat").title).toBe("Push feat… (choose where)");
    pushOf("feat").run();
    pushOf("side").run();
    expect(opened).toEqual([
      { kind: "Push", branch: "feat", local: "feat", label: "feat" },
      { kind: "Push", branch: "side", local: "side", label: "side" },
    ]);
    pushOf("x").run();
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, "x", null, null, UUID);
  });

  test("an entry that opens the Push dialog says so with …; one that pushes at once does not", () => {
    const pushOf = (name: string) => entry(refMenuEntries(bench, local(name), null), "ref.push")!;
    expect(pushOf("feat").label).toBe("Push feat…");
    expect(pushOf("x").label).toBe("Push x");
    // An upstream on a remote under another name: the dialog asks where.
    expect(pushOf("side").label).toBe("Push side…");
    // A local upstream: the dialog asks where, keeping it.
    expect(pushOf("dev").label).toBe("Push dev…");
  });

  test("on a branch with no commits yet, Push opens no dialog: the core refuses at once, in its words (B169)", async () => {
    const unborn: Refs_Serialize = { ...REFS, head: { Unborn: "fresh" }, locals: [] };
    const { button } = showToolbar(unborn);
    // No dialog opens, so the tip promises none.
    expect(button("Push").title).toBe("Push fresh");
    const refusal = 'The branch "fresh" has no commits yet, so there is nothing to push.';
    commands.pushBranch.mockRejectedValueOnce({ kind: "GitFailed", message: refusal, detail: null });
    fireEvent.click(button("Push"));
    await settle();
    expect(opened).toEqual([]);
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, null, null, null, UUID);
    // The core's own sentence reaches a notice.
    expect(notices.notifyError).toHaveBeenCalledWith(expect.objectContaining({ message: refusal }));
    // The branch's own Push NAME: the same.
    commands.pushBranch.mockClear();
    await act(async () => pushOrAsk(bench, "fresh", "fresh"));
    await settle();
    expect(opened).toEqual([]);
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, "fresh", null, null, UUID);
  });

  test("with no remote at all it stays disabled", () => {
    const bare = { ...on("feat"), remote_names: [], active_remote: null, remotes: [] };
    const [, , push] = toolbarActions({ ...bench, refs: () => bare }, bare, "alpha", null);
    expect(push.disabled).toBe("Add a remote first: the plus beside REMOTE");
  });

  test("names in the tip are shown with their marks", () => {
    const evil = "fe\u202Eat";
    const refs = { ...REFS, head: { Branch: evil }, locals: [branch(evil, { is_head: true })] };
    expect(toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null)[2].title).toBe("Push fe[U+202E]at… (choose where)");
  });
});

describe("the Push dialog", () => {
  const field = (name: string) => screen.getByLabelText(name) as HTMLInputElement | HTMLSelectElement;

  test("offers the remotes with the active one chosen and the branch's own name; Enter pushes and sets the upstream", async () => {
    refsNow = on("feat");
    const onClose = vi.fn();
    render(<PushDialog bench={bench} branch={null} local="feat" label="alpha" onClose={onClose} />);
    expect(screen.getByRole("dialog", { name: "Push feat" })).toBeTruthy();
    const remote = field("Remote") as HTMLSelectElement;
    expect([...remote.options].map((o) => o.value)).toEqual(["fork", "origin"]);
    expect(remote.value).toBe("origin");
    expect(field("Branch name").value).toBe("feat");
    fireEvent.submit(field("Branch name").closest("form")!);
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, null, { remote: "origin", name: "feat", set_upstream: true }, null, UUID);
    expect(onClose).toHaveBeenCalled();
  });

  test("another remote and another name are pushed to as chosen", async () => {
    refsNow = on("feat");
    render(<PushDialog bench={bench} branch="feat" local="feat" label="feat" onClose={() => {}} />);
    fireEvent.change(field("Remote"), { target: { value: "fork" } });
    fireEvent.change(field("Branch name"), { target: { value: " f2 " } });
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, "feat", { remote: "fork", name: "f2", set_upstream: true }, null, UUID);
  });

  test("a branch whose upstream is a local branch keeps it: the push sets none", async () => {
    refsNow = on("dev");
    render(<PushDialog bench={bench} branch={null} local="dev" label="alpha" onClose={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, null, { remote: "origin", name: "dev", set_upstream: false }, null, UUID);
  });

  test("an upstream on a remote under another name is said under the fields, and Use REMOTE/OTHER fills them; the push sets the upstream", async () => {
    refsNow = on("side");
    render(<PushDialog bench={bench} branch={null} local="side" label="alpha" onClose={() => {}} />);
    // Prefilled as for any branch: the active remote and the branch's own name.
    expect(field("Remote").value).toBe("origin");
    expect(field("Branch name").value).toBe("side");
    expect(screen.getByText("side's upstream is fork/trunk, a branch with another name. Pushing makes the branch chosen here its upstream.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Use fork/trunk" }));
    expect(field("Remote").value).toBe("fork");
    expect(field("Branch name").value).toBe("trunk");
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, null, { remote: "fork", name: "trunk", set_upstream: true }, null, UUID);
  });

  test("pushed as prefilled, a branch whose upstream has another name gets the branch chosen as its upstream", async () => {
    refsNow = on("side");
    render(<PushDialog bench={bench} branch="side" local="side" label="side" onClose={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, "side", { remote: "origin", name: "side", set_upstream: true }, null, UUID);
  });

  test("with no upstream, or a local one, there is no note and no Use button", () => {
    for (const name of ["feat", "dev"]) {
      refsNow = on(name);
      const view = render(<PushDialog bench={bench} branch={null} local={name} label="alpha" onClose={() => {}} />);
      expect(screen.queryByText(/a branch with another name/)).toBeNull();
      expect(screen.queryByRole("button", { name: /^Use / })).toBeNull();
      view.unmount();
    }
  });

  test("Use REMOTE/OTHER is offered only when the upstream's remote is listed and its name shows as it is; the note still says it", () => {
    const tracking = (remote: string, upstream: string): Refs_Serialize => ({
      ...on("side"),
      locals: on("side").locals.map((b) =>
        b.name === "side" ? { ...b, upstream: `${remote}/${upstream}`, upstream_remote: remote, upstream_branch: upstream, upstream_kind: { Remote: { remote, branch: upstream } } } : b,
      ),
    });
    for (const refs of [tracking("fork", "tr\u202Eunk"), { ...tracking("gone", "trunk"), remote_names: ["fork", "origin"] }]) {
      refsNow = refs;
      const view = render(<PushDialog bench={bench} branch={null} local="side" label="alpha" onClose={() => {}} />);
      expect(screen.getByText(/a branch with another name/)).toBeTruthy();
      expect(screen.queryByRole("button", { name: /^Use / })).toBeNull();
      view.unmount();
    }
    // The note shows a name through oneLine.
    refsNow = tracking("fork", "tr\u202Eunk");
    render(<PushDialog bench={bench} branch={null} local="side" label="alpha" onClose={() => {}} />);
    expect(screen.getByText(/fork\/tr\[U\+202E\]unk, a branch with another name/)).toBeTruthy();
  });

  test("an empty name pushes nothing", () => {
    render(<PushDialog bench={bench} branch={null} local="feat" label="alpha" onClose={() => {}} />);
    fireEvent.change(field("Branch name"), { target: { value: "  " } });
    expect((screen.getByRole("button", { name: "Push" }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("Pull", () => {
  test("runs the saved default; its tip names the upstream and the pull", async () => {
    const { button } = showToolbar(REFS);
    expect(button("Pull").title).toBe("Pull origin/main into main (fast-forward if possible)");
    fireEvent.click(button("Pull"));
    await settle();
    expect(commands.pull).toHaveBeenCalledExactlyOnceWith(1, null, UUID);
    cleanup();
    readPullMode("Rebase", 0);
    expect(showToolbar(on("dev")).button("Pull").title).toBe("Pull main into dev (rebase)");
  });

  test("with a local upstream it pulls even with no remote at all: it fetches nothing", () => {
    const bare = { ...on("dev"), remote_names: [], active_remote: null, remotes: [] };
    refsNow = bare;
    const [, pull] = toolbarActions({ ...bench, refs: () => bare }, bare, "alpha", null);
    expect(pull.disabled).toBeNull();
    expect(entry(refMenuEntries({ ...bench, refs: () => bare }, local("dev"), null), "ref.pull")!.disabled).toBeNull();
    // A branch with no upstream still says why.
    const feat = { ...bare, head: { Branch: "feat" } };
    expect(toolbarActions({ ...bench, refs: () => feat }, feat, "alpha", null)[1].disabled).toBe("Add a remote first: the plus beside REMOTE");
  });

  test("without an upstream it is disabled with the design's tip", () => {
    const { button } = showToolbar(on("feat"));
    expect(button("Pull").disabled).toBe(true);
    expect(button("Pull").title).toBe("feat has no upstream. Set one from its menu.");
    const pull = entry(refMenuEntries(bench, local("feat"), null), "ref.pull")!;
    expect(pull.disabled).toBe("feat has no upstream. Set one from its menu.");
  });

  test("the arrow lists Fetch all and the three pulls, the saved one marked (default)", async () => {
    const { bar } = showToolbar(REFS);
    const arrow = within(bar).getByRole("button", { name: "Pull options" });
    expect(arrow.getAttribute("aria-haspopup")).toBe("menu");
    fireEvent.click(arrow);
    const menu = screen.getByRole("menu");
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual([
      "Fetch all",
      "Pull (fast-forward if possible) (default)",
      "Pull (fast-forward only)",
      "Pull (rebase)",
    ]);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Pull (fast-forward only)" }));
    await settle();
    expect(commands.pull).toHaveBeenCalledExactlyOnceWith(1, "FfOnly", UUID);
    // Run once: the default is the same.
    expect(commands.settingsSetPullMode).not.toHaveBeenCalled();
    expect(screen.queryByRole("menu")).toBeNull();

    readPullMode("Rebase", 0);
    fireEvent.click(within(bar).getByRole("button", { name: "Pull options" }));
    const again = within(screen.getByRole("menu")).getAllByRole("menuitem").map((m) => m.textContent);
    expect(again).toEqual(["Fetch all", "Pull (fast-forward if possible)", "Pull (fast-forward only)", "Pull (rebase) (default)"]);
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Fetch all" }));
    await settle();
    expect(commands.fetchAll).toHaveBeenCalledExactlyOnceWith(1, UUID);
  });

  test("without an upstream the pulls in the menu are disabled; Fetch all is not", () => {
    const { bar } = showToolbar(on("feat"));
    fireEvent.click(within(bar).getByRole("button", { name: "Pull options" }));
    const items = within(screen.getByRole("menu")).getAllByRole("menuitem") as HTMLButtonElement[];
    expect(items.map((i) => i.disabled)).toEqual([false, true, true, true]);
  });
});

describe("Fetch", () => {
  test("the toolbar's Fetch fetches every remote", async () => {
    const { button } = showToolbar(REFS);
    expect(button("Fetch").title).toBe("Fetch every remote and remove remote branches that are gone from it");
    fireEvent.click(button("Fetch"));
    await settle();
    expect(commands.fetchAll).toHaveBeenCalledExactlyOnceWith(1, UUID);
    expect(commands.fetchRemote).not.toHaveBeenCalled();
  });

  test("a partial failure's notice names the remotes that failed, as text on one line", async () => {
    commands.fetchAll.mockRejectedValue({ kind: "GitFailed", message: "Could not fetch fo\u202Erk and up\nstream.", detail: "fork: …", log_entry: 3 });
    const { button } = showToolbar(REFS);
    fireEvent.click(button("Fetch"));
    await settle();
    expect(notices.notifyError).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ message: "Could not fetch fo[U+202E]rk and up[U+000A]stream.", detail: "fork: …", log_entry: 3 }));
  });

  test("Fetch NAME on a remote's menu fetches that one", async () => {
    const entries = refMenuEntries(bench, { kind: "RemoteRepo", name: "fork" }, null);
    const fetch = entry(entries, "remote.fetchOne")!;
    expect(fetch.label).toBe("Fetch fork");
    expect(fetch.preview).toBe("Fetch");
    fetch.run();
    await settle();
    expect(commands.fetchRemote).toHaveBeenCalledExactlyOnceWith(1, "fork", UUID);
    expect(entry(refMenuEntries(bench, { kind: "RemoteRepo", name: "fork" }, "Wait"), "remote.fetchOne")!.disabled).toBe("Wait");
  });
});

describe("Set upstream and Remove upstream", () => {
  test("on a local branch's menu; Remove upstream only when one is set", async () => {
    for (const name of ["feat", "main", "dev", "side"]) {
      const entries = refMenuEntries(bench, local(name), null);
      expect(entry(entries, "branch.setUpstream")?.label, name).toBe("Set upstream…");
      expect(entry(entries, "branch.unsetUpstream")?.label, name).toBe(name === "feat" ? undefined : "Remove upstream");
    }
    entry(refMenuEntries(bench, local("feat"), null), "branch.setUpstream")!.run();
    expect(opened).toEqual([{ kind: "SetUpstream", branch: "feat" }]);
    entry(refMenuEntries(bench, local("side"), null), "branch.unsetUpstream")!.run();
    await settle();
    expect(commands.unsetUpstream).toHaveBeenCalledExactlyOnceWith(1, "side", expect.any(String));
  });

  test("in the palette, for the current branch", async () => {
    const ws = { bench, name: "alpha", status: () => null, selected: () => null, graph: () => null } as unknown as WorkspaceContext;
    const set = entry(paletteActions(null, ws), "branch.setUpstream")!;
    expect(set.label).toBe("Set upstream…");
    set.run();
    expect(opened).toEqual([{ kind: "SetUpstream", branch: "main" }]);
    entry(paletteActions(null, ws), "branch.unsetUpstream")!.run();
    await settle();
    expect(commands.unsetUpstream).toHaveBeenCalledExactlyOnceWith(1, "main", expect.any(String));
    refsNow = on("feat");
    expect(entry(paletteActions(null, ws), "branch.unsetUpstream")).toBeUndefined();
    expect(entry(paletteActions(null, ws), "branch.setUpstream")).toBeDefined();
  });
});

describe("the Set upstream dialog", () => {
  const options = () => [...document.querySelectorAll("datalist option")].map((o) => (o as HTMLOptionElement).value);

  test("the active remote is chosen when none is set, and its branches are offered with the same name first", async () => {
    render(<UpstreamDialog bench={bench} branch="x" onClose={() => {}} />);
    expect(screen.getByRole("dialog", { name: "Set the upstream of x" })).toBeTruthy();
    expect((screen.getByLabelText("Remote") as HTMLSelectElement).value).toBe("origin");
    const name = screen.getByLabelText("Branch") as HTMLInputElement;
    expect(name.value).toBe("x");
    expect(options()).toEqual(["x", "feat-old", "main"]);
    fireEvent.change(screen.getByLabelText("Remote"), { target: { value: "fork" } });
    expect(options()).toEqual(["trunk"]);
  });

  test("a branch whose name would not show as it is is not offered, and can still be typed", async () => {
    refsNow = { ...REFS, remotes: [...REFS.remotes, { name: "origin/evil\u202Eexe", oid: oid("c") }, { name: "origin/two\nlines", oid: oid("c") }] };
    render(<UpstreamDialog bench={bench} branch="feat" onClose={() => {}} />);
    expect(options()).toEqual(["feat-old", "main", "x"]);
    for (const o of document.querySelectorAll("option")) expect(o.value + o.textContent).not.toMatch(/[\u202E\n]/);
    fireEvent.change(screen.getByLabelText("Branch"), { target: { value: "evil\u202Eexe" } });
    fireEvent.click(screen.getByRole("button", { name: "Set upstream" }));
    await settle();
    expect(commands.setUpstream).toHaveBeenCalledExactlyOnceWith(1, "feat", "origin", "evil\u202Eexe", expect.any(String));
  });

  test("a branch name that would not show as it is is not filled into either dialog's field", () => {
    refsNow = { ...REFS, locals: [...REFS.locals, branch("ev\u202Eil")] };
    const first = render(<PushDialog bench={bench} branch={"ev\u202Eil"} local={"ev\u202Eil"} label="alpha" onClose={() => {}} />);
    expect((screen.getByLabelText("Branch name") as HTMLInputElement).value).toBe("");
    expect(screen.getByRole("dialog", { name: "Push ev[U+202E]il" })).toBeTruthy();
    first.unmount();
    render(<UpstreamDialog bench={bench} branch={"ev\u202Eil"} onClose={() => {}} />);
    expect((screen.getByLabelText("Branch") as HTMLInputElement).value).toBe("");
  });

  test("an empty field left so says why: the name cannot be shown and must be typed (B168)", () => {
    refsNow = { ...REFS, locals: [...REFS.locals, branch("ev\u202Eil")] };
    const first = render(<PushDialog bench={bench} branch={"ev\u202Eil"} local={"ev\u202Eil"} label="alpha" onClose={() => {}} />);
    const push = screen.getByLabelText("Branch name") as HTMLInputElement;
    expect(push.getAttribute("aria-describedby")).toBeTruthy();
    expect(document.getElementById(push.getAttribute("aria-describedby")!)?.textContent).toBe(NAME_NOT_SHOWN);
    // Typed: the line goes.
    fireEvent.change(push, { target: { value: "evil" } });
    expect(screen.queryByText(NAME_NOT_SHOWN)).toBeNull();
    first.unmount();
    const second = render(<UpstreamDialog bench={bench} branch={"ev\u202Eil"} onClose={() => {}} />);
    const up = screen.getByLabelText("Branch") as HTMLInputElement;
    expect(document.getElementById(up.getAttribute("aria-describedby")!)?.textContent).toBe(NAME_NOT_SHOWN);
    second.unmount();
    // A name that shows as it is: filled in, and no such line.
    render(<PushDialog bench={bench} branch={null} local="feat" label="alpha" onClose={() => {}} />);
    expect(screen.queryByText(NAME_NOT_SHOWN)).toBeNull();
  });

  test("the Push dialog's remotes are shown with their marks", () => {
    refsNow = { ...on("feat"), remote_names: ["fo\u202Erk", "origin"] };
    render(<PushDialog bench={bench} branch={null} local="feat" label="alpha" onClose={() => {}} />);
    const remote = screen.getByLabelText("Remote") as HTMLSelectElement;
    expect([...remote.options].map((o) => o.textContent)).toEqual(["fo[U+202E]rk", "origin"]);
  });

  test("the current upstream's remote and branch are chosen when one is set", () => {
    render(<UpstreamDialog bench={bench} branch="side" onClose={() => {}} />);
    expect((screen.getByLabelText("Remote") as HTMLSelectElement).value).toBe("fork");
    expect((screen.getByLabelText("Branch") as HTMLInputElement).value).toBe("trunk");
  });

  test("a name not in the list is allowed, and the dialog says the next push makes it", async () => {
    const onClose = vi.fn();
    render(<UpstreamDialog bench={bench} branch="feat" onClose={onClose} />);
    const name = screen.getByLabelText("Branch") as HTMLInputElement;
    expect(name.value).toBe("feat");
    const note = () => screen.queryByText(/next push/);
    expect(note()?.textContent).toBe("origin has no branch feat yet. The next push of feat makes it.");
    fireEvent.change(name, { target: { value: "main" } });
    expect(note()).toBeNull();
    fireEvent.change(name, { target: { value: "new" } });
    expect(note()?.textContent).toBe("origin has no branch new yet. The next push of feat makes it.");
    fireEvent.submit(name.closest("form")!);
    await settle();
    expect(commands.setUpstream).toHaveBeenCalledExactlyOnceWith(1, "feat", "origin", "new", expect.any(String));
    expect(onClose).toHaveBeenCalled();
  });

  test("the core's refusal is shown under the field and the dialog stays", async () => {
    const onClose = vi.fn();
    commands.setUpstream.mockRejectedValue({ kind: "GitFailed", message: "That is not a valid branch name.", detail: null });
    render(<UpstreamDialog bench={bench} branch="feat" onClose={onClose} />);
    fireEvent.change(screen.getByLabelText("Branch"), { target: { value: "a..b" } });
    fireEvent.click(screen.getByRole("button", { name: "Set upstream" }));
    await settle();
    expect(screen.getByText("That is not a valid branch name.")).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
    expect(notices.notifyError).not.toHaveBeenCalled();
  });
});

test("the remote pull requests belong to: the current branch's upstream's remote, else the active remote", () => {
  expect(pullsRemote(on("side"))).toBe("fork");
  expect(pullsRemote(on("main"))).toBe("origin");
  expect(pullsRemote(on("feat"))).toBe("origin");
  expect(pullsRemote({ ...on("feat"), active_remote: null })).toBeNull();
  // A local upstream is not a remote: the active one.
  expect(pullsRemote(on("dev"))).toBe("origin");
});

describe("Delete REMOTE/NAME", () => {
  test("on a remote branch's menu, as a danger entry; never for the remote's HEAD", () => {
    const del = entry(refMenuEntries(bench, { kind: "Remote", name: "origin/x", oid: oid("e") }, null), "ref.deleteRemote")!;
    expect(del.label).toBe("Delete origin/x…");
    expect(del.danger).toBe(true);
    expect(del.preview).toBe("DeleteRemoteBranch");
    del.run();
    expect(opened).toEqual([{ kind: "DeleteRemoteBranch", remote: "origin", name: "x", oid: oid("e") }]);
    expect(entry(refMenuEntries(bench, { kind: "Remote", name: "origin/HEAD", oid: oid("a") }, null), "ref.deleteRemote")).toBeUndefined();
  });

  test("the dialog says what goes, names the local branch that is kept, and sends the commit it was shown", async () => {
    const onClose = vi.fn();
    render(<DeleteRemoteBranchDialog bench={bench} remote="origin" name="x" oid={oid("e")} onClose={onClose} />);
    const dialog = screen.getByRole("alertdialog", { name: "Delete x on origin?" });
    expect(dialog.textContent).toContain("This removes the branch on the server for everyone. GitPerseus cannot undo it.");
    expect(dialog.textContent).toContain("Your local branch x tracks it. It is kept.");
    const button = within(dialog).getByRole("button", { name: "Delete origin/x" });
    // The default button is not the dangerous one.
    expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(button.className).toContain("text-danger");
    fireEvent.click(button);
    await settle();
    expect(commands.deleteRemoteBranch).toHaveBeenCalledExactlyOnceWith(1, "origin", "x", oid("e"), UUID);
    expect(onClose).toHaveBeenCalled();
  });

  test("the deletion is an operation like every push: the running indicator shows it, and Cancel stops that run", async () => {
    let finish: (e: unknown) => void = () => {};
    commands.deleteRemoteBranch.mockReturnValue(new Promise((_, reject) => (finish = reject)));
    render(<DeleteRemoteBranchDialog bench={bench} remote="origin" name="x" oid={oid("e")} onClose={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Delete origin/x" }));
    await settle();
    const opId = commands.deleteRemoteBranch.mock.calls[0][4];
    expect(remoteOps()).toEqual([expect.objectContaining({ opId, kind: "Push", repoId: 1, label: "Deleting origin/x" })]);
    cancelOp(opId);
    expect(commands.opCancel).toHaveBeenCalledExactlyOnceWith(opId);
    finish({ kind: "Cancelled", message: "Cancelled.", detail: null });
    await settle();
    expect(notices.notifyError).not.toHaveBeenCalled();
  });

  test("with no local branch tracking it, there is no such line", () => {
    render(<DeleteRemoteBranchDialog bench={bench} remote="origin" name="feat-old" oid={oid("c")} onClose={() => {}} />);
    expect(screen.getByRole("alertdialog").textContent).not.toContain("is kept");
  });
});

describe("the drop menu", () => {
  test("a local branch dropped on a remote branch offers to push it there, leaving the upstream as it is", async () => {
    const source = { kind: "Ref" as const, target: local("feat") };
    const entries = dropEntries(bench, source, null, { kind: "RemoteBranch", name: "origin/x" });
    expect(entries.map((e) => e.label)).toEqual(["Push feat to origin/x"]);
    entries[0].run();
    await settle();
    expect(commands.pushBranch).toHaveBeenCalledExactlyOnceWith(1, "feat", { remote: "origin", name: "x", set_upstream: false }, null, UUID);
    // Not from a tag, nor onto a remote's HEAD.
    expect(dropEntries(bench, { kind: "Ref", target: { kind: "Tag", name: "v1", oid: oid("f") } }, null, { kind: "RemoteBranch", name: "origin/x" })).toEqual([]);
    expect(dropEntries(bench, source, null, { kind: "RemoteBranch", name: "origin/HEAD" })).toEqual([]);
  });
});

describe("tips", () => {
  test("no tip says the active remote decides, or that Pull follows the person's Git settings", () => {
    for (const refs of [REFS, on("feat"), on("dev"), on("side"), null]) {
      for (const a of toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null).slice(0, 3)) {
        const said = `${a.title ?? ""} ${a.disabled ?? ""}`;
        expect(said).not.toMatch(/active remote|Git settings|upstream stays/);
      }
    }
  });
});

describe("pull requests", () => {
  test("their key follows the branch's upstream remote, else the active remote", () => {
    expect(JSON.parse(pullsKey(on("side"))!)[0]).toBe("fork");
    expect(JSON.parse(pullsKey(on("feat"))!)[0]).toBe("origin");
  });
});
