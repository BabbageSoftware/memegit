/**
 * Repositories on GitHub (design Part 3), the interface: `New repository` with `Local only`
 * and `On GitHub`, `Publish to GitHub…`, `Fork on GitHub…`, `Open on GitHub` on each menu
 * the design names, and the entries' cost (none: building a menu or the palette calls
 * nothing in the core).
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ errors: [] as { kind: string; message: string }[] }));
vi.mock("../oplog/Notice", async (original) => ({
  ...(await original<typeof import("../oplog/Notice")>()),
  notifyError: (e: { kind: string; message: string }) => notices.errors.push(e),
}));

import { commands, resetBindings } from "../../test/bindings";
import { commitMenuEntries } from "../actions/commitActions";
import { paletteActions } from "../actions/paletteActions";
import { refMenuEntries } from "../actions/refActions";
import type { Action, Entry } from "../actions/types";
import type { WorkspaceContext } from "../actions/context";
import { runningWrite } from "../layout/writeGate";
import type { Workbench } from "../refs/actions";
import { ForkDialog, WAITING } from "./ForkDialog";
import {
  DESCRIPTION_LINE,
  descriptionProblem,
  DESCRIPTION_LONG,
  NAME_CHARS,
  NAME_DASH,
  NAME_EMPTY,
  NAME_LONG,
  NAME_RESERVED,
  NOT_CONNECTED,
  NewRepositoryDialog,
  PublishDialog,
  REMOTE_INVALID,
  remoteTaken,
} from "./NewRepositoryDialog";

const oid = (c: string) => c.repeat(40);
const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

const branch = (name: string, up: { remote: string; branch: string } | null = null, head = false) => ({
  name,
  oid: oid("a"),
  upstream: up ? `${up.remote}/${up.branch}` : null,
  upstream_configured: up !== null,
  upstream_remote: up?.remote ?? null,
  upstream_branch: up?.branch ?? null,
  upstream_kind: up ? { Remote: { remote: up.remote, branch: up.branch } } : null,
  ahead: 0,
  behind: 0,
  is_head: head,
  worktree: null,
});

/** A repository with `origin` on GitHub (active) and `mirror` elsewhere, unless changed. */
function refsWith(over: Partial<Refs_Serialize> = {}): Refs_Serialize {
  return {
    head: { Branch: "main" },
    locals: [branch("main", { remote: "origin", branch: "main" }, true), branch("feat"), branch("side", { remote: "mirror", branch: "side" })],
    remotes: [
      { name: "origin/main", oid: oid("a") },
      { name: "mirror/side", oid: oid("a") },
    ],
    tags: [],
    stashes: [],
    remote_names: ["mirror", "origin"],
    active_remote: "origin",
    worktrees: [],
    remote_addresses: [
      { name: "mirror", address: "https://gitlab.com/o/r.git", separate_push: false, secret_held: false },
      { name: "origin", address: "git@github.com:octo/app.git", separate_push: false, secret_held: false },
    ],
    ...over,
  } as Refs_Serialize;
}

function benchOf(refs: Refs_Serialize | null) {
  return {
    repoId: 7,
    refs: () => refs,
    watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
    openDialog: vi.fn<Workbench["openDialog"]>(),
  } satisfies Workbench;
}

const actions = (entries: Entry[]) => entries.filter((e): e is Action => e !== "separator");
const labels = (entries: Entry[]) => actions(entries).map((a) => a.label);
const find = (entries: Entry[], label: string) => actions(entries).find((a) => a.label === label);
const calledCommands = () => Object.entries(commands).filter(([, c]) => c.mock.calls.length > 0).map(([n]) => n);

beforeEach(() => {
  resetBindings();
  notices.errors = [];
});
afterEach(() => cleanup());

describe("menus", () => {
  test("a GitHub remote's menu offers Open on GitHub and Fork on GitHub…; another remote's does not", () => {
    const bench = benchOf(refsWith());
    const origin = refMenuEntries(bench, { kind: "RemoteRepo", name: "origin" }, null);
    expect(labels(origin).slice(-2)).toEqual(["Open on GitHub", "Fork on GitHub…"]);
    const mirror = refMenuEntries(bench, { kind: "RemoteRepo", name: "mirror" }, null);
    expect(labels(mirror)).not.toContain("Open on GitHub");
    expect(labels(mirror)).not.toContain("Fork on GitHub…");
  });

  test("Fork on GitHub… is a write: disabled while one runs; it opens the fork dialog for that remote", () => {
    const bench = benchOf(refsWith());
    expect(find(refMenuEntries(bench, { kind: "RemoteRepo", name: "origin" }, "Wait"), "Fork on GitHub…")!.disabled).toBe("Wait");
    // Opening a page is not a write.
    expect(find(refMenuEntries(bench, { kind: "RemoteRepo", name: "origin" }, "Wait"), "Open on GitHub")!.disabled).toBeNull();
    find(refMenuEntries(bench, { kind: "RemoteRepo", name: "origin" }, null), "Fork on GitHub…")!.run();
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "ForkGithub", remote: "origin" });
  });

  test("Open on GitHub on a remote, a remote branch, a local branch with an upstream there and a commit, each with what it opens", async () => {
    const bench = benchOf(refsWith());
    find(refMenuEntries(bench, { kind: "RemoteRepo", name: "origin" }, null), "Open on GitHub")!.run();
    find(refMenuEntries(bench, { kind: "Remote", name: "origin/main", oid: oid("a") }, null), "Open on GitHub")!.run();
    find(refMenuEntries(bench, { kind: "Local", name: "main", oid: oid("a"), isHead: true }, null), "Open on GitHub")!.run();
    find(commitMenuEntries(bench, { oid: oid("c"), summary: "s", isMerge: false }, null), "Open on GitHub")!.run();
    await settle();
    expect(commands.githubOpen.mock.calls).toEqual([
      [7, { Repo: { remote: "origin" } }],
      [7, { Branch: { remote: "origin", name: "main" } }],
      [7, { Branch: { remote: "origin", name: "main" } }],
      [7, { Commit: { oid: oid("c") } }],
    ]);
    expect(notices.errors).toEqual([]);
  });

  test("no Open on GitHub without a GitHub remote: a branch with no upstream, one whose upstream is elsewhere, another remote's branch, a commit when the active remote is not on GitHub", () => {
    const bench = benchOf(refsWith());
    expect(labels(refMenuEntries(bench, { kind: "Local", name: "feat", oid: oid("a"), isHead: false }, null))).not.toContain("Open on GitHub");
    expect(labels(refMenuEntries(bench, { kind: "Local", name: "side", oid: oid("a"), isHead: false }, null))).not.toContain("Open on GitHub");
    expect(labels(refMenuEntries(bench, { kind: "Remote", name: "mirror/side", oid: oid("a") }, null))).not.toContain("Open on GitHub");
    const elsewhere = benchOf(refsWith({ active_remote: "mirror" }));
    expect(labels(commitMenuEntries(elsewhere, { oid: oid("c"), summary: "s", isMerge: false }, null))).not.toContain("Open on GitHub");
    const none = benchOf(refsWith({ remote_names: [], remote_addresses: [], active_remote: null }));
    expect(labels(commitMenuEntries(none, { oid: oid("c"), summary: "s", isMerge: false }, null))).not.toContain("Open on GitHub");
  });

  test("a local branch opens the upstream push and pull follow, as the core validated it", async () => {
    // `topic` follows `trunk` on `fork`, a GitHub remote that is not the active one;
    // `stale` has settings naming `origin` that the core did not accept as an upstream.
    const refs = refsWith({
      locals: [
        { ...branch("topic"), upstream_configured: true, upstream_remote: "fork", upstream_branch: "trunk", upstream_kind: { Remote: { remote: "fork", branch: "trunk" } } },
        { ...branch("stale"), upstream_configured: true, upstream_remote: "origin", upstream_branch: "stale", upstream_kind: null },
      ],
      remote_names: ["fork", "mirror", "origin"],
      remote_addresses: [
        { name: "fork", address: "https://github.com/me/app.git", separate_push: false, holds_secret: false },
        { name: "mirror", address: "https://gitlab.com/o/r.git", separate_push: false, holds_secret: false },
        { name: "origin", address: "git@github.com:octo/app.git", separate_push: false, holds_secret: false },
      ],
    } as Partial<Refs_Serialize>);
    const bench = benchOf(refs);
    expect(labels(refMenuEntries(bench, { kind: "Local", name: "stale", oid: oid("a"), isHead: false }, null))).not.toContain("Open on GitHub");
    find(refMenuEntries(bench, { kind: "Local", name: "topic", oid: oid("a"), isHead: false }, null), "Open on GitHub")!.run();
    await settle();
    expect(commands.githubOpen.mock.calls).toEqual([[7, { Branch: { remote: "fork", name: "trunk" } }]]);
  });

  test("a refusal to open is a notice", async () => {
    commands.githubOpen.mockRejectedValue({ kind: "Internal", message: "This cannot be opened on GitHub.", detail: null });
    find(refMenuEntries(benchOf(refsWith()), { kind: "RemoteRepo", name: "origin" }, null), "Open on GitHub")!.run();
    await settle();
    expect(notices.errors.map((e) => e.message)).toEqual(["This cannot be opened on GitHub."]);
  });

  test("Publish to GitHub… is in the palette and opens the publish dialog", () => {
    const bench = benchOf(refsWith());
    const ws = {
      bench,
      name: "app",
      status: () => null,
      selected: () => null,
      graph: () => null,
      showFileDiff: () => {},
      focusCommitBox: () => {},
      toggleAmend: () => {},
      focusCommitSearch: () => {},
      backToWorkingChanges: () => {},
      cancelRunning: () => {},
    } as WorkspaceContext;
    const publish = paletteActions(null, ws).find((e) => e.label === "Publish to GitHub…") as Action;
    expect(publish.id).toBe("github.publish");
    expect(publish.disabled).toBeNull();
    publish.run();
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "PublishGithub" });
  });

  test("building every menu and the palette calls nothing in the core", () => {
    const bench = benchOf(refsWith());
    const targets = [
      { kind: "RemoteRepo", name: "origin" },
      { kind: "Remote", name: "origin/main", oid: oid("a") },
      { kind: "Local", name: "main", oid: oid("a"), isHead: true },
      { kind: "Local", name: "feat", oid: oid("a"), isHead: false },
    ] as const;
    for (const t of targets) refMenuEntries(bench, t, null);
    commitMenuEntries(bench, { oid: oid("c"), summary: "s", isMerge: false }, null);
    paletteActions(null, { bench, name: "app", status: () => null, selected: () => null, graph: () => null } as unknown as WorkspaceContext);
    expect(calledCommands()).toEqual([]);
  });
});

const connected = { set_up: true, connected: true, login: "octo", key_fingerprint: null, notice: null, can_list: true };
const signedOut = { set_up: true, connected: false, login: null, key_fingerprint: null, notice: null, can_list: false };

const radio = (name: string) => screen.getByRole("radio", { name }) as HTMLInputElement;
const box = (name: string) => screen.getByRole("textbox", { name }) as HTMLInputElement;
const owner = () => screen.getByRole("combobox", { name: "Owner" }) as HTMLSelectElement;

describe("New repository", () => {
  async function open(status: unknown = connected, owners = ["octo", "acme"]) {
    commands.githubStatus.mockResolvedValue(status);
    commands.githubOwners.mockResolvedValue(owners);
    const props = { onClose: vi.fn(), onLocal: vi.fn(), onCreated: vi.fn() };
    render(<NewRepositoryDialog {...props} />);
    await settle();
    return props;
  }

  test("two choices, Local only and On GitHub; the status and the owners are asked once, when it opens", async () => {
    await open();
    expect(screen.getByRole("dialog", { name: "New repository" })).toBeTruthy();
    expect(radio("Local only").checked).toBe(true);
    expect(radio("On GitHub").disabled).toBe(false);
    expect(commands.githubStatus).toHaveBeenCalledTimes(1);
    expect(commands.githubOwners).toHaveBeenCalledTimes(1);
    expect(commands.githubOwners).toHaveBeenCalledWith(null);
    fireEvent.click(radio("On GitHub"));
    fireEvent.click(radio("Local only"));
    expect(commands.githubStatus).toHaveBeenCalledTimes(1);
    expect(commands.githubOwners).toHaveBeenCalledTimes(1);
  });

  test("Local only is today's flow: the dialog closes and the core's folder dialog runs", async () => {
    const { onLocal, onClose } = await open();
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onLocal).toHaveBeenCalledTimes(1);
    expect(commands.githubCreate).not.toHaveBeenCalled();
  });

  test("not connected: On GitHub is disabled with Connect…, which opens the Connect dialog; once connected the form is offered without reopening", async () => {
    commands.githubConnectStart.mockResolvedValue(1);
    commands.githubConnectStatus.mockResolvedValue("Starting");
    await open(signedOut, []);
    expect(radio("On GitHub").disabled).toBe(true);
    expect(screen.getByText(NOT_CONNECTED)).toBeTruthy();
    commands.githubStatus.mockResolvedValue(connected);
    commands.githubOwners.mockResolvedValue(["octo"]);
    commands.githubConnectStatus.mockResolvedValue("Connected");
    fireEvent.click(screen.getByRole("button", { name: "Connect…" }));
    await settle();
    expect(commands.githubConnectStart).toHaveBeenCalledTimes(1);
    await settle();
    expect(screen.queryByRole("dialog", { name: "Connect to GitHub" })).toBeNull();
    expect(radio("On GitHub").disabled).toBe(false);
    expect(screen.queryByText(NOT_CONNECTED)).toBeNull();
  });

  test("On GitHub: the folder from the core's own dialog, the name prefilled from its last part (again for another folder, not once edited), the owners with the account first, Private ticked", async () => {
    await open();
    fireEvent.click(radio("On GitHub"));
    expect(screen.getByTestId("github-folder").textContent).toBe("No folder chosen");
    expect([...owner().options].map((o) => o.value)).toEqual(["octo", "acme"]);
    expect(owner().value).toBe("octo");
    expect((screen.getByRole("checkbox", { name: "Private" }) as HTMLInputElement).checked).toBe(true);
    expect((screen.getByRole("button", { name: "Create" }) as HTMLButtonElement).disabled).toBe(true);

    commands.githubPickFolder.mockResolvedValue("/work/new-app");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    expect(screen.getByTestId("github-folder").textContent).toBe("/work/new-app");
    expect(box("Name").value).toBe("new-app");
    commands.githubPickFolder.mockResolvedValue("/work/other");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    expect(box("Name").value).toBe("other");
    fireEvent.change(box("Name"), { target: { value: "mine" } });
    commands.githubPickFolder.mockResolvedValue("/work/third");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    expect(box("Name").value).toBe("mine");
    // Cancelled: the folder chosen stays.
    commands.githubPickFolder.mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    expect(screen.getByTestId("github-folder").textContent).toBe("/work/third");
  });

  test("a folder name with a control character is shown as one line", async () => {
    await open();
    fireEvent.click(radio("On GitHub"));
    commands.githubPickFolder.mockResolvedValue("/work/a\u202eb");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    expect(box("Name").value).not.toContain("\u202e");
    expect(screen.getByTestId("github-folder").textContent).not.toContain("\u202e");
  });

  test("each check of the name and the description has its sentence under the field, and Create waits for them", async () => {
    await open();
    fireEvent.click(radio("On GitHub"));
    commands.githubPickFolder.mockResolvedValue("/work/app");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    const create = screen.getByRole("button", { name: "Create" }) as HTMLButtonElement;
    expect(create.disabled).toBe(false);
    const cases: [string, string][] = [
      ["", NAME_EMPTY],
      ["my app", NAME_CHARS],
      ["a".repeat(101), NAME_LONG],
      [".", NAME_RESERVED],
      ["..", NAME_RESERVED],
      [".git", NAME_RESERVED],
      ["-x", NAME_DASH],
    ];
    for (const [name, sentence] of cases) {
      fireEvent.change(box("Name"), { target: { value: name } });
      expect(screen.getByText(sentence)).toBeTruthy();
      expect(create.disabled).toBe(true);
    }
    fireEvent.change(box("Name"), { target: { value: "a".repeat(100) } });
    expect(create.disabled).toBe(false);
    fireEvent.change(box("Description"), { target: { value: "é".repeat(351) } });
    expect(screen.getByText(DESCRIPTION_LONG)).toBeTruthy();
    expect(create.disabled).toBe(true);
    fireEvent.change(box("Description"), { target: { value: "é".repeat(350) } });
    expect(create.disabled).toBe(false);
    fireEvent.change(box("Description"), { target: { value: "tab\there" } });
    expect(screen.getByText(DESCRIPTION_LINE)).toBeTruthy();
    fireEvent.change(box("Description"), { target: { value: "turn\u202eover" } });
    expect(screen.getByText(DESCRIPTION_LINE)).toBeTruthy();
    expect(create.disabled).toBe(true);
    // The Unicode line and paragraph separators break a line too (B195).
    for (const separator of ["\u2028", "\u2029"]) {
      fireEvent.change(box("Description"), { target: { value: `one${separator}two` } });
      expect(screen.getByText(DESCRIPTION_LINE)).toBeTruthy();
      expect(create.disabled).toBe(true);
    }
    expect(descriptionProblem("one line, plain")).toBeNull();
    expect(commands.githubCreate).not.toHaveBeenCalled();
  });

  test("Create calls the core once with the form; a refusal is shown as the app's sentence with every field kept", async () => {
    const { onClose, onCreated } = await open();
    fireEvent.click(radio("On GitHub"));
    commands.githubPickFolder.mockResolvedValue("/work/app");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    fireEvent.change(owner(), { target: { value: "acme" } });
    fireEvent.change(box("Description"), { target: { value: "A tool" } });
    fireEvent.click(screen.getByRole("checkbox", { name: "Private" }));
    commands.githubCreate.mockRejectedValue({ kind: "GithubNameTaken", message: "acme already has a repository named app.", detail: null });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await settle();
    expect(commands.githubCreate).toHaveBeenCalledTimes(1);
    const [input, opId] = commands.githubCreate.mock.calls[0];
    expect(input).toEqual({ folder: "/work/app", owner: "acme", name: "app", description: "A tool", private: false });
    expect(typeof opId).toBe("string");
    expect(screen.getByRole("alert").textContent).toBe("acme already has a repository named app.");
    expect(owner().value).toBe("acme");
    expect(box("Name").value).toBe("app");
    expect(box("Description").value).toBe("A tool");
    expect((screen.getByRole("checkbox", { name: "Private" }) as HTMLInputElement).checked).toBe(false);
    expect(onClose).not.toHaveBeenCalled();
    expect(onCreated).not.toHaveBeenCalled();
    expect(notices.errors).toEqual([]);
  });

  test("while it runs, Cancel stops it by its operation id", async () => {
    await open();
    fireEvent.click(radio("On GitHub"));
    commands.githubPickFolder.mockResolvedValue("/work/app");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    let refuse!: (e: unknown) => void;
    commands.githubCreate.mockReturnValue(new Promise((_, reject) => (refuse = reject)));
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await settle();
    expect(screen.getByRole("status").textContent).toBe("Creating the repository on GitHub…");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await settle();
    expect(commands.opCancel).toHaveBeenCalledWith(commands.githubCreate.mock.calls[0][1]);
    await act(async () => refuse({ kind: "Cancelled", message: "Cancelled. Nothing was created on GitHub.", detail: null }));
    await settle();
    expect(screen.getByRole("alert").textContent).toBe("Cancelled. Nothing was created on GitHub.");
  });

  test("made: the session is read again and the dialog closes; what exists after a failure is a notice", async () => {
    const { onClose, onCreated } = await open();
    fireEvent.click(radio("On GitHub"));
    commands.githubPickFolder.mockResolvedValue("/work/app");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await settle();
    const notice = "GitHub did not accept that. The local repository was created and opened, without a remote.";
    commands.githubCreate.mockResolvedValue({ repo: { id: 3, name: "app", path: "/work/app", head: { Unborn: "main" } }, owner: "octo", name: "app", on_github: false, remote: null, pushed: false, notice });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await settle();
    expect(onCreated).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(notices.errors.map((e) => e.message)).toEqual([notice]);
  });
});

describe("Publish to GitHub", () => {
  async function open(refs: Refs_Serialize, owners = ["octo"]) {
    commands.githubStatus.mockResolvedValue(connected);
    commands.githubOwners.mockResolvedValue(owners);
    const onClose = vi.fn();
    const bench = benchOf(refs);
    render(<PublishDialog bench={bench} name="my-app" onClose={onClose} />);
    await settle();
    return { onClose, bench };
  }

  test("the same form without the folder, the name prefilled; no remote name while origin is free; Publish adds origin", async () => {
    const { onClose } = await open(refsWith({ remote_names: [], remote_addresses: [], active_remote: null }));
    expect(screen.getByRole("dialog", { name: "Publish to GitHub" })).toBeTruthy();
    expect(screen.queryByTestId("github-folder")).toBeNull();
    expect(box("Name").value).toBe("my-app");
    expect(screen.queryByRole("textbox", { name: "Remote name" })).toBeNull();
    commands.githubCreate.mockResolvedValue({ repo: null, owner: "octo", name: "my-app", on_github: true, remote: "origin", pushed: true, notice: null });
    fireEvent.click(screen.getByRole("button", { name: "Publish" }));
    await settle();
    expect(commands.githubCreate).toHaveBeenCalledTimes(1);
    expect(commands.githubCreate.mock.calls[0][0]).toEqual({ publish: { id: 7, remote: "origin" }, owner: "octo", name: "my-app", description: "", private: true });
    expect(onClose).toHaveBeenCalled();
    expect(runningWrite(7)).toBeNull();
  });

  test("origin taken: a remote name, prefilled with the login, refused while taken or not a remote name, with no call while typing", async () => {
    await open(refsWith({ remote_names: ["Origin", "octo2"] }));
    const field = box("Remote name");
    expect(field.value).toBe("octo");
    const publish = screen.getByRole("button", { name: "Publish" }) as HTMLButtonElement;
    expect(publish.disabled).toBe(false);
    fireEvent.change(field, { target: { value: "OCTO2" } });
    expect(screen.getByText(remoteTaken("octo2"))).toBeTruthy();
    expect(publish.disabled).toBe(true);
    for (const bad of ["-x", ".x", "a..b", "x.lock", "a b", "HEAD"]) {
      fireEvent.change(field, { target: { value: bad } });
      expect(screen.getByText(REMOTE_INVALID)).toBeTruthy();
      expect(publish.disabled).toBe(true);
    }
    fireEvent.change(field, { target: { value: "github" } });
    expect(publish.disabled).toBe(false);
    expect(calledCommands().sort()).toEqual(["githubOwners", "githubStatus"]);
    commands.githubCreate.mockResolvedValue({ repo: null, owner: "octo", name: "my-app", on_github: true, remote: "github", pushed: false, notice: "octo/my-app was created on GitHub, but the push failed. Push again from the toolbar." });
    fireEvent.click(publish);
    await settle();
    expect(commands.githubCreate.mock.calls[0][0].publish).toEqual({ id: 7, remote: "github" });
    expect(notices.errors.map((e) => e.message)).toEqual(["octo/my-app was created on GitHub, but the push failed. Push again from the toolbar."]);
  });

  test("the sentence that the branch could not be set to follow names it on one line (B307)", async () => {
    await open(refsWith({ remote_names: [], remote_addresses: [], active_remote: null }));
    const notice = "octo/my-app was created on GitHub and added as the remote origin, but ma\nin\u202E could not be set to follow it, so nothing was pushed. Set its upstream from the branch's menu, then push.";
    commands.githubCreate.mockResolvedValue({ repo: null, owner: "octo", name: "my-app", on_github: true, remote: "origin", pushed: false, notice });
    fireEvent.click(screen.getByRole("button", { name: "Publish" }));
    await settle();
    expect(notices.errors.map((e) => e.message)).toEqual([
      "octo/my-app was created on GitHub and added as the remote origin, but ma[U+000A]in[U+202E] could not be set to follow it, so nothing was pushed. Set its upstream from the branch's menu, then push.",
    ]);
  });

  test("a refusal is the app's sentence in the dialog, the fields kept", async () => {
    const { onClose } = await open(refsWith({ remote_names: [], remote_addresses: [] }));
    fireEvent.change(box("Description"), { target: { value: "Kept" } });
    commands.githubCreate.mockRejectedValue({ kind: "GithubRateLimited", message: "GitHub's request limit is reached. Try again later.", detail: null });
    fireEvent.click(screen.getByRole("button", { name: "Publish" }));
    await settle();
    expect(screen.getByRole("alert").textContent).toBe("GitHub's request limit is reached. Try again later.");
    expect(box("Description").value).toBe("Kept");
    expect(onClose).not.toHaveBeenCalled();
    expect(notices.errors).toEqual([]);
  });
});

describe("Fork on GitHub", () => {
  async function open(refs = refsWith()) {
    commands.githubStatus.mockResolvedValue(connected);
    const onClose = vi.fn();
    render(<ForkDialog bench={benchOf(refs)} remote="origin" onClose={onClose} />);
    await settle();
    return { onClose };
  }

  test("the remote name is the login, editable; refused when taken; Fork forks that remote under that name", async () => {
    const { onClose } = await open(refsWith({ remote_names: ["origin", "Mine"] }));
    expect(screen.getByRole("dialog", { name: "Fork on GitHub" })).toBeTruthy();
    const field = box("Remote name");
    expect(field.value).toBe("octo");
    fireEvent.change(field, { target: { value: "mine" } });
    expect(screen.getByText(remoteTaken("Mine"))).toBeTruthy();
    expect((screen.getByRole("button", { name: "Fork" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(field, { target: { value: "fork" } });
    commands.githubFork.mockResolvedValue({ owner: "octo", name: "app", remote: "fork" });
    fireEvent.click(screen.getByRole("button", { name: "Fork" }));
    await settle();
    expect(commands.githubFork).toHaveBeenCalledTimes(1);
    expect(commands.githubFork.mock.calls[0].slice(0, 3)).toEqual([7, "origin", "fork"]);
    expect(onClose).toHaveBeenCalled();
    // The fork added is fetched straight away, by the name the core added it under.
    expect(commands.fetchAddedRemote).toHaveBeenCalledTimes(1);
    expect(commands.fetchAddedRemote.mock.calls[0].slice(0, 2)).toEqual([7, "fork"]);
  });

  test("while GitHub makes the fork: the wait with Cancel, which stops it by the operation id; then the still-being-made sentence", async () => {
    await open();
    let refuse!: (e: unknown) => void;
    commands.githubFork.mockReturnValue(new Promise((_, reject) => (refuse = reject)));
    fireEvent.click(screen.getByRole("button", { name: "Fork" }));
    await settle();
    expect(within(screen.getByRole("dialog")).getByRole("status").textContent).toBe(WAITING);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await settle();
    expect(commands.opCancel).toHaveBeenCalledWith(commands.githubFork.mock.calls[0][3]);
    const still = 'The fork is still being made. Add it from "Add a remote" in a minute.';
    await act(async () => refuse({ kind: "Io", message: still, detail: null }));
    await settle();
    expect(screen.getByRole("alert").textContent).toBe(still);
    expect(box("Remote name").value).toBe("octo");
    expect(notices.errors).toEqual([]);
    expect(commands.fetchAddedRemote).not.toHaveBeenCalled();
  });
});
