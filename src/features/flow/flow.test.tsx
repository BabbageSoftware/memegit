/**
 * Git flow in the interface: what is derived from the references' `flow`, the toolbar's
 * `Git flow` menu, the set up (and settings) dialog and the start dialog.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Flow, Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
// The notices a write's failure becomes, unless the dialog takes it.
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import { useProvideWorkspace, type WorkspaceContext } from "../actions/context";
import { SettingsDialog } from "../settings/SettingsDialog";
import { runWrite } from "../layout/writeGate";
import { Menu } from "../menu/Menu";
import type { Workbench } from "../refs/actions";
import { Toolbar } from "../remotes/Toolbar";
import { resetStepsForTests } from "../steps/store";
import { flowBranches, flowOf, kindOf, ready, startRefusal } from "./flow";
import { FlowSetupDialog } from "./FlowSetupDialog";
import { flowMenuEntries } from "./flowActions";
import { FlowStartDialog } from "./FlowStartDialog";

const oid = (c: string) => c.repeat(40);
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

const local = (name: string, over: Partial<Refs_Serialize["locals"][number]> = {}) => ({
  name,
  oid: oid("a"),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: false,
  worktree: null,
  ...over,
});

/** A repository on main, with origin and no git flow settings. */
const PLAIN: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [local("main", { is_head: true })],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [{ name: "1.3.0", oid: oid("c") }],
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};

const FLOW: Flow = {
  production: "main",
  development: "develop",
  feature: "feature/",
  release: "release/",
  hotfix: "hotfix/",
  version_tag: "",
  state: "Ready",
};

/** Set up: main, develop, a feature and nothing open of the others. */
const READY: Refs_Serialize = {
  ...PLAIN,
  locals: [local("develop", { oid: oid("b") }), local("feature/login", { oid: oid("d") }), local("main", { is_head: true })],
  flow: FLOW,
};

let refsNow: Refs_Serialize = PLAIN;
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

let release = () => {};
async function hold(label = "Pushing perseus") {
  const held = new Promise<void>((r) => (release = r));
  runWrite(1, label, () => held);
  await settle();
}

beforeEach(() => {
  resetBindings();
  vi.clearAllMocks();
  commands.fetchStatus.mockResolvedValue({ failing: false, last_fetched_ms: null });
  refsNow = PLAIN;
});
afterEach(async () => {
  cleanup();
  release();
  await settle();
  resetStepsForTests();
});

describe("flow.ts", () => {
  it("names the kind of a branch only when git flow is ready", () => {
    expect(flowOf(PLAIN)).toBeNull();
    expect(flowOf(null)).toBeNull();
    expect(flowOf(READY)).toBe(FLOW);
    expect(ready(FLOW)).toBe(true);
    expect(ready(null)).toBe(false);
    expect(ready({ ...FLOW, state: "Incomplete" })).toBe(false);
    expect(ready({ ...FLOW, state: { MissingBranch: "develop" } })).toBe(false);

    expect(kindOf(FLOW, "feature/login")).toEqual({ kind: "Feature", name: "login" });
    expect(kindOf(FLOW, "release/1.4.0")).toEqual({ kind: "Release", name: "1.4.0" });
    expect(kindOf(FLOW, "hotfix/1.4.1")).toEqual({ kind: "Hotfix", name: "1.4.1" });
    // Nothing after the prefix, another branch, or git flow not ready: no kind.
    expect(kindOf(FLOW, "feature/")).toBeNull();
    expect(kindOf(FLOW, "develop")).toBeNull();
    expect(kindOf(FLOW, "features/x")).toBeNull();
    expect(kindOf(null, "feature/login")).toBeNull();
    expect(kindOf({ ...FLOW, state: { MissingBranch: "develop" } }, "feature/login")).toBeNull();
    expect(kindOf({ ...FLOW, state: "Incomplete" }, "feature/login")).toBeNull();
    // The production and development branches are never a kind, whatever the prefixes.
    const under: Flow = { ...FLOW, production: "release/prod", development: "feature/next" };
    expect(kindOf(under, "release/prod")).toBeNull();
    expect(kindOf(under, "feature/next")).toBeNull();
    expect(kindOf(under, "release/1.4.0")).toEqual({ kind: "Release", name: "1.4.0" });
  });

  it("lists the feature, release and hotfix branches", () => {
    const refs: Refs_Serialize = {
      ...READY,
      locals: [local("develop"), local("feature/a"), local("feature/b"), local("hotfix/1.3.1"), local("main"), local("release/1.4.0"), local("topic")],
    };
    expect(flowBranches(refs)).toEqual([
      { branch: "feature/a", kind: "Feature", name: "a" },
      { branch: "feature/b", kind: "Feature", name: "b" },
      { branch: "hotfix/1.3.1", kind: "Hotfix", name: "1.3.1" },
      { branch: "release/1.4.0", kind: "Release", name: "1.4.0" },
    ]);
    expect(flowBranches({ ...refs, flow: { ...FLOW, state: "Incomplete" } })).toEqual([]);
    expect(flowBranches(null)).toEqual([]);
  });
});

describe("the Git flow menu", () => {
  function openMenu(refs: Refs_Serialize) {
    refsNow = refs;
    render(<Toolbar bench={bench} refs={refs} name="perseus" head={refs.head} />);
    const button = screen.getByRole("button", { name: "Git flow" });
    expect(button.getAttribute("aria-haspopup")).toBe("menu");
    fireEvent.click(button);
    return { button, menu: screen.getByRole("menu", { name: "Git flow" }) };
  }
  const entries = (menu: HTMLElement) => within(menu).getAllByRole("menuitem") as HTMLButtonElement[];
  const labels = (menu: HTMLElement) => entries(menu).map((b) => b.textContent);

  it("offers only Set up git flow… when nothing is set", () => {
    const { menu } = openMenu(PLAIN);
    expect(labels(menu)).toEqual(["Set up git flow…"]);
    fireEvent.click(entries(menu)[0]);
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "FlowSetup" });
    cleanup();

    // Settings that will not do read as not set up.
    expect(labels(openMenu({ ...READY, flow: { ...FLOW, state: "Incomplete" } }).menu)).toEqual(["Set up git flow…"]);
    cleanup();

    // No commit yet: the entry says why it waits.
    const unborn = openMenu({ ...PLAIN, head: { Unborn: "main" }, locals: [] }).menu;
    const [setUp] = entries(unborn);
    expect([setUp.textContent, setUp.disabled, setUp.title]).toEqual(["Set up git flow…", true, "Make a first commit before setting up git flow."]);
  });

  it("says which branch is missing and keeps the settings", () => {
    const { menu } = openMenu({ ...PLAIN, flow: { ...FLOW, state: { MissingBranch: "develop" } } });
    expect(labels(menu)).toEqual(["Git flow names a branch that does not exist: develop", "Git flow settings…"]);
    const [missing, settings] = entries(menu);
    expect(missing.disabled).toBe(true);
    expect(settings.disabled).toBe(false);
    fireEvent.click(settings);
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "FlowSetup" });
  });

  it("offers the three starts and the settings when ready", () => {
    const { menu, button } = openMenu(READY);
    expect(labels(menu)).toEqual(["Start a feature…", "Start a release…", "Start a hotfix…", "Git flow settings…"]);
    expect(within(menu).getAllByRole("separator")).toHaveLength(1);
    expect(entries(menu).every((b) => !b.disabled)).toBe(true);
    fireEvent.click(entries(menu)[1]);
    expect(bench.openDialog).toHaveBeenCalledWith({ kind: "FlowStart", flow: "Release" });
    // It closes on select, and the button has the focus again.
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(button);

    // Escape closes it too, focus back on the button.
    fireEvent.click(button);
    fireEvent.keyDown(screen.getByRole("menu", { name: "Git flow" }), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(button);
  });

  it("gives each entry the preview of the write its dialog runs", () => {
    refsNow = PLAIN;
    const keys = () => flowMenuEntries(bench, null).flatMap((e) => (e === "separator" ? [] : [[e.id, e.preview]]));
    expect(keys()).toEqual([["flow.setup", "FlowConfig"]]);
    refsNow = { ...READY, head: { Branch: "feature/login" } };
    expect(keys()).toEqual([
      ["flow.start.feature", "BranchCreateSwitchNoTrack"],
      ["flow.start.release", "BranchCreateSwitchNoTrack"],
      ["flow.start.hotfix", "BranchCreateSwitchNoTrack"],
      // A finish is several writes: each shows as its own step.
      ["flow.finish", null],
      ["flow.setup", "FlowConfig"],
    ]);
  });

  it("waits while a write runs", async () => {
    const { menu, button } = openMenu(READY);
    await hold();
    expect(entries(menu).map((b) => [b.textContent, b.disabled, b.title])).toEqual(
      ["Start a feature…", "Start a release…", "Start a hotfix…", "Git flow settings…"].map((l) => [l, true, "Wait for “Pushing perseus” to finish"]),
    );
    expect([button.hasAttribute("disabled"), button.title]).toEqual([true, "Wait for “Pushing perseus” to finish"]);
  });

  it("closes on a second press of its button, and stays closed", () => {
    const { button } = openMenu(READY);
    expect(button.getAttribute("aria-expanded")).toBe("true");
    // A press on the button is a pointerdown, then a click.
    fireEvent.pointerDown(button);
    fireEvent.click(button);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(button.getAttribute("aria-expanded")).toBe("false");
    // A third press opens it again.
    fireEvent.pointerDown(button);
    fireEvent.click(button);
    expect(screen.getByRole("menu", { name: "Git flow" })).toBeTruthy();
  });

  it("is a press outside for any other menu", () => {
    const onClose = vi.fn();
    render(<Toolbar bench={bench} refs={READY} name="perseus" head={READY.head} />);
    render(<Menu label="Other" x={0} y={0} items={[{ label: "Something", onSelect: () => {} }]} onClose={onClose} />);
    fireEvent.pointerDown(screen.getByRole("button", { name: "Git flow" }));
    expect(onClose).toHaveBeenCalledOnce();
  });
});

describe("Set up git flow", () => {
  const onClose = vi.fn();
  function open(refs: Refs_Serialize) {
    refsNow = refs;
    render(<FlowSetupDialog bench={bench} onClose={onClose} />);
    return screen.getByRole("dialog");
  }
  const production = () => screen.getByRole("combobox", { name: "Production branch" }) as HTMLSelectElement;
  const text = (name: string) => screen.getByRole("textbox", { name }) as HTMLInputElement;
  const values = () => [production().value, ...["Development branch", "Feature", "Release", "Hotfix", "Version tag"].map((n) => text(n).value)];
  const submit = (name = "Set up git flow") => fireEvent.click(screen.getByRole("button", { name }));
  const SETTINGS = { production: "main", development: "develop", feature: "feature/", release: "release/", hotfix: "hotfix/", version_tag: "" };

  it("starts from main, develop and the usual prefixes", () => {
    const dialog = open({ ...PLAIN, head: { Branch: "topic" }, locals: [local("main"), local("master"), local("topic", { is_head: true })] });
    expect(within(dialog).getByRole("heading").textContent).toBe("Set up git flow");
    expect(values()).toEqual(["main", "develop", "feature/", "release/", "hotfix/", ""]);
    // The production branch is chosen among the local branches.
    expect([...production().options].map((o) => o.value)).toEqual(["main", "master", "topic"]);
    expect(within(dialog).getByRole("group", { name: "Prefixes" })).toBeTruthy();
  });

  it("starts from master when there is no main, else the current branch", () => {
    open({ ...PLAIN, head: { Branch: "topic" }, locals: [local("master"), local("topic", { is_head: true })] });
    expect(production().value).toBe("master");
    cleanup();
    open({ ...PLAIN, head: { Branch: "topic" }, locals: [local("trunk"), local("topic", { is_head: true })] });
    expect(production().value).toBe("topic");
  });

  it("on a detached HEAD with no main or master, starts from the first local branch, and offers only local branches", () => {
    open({ ...PLAIN, head: { Detached: oid("a") }, locals: [local("trunk"), local("topic")] });
    expect(production().value).toBe("trunk");
    expect([...production().options].map((o) => o.value)).toEqual(["trunk", "topic"]);
    cleanup();

    // No local branch at all: nothing to choose, nothing to send.
    open({ ...PLAIN, head: { Detached: oid("a") }, locals: [] });
    expect(production().options).toHaveLength(0);
    expect((screen.getByRole("button", { name: "Set up git flow" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("starts from the repository's own settings", () => {
    open({
      ...PLAIN,
      locals: [local("dev"), local("main", { is_head: true }), local("prod")],
      flow: { production: "prod", development: "dev", feature: "f/", release: "r/", hotfix: "h/", version_tag: "v", state: "Ready" },
    });
    expect(values()).toEqual(["prod", "dev", "f/", "r/", "h/", "v"]);
  });

  it("says develop is created from main, or from origin/develop when the remote has it", () => {
    open(PLAIN);
    expect(screen.getByText("develop does not exist yet: it is created from main.")).toBeTruthy();
    // Another name: the note follows it.
    fireEvent.change(text("Development branch"), { target: { value: "next" } });
    expect(screen.getByText("next does not exist yet: it is created from main.")).toBeTruthy();
    cleanup();

    open({ ...PLAIN, remotes: [...PLAIN.remotes, { name: "origin/develop", oid: oid("b") }] });
    expect(screen.getByText("develop does not exist yet: it is created from origin/develop.")).toBeTruthy();
    cleanup();

    // develop exists: nothing to say.
    open(READY);
    expect(screen.queryByText(/does not exist yet/)).toBeNull();
  });

  it("the note on where develop is created from shows a remote's name on one line, with hidden characters as code points", () => {
    const remote = "or\u202Eig\nin";
    open({ ...PLAIN, active_remote: remote, remote_names: [remote], remotes: [...PLAIN.remotes, { name: `${remote}/develop`, oid: oid("b") }] });
    expect(screen.getByText(/does not exist yet/).textContent).toBe("develop does not exist yet: it is created from or[U+202E]ig[U+000A]in/develop.");
  });

  it("checks the settings, creates develop, then sets up", async () => {
    open(PLAIN);
    submit();
    await settle();
    await settle();
    expect(commands.flowSetupCheck).toHaveBeenCalledWith(1, SETTINGS);
    expect(commands.branchCreate).toHaveBeenCalledWith(1, "develop", "refs/heads/main", false, expect.any(String));
    expect(commands.flowSetup).toHaveBeenCalledWith(1, SETTINGS, expect.any(String));
    expect(commands.flowSetupCheck.mock.invocationCallOrder[0]).toBeLessThan(commands.branchCreate.mock.invocationCallOrder[0]);
    expect(commands.branchCreate.mock.invocationCallOrder[0]).toBeLessThan(commands.flowSetup.mock.invocationCallOrder[0]);
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("creates nothing when the check refuses the settings, and says why under the form", async () => {
    const refusal = "“-x/” cannot be the prefix of feature branches.";
    commands.flowSetupCheck.mockRejectedValue({ kind: "GitFailed", message: refusal, detail: null, log_entry: null });
    const dialog = open(PLAIN);
    fireEvent.change(text("Feature"), { target: { value: "-x/" } });
    submit();
    await settle();
    await settle();
    expect(commands.flowSetupCheck).toHaveBeenCalledWith(1, { ...SETTINGS, feature: "-x/" });
    expect(commands.branchCreate).not.toHaveBeenCalled();
    expect(commands.flowSetup).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toBe(refusal);
    expect(onClose).not.toHaveBeenCalled();
    expect(dialog.isConnected).toBe(true);
    expect(notices.notifyError).not.toHaveBeenCalled();
    // Changed, it can be sent again.
    fireEvent.change(text("Feature"), { target: { value: "feat/" } });
    expect(screen.queryByRole("alert")).toBeNull();
    expect((screen.getByRole("button", { name: "Set up git flow" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("shows the refusal of a production branch named under a prefix", async () => {
    const refusal = "The production branch cannot begin with the release prefix.";
    commands.flowSetup.mockRejectedValue({ kind: "GitFailed", message: refusal, detail: null, log_entry: null });
    open({ ...READY, locals: [...READY.locals, local("release/prod")] });
    fireEvent.change(production(), { target: { value: "release/prod" } });
    submit("Save");
    await settle();
    await settle();
    expect(commands.flowSetupCheck).not.toHaveBeenCalled();
    expect(commands.flowSetup).toHaveBeenCalledWith(1, { ...SETTINGS, production: "release/prod" }, expect.any(String));
    expect(screen.getByRole("alert").textContent).toBe(refusal);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("creates develop from the active remote's branch", async () => {
    open({ ...PLAIN, remotes: [...PLAIN.remotes, { name: "origin/develop", oid: oid("b") }] });
    submit();
    await settle();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledWith(1, "develop", "refs/remotes/origin/develop", false, expect.any(String));
    expect(commands.flowSetup).toHaveBeenCalledWith(1, SETTINGS, expect.any(String));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("does not set up when develop could not be created", async () => {
    commands.branchCreate.mockRejectedValue({ kind: "GitFailed", message: "Git could not create develop.", detail: null, log_entry: 4 });
    const dialog = open(PLAIN);
    submit();
    await settle();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledOnce();
    expect(commands.flowSetup).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(dialog.isConnected).toBe(true);
    // The button can be pressed again.
    expect((screen.getByRole("button", { name: "Set up git flow" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("shows the core's refusal under the form and stays open", async () => {
    const refusal = "“-x/” cannot be the prefix of feature branches.";
    commands.flowSetup.mockRejectedValue({ kind: "GitFailed", message: refusal, detail: null, log_entry: null });
    open(READY);
    fireEvent.change(text("Feature"), { target: { value: "-x/" } });
    submit("Save");
    await settle();
    await settle();
    expect(commands.branchCreate).not.toHaveBeenCalled();
    expect(commands.flowSetup).toHaveBeenCalledWith(1, { ...SETTINGS, feature: "-x/" }, expect.any(String));
    expect(screen.getByRole("alert").textContent).toBe(refusal);
    expect(onClose).not.toHaveBeenCalled();
    // A changed field: the refusal was of what was sent.
    fireEvent.change(text("Feature"), { target: { value: "feat/" } });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("starts no set up once cancelled while develop is being created", async () => {
    const create = deferred<null>();
    commands.branchCreate.mockReturnValue(create.promise);
    open(PLAIN);
    submit();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onClose).toHaveBeenCalledOnce();
    create.resolve(null);
    await settle();
    await settle();
    expect(commands.flowSetup).not.toHaveBeenCalled();
  });

  it("gives a refusal that comes after it closed to a notice", async () => {
    const setUp = deferred<null>();
    commands.flowSetup.mockReturnValue(setUp.promise);
    open(READY);
    submit("Save");
    await settle();
    expect(commands.flowSetup).toHaveBeenCalledOnce();
    // Withdrawn while the write runs.
    cleanup();
    const refusal = { kind: "GitFailed", message: "“-x/” cannot be the prefix of feature branches.", detail: null, log_entry: null };
    setUp.reject(refusal);
    await settle();
    await settle();
    expect(notices.notifyError).toHaveBeenCalledWith(expect.objectContaining({ message: refusal.message }));
  });

  it("refuses the same branch twice and an empty prefix before sending", () => {
    open({ ...PLAIN, locals: [local("develop"), local("main", { is_head: true })] });
    const button = screen.getByRole("button", { name: "Set up git flow" }) as HTMLButtonElement;
    expect(button.disabled).toBe(false);

    fireEvent.change(text("Development branch"), { target: { value: "main" } });
    expect(screen.getByRole("alert").textContent).toBe("The production and development branches must be two different branches.");
    expect(button.disabled).toBe(true);
    fireEvent.change(text("Development branch"), { target: { value: "develop" } });
    expect(screen.queryByRole("alert")).toBeNull();

    fireEvent.change(text("Release"), { target: { value: "" } });
    expect(screen.getByRole("alert").textContent).toBe("A prefix cannot be empty.");
    expect(button.disabled).toBe(true);
    // The version tag prefix may be empty.
    fireEvent.change(text("Release"), { target: { value: "release/" } });
    fireEvent.change(text("Version tag"), { target: { value: "" } });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(button.disabled).toBe(false);

    fireEvent.change(text("Hotfix"), { target: { value: "" } });
    fireEvent.submit(screen.getByRole("dialog"));
    expect(commands.flowSetup).not.toHaveBeenCalled();
    expect(commands.branchCreate).not.toHaveBeenCalled();
  });

  it("offers no branch, and fills no field with a name, that would not show as it is", () => {
    const odd = "evil\u202Eniam";
    // Not offered, and not the production branch even when it is the current one.
    open({ ...PLAIN, head: { Branch: odd }, locals: [local(odd, { is_head: true }), local("trunk")] });
    expect([...production().options].map((o) => o.value).filter((v) => v !== "")).toEqual(["trunk"]);
    expect(production().value).toBe("");
    expect(document.body.innerHTML).not.toContain("\u202E");
    cleanup();

    // Saved settings holding such names: those fields start empty, nothing said about them.
    open({
      ...PLAIN,
      locals: [local(odd), local("main", { is_head: true })],
      flow: { ...FLOW, production: odd, development: `dev\u202E`, feature: "f\u202E/", state: "Ready" },
    });
    expect(values()).toEqual(["", "", "", "release/", "hotfix/", ""]);
    expect([...production().options].map((o) => o.value)).toEqual(["", "main"]);
    expect(screen.queryByText(/does not exist yet/)).toBeNull();
    expect(document.body.innerHTML).not.toContain("\u202E");
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    // A name the person types is theirs.
    fireEvent.change(text("Development branch"), { target: { value: "develop\u202E" } });
    expect(text("Development branch").value).toBe("develop\u202E");
  });

  it("keeps a saved version tag prefix that would not show as it is, and says so, unless the person changes or clears the field", async () => {
    const KEPT = "A saved prefix that cannot be shown here is kept until you type a new one.";
    const tag = "v\u202E";
    open({ ...READY, flow: { ...FLOW, version_tag: tag } });
    expect(text("Version tag").value).toBe("");
    expect(document.body.innerHTML).not.toContain("\u202E");
    // Said under the field, and tied to it.
    const line = screen.getByText(KEPT);
    expect(document.getElementById(text("Version tag").getAttribute("aria-describedby")!)).toBe(line);
    submit("Save");
    await settle();
    await settle();
    expect(commands.flowSetup).toHaveBeenLastCalledWith(1, { ...SETTINGS, version_tag: tag }, expect.any(String));
    cleanup();

    // Clear it: the person's empty value wins, and the line goes.
    open({ ...READY, flow: { ...FLOW, version_tag: tag } });
    fireEvent.click(screen.getByRole("button", { name: "Clear it" }));
    expect(screen.queryByText(KEPT)).toBeNull();
    submit("Save");
    await settle();
    await settle();
    expect(commands.flowSetup).toHaveBeenLastCalledWith(1, SETTINGS, expect.any(String));
    cleanup();

    // Typed: the line goes; the typed prefix is sent.
    open({ ...READY, flow: { ...FLOW, version_tag: tag } });
    fireEvent.change(text("Version tag"), { target: { value: "v" } });
    expect(screen.queryByText(KEPT)).toBeNull();
    cleanup();

    // A saved prefix that shows, or none: no line.
    open({ ...READY, flow: { ...FLOW, version_tag: "v" } });
    expect(screen.queryByText(KEPT)).toBeNull();
    expect(screen.queryByRole("button", { name: "Clear it" })).toBeNull();
  });

  it("is Git flow settings with Save once set up", async () => {
    const dialog = open(READY);
    expect(within(dialog).getByRole("heading").textContent).toBe("Git flow settings");
    expect(screen.queryByRole("button", { name: "Set up git flow" })).toBeNull();
    submit("Save");
    await settle();
    await settle();
    expect(commands.flowSetup).toHaveBeenCalledWith(1, SETTINGS, expect.any(String));
    expect(onClose).toHaveBeenCalledOnce();
    cleanup();

    // Naming a branch that does not exist is set up too.
    const missing = open({ ...PLAIN, flow: { ...FLOW, state: { MissingBranch: "develop" } } });
    expect(within(missing).getByRole("heading").textContent).toBe("Git flow settings");
    expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
  });
});

describe("Start", () => {
  const onClose = vi.fn();
  function open(flow: "Feature" | "Release" | "Hotfix", refs: Refs_Serialize = READY) {
    refsNow = refs;
    render(<FlowStartDialog bench={bench} flow={flow} onClose={onClose} />);
    return screen.getByRole("dialog");
  }
  const field = (name: string) => screen.getByRole("textbox", { name }) as HTMLInputElement;

  it("creates and switches to release/1.4.0 from develop", async () => {
    const dialog = open("Release");
    expect(within(dialog).getByRole("heading").textContent).toBe("Start a release");
    fireEvent.change(field("Version"), { target: { value: "1.4.0" } });
    fireEvent.click(screen.getByRole("button", { name: "Start release" }));
    await settle();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledWith(1, "release/1.4.0", "refs/heads/develop", true, expect.any(String));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("starts a hotfix from main", async () => {
    const dialog = open("Hotfix");
    expect(within(dialog).getByRole("heading").textContent).toBe("Start a hotfix");
    fireEvent.change(field("Version"), { target: { value: "1.3.1" } });
    fireEvent.click(screen.getByRole("button", { name: "Start hotfix" }));
    await settle();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledWith(1, "hotfix/1.3.1", "refs/heads/main", true, expect.any(String));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("says what will be made as the name is typed", () => {
    const dialog = open("Feature");
    expect(within(dialog).getByRole("heading").textContent).toBe("Start a feature");
    expect(screen.getByRole("button", { name: "Start feature" })).toBeTruthy();
    expect(screen.queryByText(/, from /)).toBeNull();
    fireEvent.change(field("Name"), { target: { value: "login" } });
    expect(screen.getByText("feature/login, from develop")).toBeTruthy();
    cleanup();

    open("Release");
    fireEvent.change(field("Version"), { target: { value: "1.4.0" } });
    expect(screen.getByText("release/1.4.0, from develop")).toBeTruthy();
    cleanup();

    open("Hotfix");
    fireEvent.change(field("Version"), { target: { value: "1.3.1" } });
    expect(screen.getByText("hotfix/1.3.1, from main")).toBeTruthy();
  });

  it("refuses a branch or a tag that exists, and a second release or hotfix", async () => {
    open("Feature");
    const start = () => screen.getByRole("button", { name: /^Start / }) as HTMLButtonElement;
    fireEvent.change(field("Name"), { target: { value: "login" } });
    expect(screen.getByRole("alert").textContent).toBe("A branch named feature/login exists.");
    expect(start().disabled).toBe(true);
    cleanup();

    open("Release", { ...READY, flow: { ...FLOW, version_tag: "v" }, tags: [{ name: "v1.3.0", oid: oid("c") }] });
    fireEvent.change(field("Version"), { target: { value: "1.3.0" } });
    expect(screen.getByRole("alert").textContent).toBe("Tag v1.3.0 exists already.");
    expect(start().disabled).toBe(true);
    fireEvent.change(field("Version"), { target: { value: "1.4.0" } });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(start().disabled).toBe(false);
    cleanup();

    open("Release", { ...READY, locals: [...READY.locals, local("release/1.3.0")] });
    expect(screen.getByRole("alert").textContent).toBe("Finish release/1.3.0 first: git flow keeps one release open at a time.");
    fireEvent.change(field("Version"), { target: { value: "1.4.0" } });
    expect(start().disabled).toBe(true);
    cleanup();

    open("Hotfix", { ...READY, locals: [...READY.locals, local("hotfix/1.3.1")] });
    fireEvent.change(field("Version"), { target: { value: "1.3.2" } });
    expect(screen.getByRole("alert").textContent).toBe("Finish hotfix/1.3.1 first: git flow keeps one hotfix open at a time.");
    expect(start().disabled).toBe(true);
    fireEvent.submit(screen.getByRole("dialog"));
    expect(commands.branchCreate).not.toHaveBeenCalled();
    cleanup();

    // The core's own refusal of the name, under the field while it is unchanged.
    const refusal = "“bad..name” is not a valid branch name.";
    commands.branchCreate.mockRejectedValue({ kind: "GitFailed", message: refusal, detail: null, log_entry: null });
    open("Feature");
    fireEvent.change(field("Name"), { target: { value: "bad..name" } });
    fireEvent.click(start());
    await settle();
    await settle();
    expect(screen.getByRole("alert").textContent).toBe(refusal);
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.change(field("Name"), { target: { value: "good" } });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("gives a refusal of the name that comes after it closed to a notice", async () => {
    const create = deferred<null>();
    commands.branchCreate.mockReturnValue(create.promise);
    open("Feature");
    fireEvent.change(field("Name"), { target: { value: "bad..name" } });
    fireEvent.click(screen.getByRole("button", { name: "Start feature" }));
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledOnce();
    cleanup();
    const refusal = { kind: "GitFailed", message: "“feature/bad..name” is not a valid branch name.", detail: null, log_entry: null };
    create.reject(refusal);
    await settle();
    await settle();
    expect(notices.notifyError).toHaveBeenCalledWith(expect.objectContaining({ message: refusal.message }));
  });

  it("says when the base is behind its upstream, and still starts", async () => {
    const behind = (n: number): Refs_Serialize => ({
      ...READY,
      locals: READY.locals.map((b) => (b.name === "develop" ? { ...b, upstream: "origin/develop", upstream_configured: true, behind: n } : b)),
    });
    open("Feature", behind(2));
    const note = screen.getByText("develop is 2 commits behind origin/develop. Pull it first if this should start from the newest develop.");
    // The field is described by the note, and by the line of what will be made once typed.
    const describedBy = () => (field("Name").getAttribute("aria-describedby") ?? "").split(" ").filter(Boolean);
    expect(describedBy()).toEqual([note.id]);
    fireEvent.change(field("Name"), { target: { value: "login2" } });
    const line = screen.getByText("feature/login2, from develop");
    expect(describedBy()).toEqual([line.id, note.id]);
    cleanup();

    open("Release", behind(1));
    expect(screen.getByText("develop is 1 commit behind origin/develop. Pull it first if this should start from the newest develop.")).toBeTruthy();
    fireEvent.change(field("Version"), { target: { value: "1.4.0" } });
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Start release" }));
    await settle();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledWith(1, "release/1.4.0", "refs/heads/develop", true, expect.any(String));
    expect(onClose).toHaveBeenCalledOnce();
    cleanup();

    // A hotfix starts from main: develop's lag is not its concern.
    open("Hotfix", behind(2));
    expect(screen.queryByText(/behind/)).toBeNull();
  });
});

describe("the Git flow section of the settings", () => {
  /** Workbench `repoId` whose references reads the test makes with `read`. */
  function workbench(repoId: number, refs: Refs_Serialize) {
    let now = refs;
    const watchers = new Set<(r: Refs_Serialize) => boolean>();
    const bench: Workbench = {
      repoId,
      refs: () => now,
      watch: (still) => {
        watchers.add(still);
        return { signal: new AbortController().signal, stop: () => watchers.delete(still) };
      },
      openDialog: vi.fn(),
    };
    const read = async (r: Refs_Serialize) => {
      now = r;
      await act(async () => {
        for (const w of [...watchers]) w(r);
      });
    };
    return { bench, read, watchers };
  }
  const workspace = (bench: Workbench, name: string): WorkspaceContext => ({
    bench,
    name,
    status: () => null,
    selected: () => null,
    graph: () => null,
    showFileDiff: () => {},
    focusCommitBox: () => {},
    toggleAmend: () => {},
    focusCommitSearch: () => {},
    backToWorkingChanges: () => {},
    cancelRunning: () => {},
  });
  function Active({ ctx }: { ctx: WorkspaceContext | null }) {
    useProvideWorkspace(ctx);
    return null;
  }
  const onClose = vi.fn();
  function open(ctx: WorkspaceContext | null) {
    return render(
      <>
        <Active ctx={ctx} />
        <SettingsDialog onClose={onClose} />
      </>,
    );
  }
  const section = () => screen.getByRole("region", { name: "Git flow" });
  const text = (name: string) => within(section()).getByRole("textbox", { name }) as HTMLInputElement;
  const production = () => within(section()).getByRole("combobox", { name: "Production" }) as HTMLSelectElement;
  const values = () => [production().value, ...["Development", "Feature", "Release", "Hotfix", "Version tag"].map((n) => text(n).value)];
  const SETTINGS = { production: "main", development: "develop", feature: "feature/", release: "release/", hotfix: "hotfix/", version_tag: "" };

  beforeEach(() => {
    commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, auto_fetch_seconds: 60 });
    commands.githubStatus.mockResolvedValue({ set_up: false, connected: false, login: null, key_fingerprint: null, notice: null, can_list: false });
  });

  it("shows the form under Branches and Prefixes, and sets up: check, Create branch, then Set up git flow", async () => {
    const repo = workbench(1, PLAIN);
    open(workspace(repo.bench, "perseus"));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    expect(within(section()).getByRole("heading", { level: 2 }).textContent).toBe("Git flow");
    const branches = within(section()).getByRole("group", { name: "Branches" });
    expect(within(branches).getByRole("combobox", { name: "Production" })).toBeTruthy();
    expect(within(branches).getByRole("textbox", { name: "Development" })).toBeTruthy();
    const prefixes = within(section()).getByRole("group", { name: "Prefixes" });
    expect(within(prefixes).getAllByRole("textbox").map((t) => t.getAttribute("id") && document.querySelector(`label[for="${t.id}"]`)?.textContent)).toEqual([
      "Feature",
      "Release",
      "Hotfix",
      "Version tag",
    ]);
    expect(values()).toEqual(["main", "develop", "feature/", "release/", "hotfix/", ""]);
    expect(within(section()).getByText("develop does not exist yet: it is created from main.")).toBeTruthy();
    expect(within(section()).queryByRole("button", { name: "Save" })).toBeNull();

    fireEvent.click(within(section()).getByRole("button", { name: "Set up git flow" }));
    await settle();
    await settle();
    expect(commands.flowSetupCheck).toHaveBeenCalledWith(1, SETTINGS);
    expect(commands.branchCreate).toHaveBeenCalledWith(1, "develop", "refs/heads/main", false, expect.any(String));
    expect(commands.flowSetup).toHaveBeenCalledWith(1, SETTINGS, expect.any(String));
    expect(commands.branchCreate.mock.invocationCallOrder[0]).toBeLessThan(commands.flowSetup.mock.invocationCallOrder[0]);
    // The settings stay open.
    expect(onClose).not.toHaveBeenCalled();

    // The references read after it: the section shows what the repository now has.
    await repo.read({ ...READY, flow: { ...FLOW, feature: "feat/" } });
    await settle();
    expect(values()).toEqual(["main", "develop", "feat/", "release/", "hotfix/", ""]);
    expect(within(section()).getByRole("button", { name: "Save" })).toBeTruthy();
    expect(within(section()).queryByText(/does not exist yet/)).toBeNull();
  });

  it("starts from what the repository has when shown, and follows its settings until a field is changed", async () => {
    // Opened before the repository's first references read.
    const repo = workbench(1, null as unknown as Refs_Serialize);
    open(workspace(repo.bench, "perseus"));
    await settle();
    await repo.read(READY);
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    expect(values()).toEqual(["main", "develop", "feature/", "release/", "hotfix/", ""]);
    expect([...production().options].map((o) => o.value)).toEqual(["develop", "feature/login", "main"]);
    expect(within(section()).getByRole("button", { name: "Save" })).toBeTruthy();

    // Changed elsewhere while shown: the form follows, except where the person typed.
    fireEvent.change(text("Hotfix"), { target: { value: "x/" } });
    await repo.read({ ...READY, flow: { ...FLOW, feature: "f/", hotfix: "h/" } });
    expect(values()).toEqual(["main", "develop", "f/", "release/", "x/", ""]);
  });

  it("saves the settings of a repository set up", async () => {
    const repo = workbench(1, READY);
    open(workspace(repo.bench, "perseus"));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    fireEvent.change(text("Hotfix"), { target: { value: "fix/" } });
    fireEvent.click(within(section()).getByRole("button", { name: "Save" }));
    await settle();
    await settle();
    expect(commands.flowSetupCheck).not.toHaveBeenCalled();
    expect(commands.branchCreate).not.toHaveBeenCalled();
    expect(commands.flowSetup).toHaveBeenCalledWith(1, { ...SETTINGS, hotfix: "fix/" }, expect.any(String));
    expect(onClose).not.toHaveBeenCalled();
  });

  it("keeps a field changed while the save is in flight, after the read that shows the save", async () => {
    const save = deferred<null>();
    commands.flowSetup.mockReturnValue(save.promise);
    const repo = workbench(1, READY);
    open(workspace(repo.bench, "perseus"));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    fireEvent.change(text("Hotfix"), { target: { value: "fix/" } });
    fireEvent.click(within(section()).getByRole("button", { name: "Save" }));
    await settle();
    expect(commands.flowSetup).toHaveBeenCalledOnce();
    fireEvent.change(text("Feature"), { target: { value: "feat/" } });
    save.resolve(null);
    await settle();
    await settle();
    await repo.read({ ...READY, flow: { ...FLOW, hotfix: "fix/" } });
    await settle();
    expect(values()).toEqual(["main", "develop", "feat/", "release/", "fix/", ""]);
  });

  it("shows the core's refusal under the form, the fields as sent", async () => {
    const refusal = "“-x/” cannot be the prefix of feature branches.";
    commands.flowSetup.mockRejectedValue({ kind: "GitFailed", message: refusal, detail: null, log_entry: null });
    const repo = workbench(1, READY);
    open(workspace(repo.bench, "perseus"));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    fireEvent.change(text("Feature"), { target: { value: "-x/" } });
    fireEvent.click(within(section()).getByRole("button", { name: "Save" }));
    await settle();
    await settle();
    const alert = within(section()).getByRole("alert");
    expect(alert.textContent).toBe(refusal);
    // Under the form: after the last field, before the button.
    expect(text("Version tag").compareDocumentPosition(alert) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(alert.compareDocumentPosition(within(section()).getByRole("button", { name: "Save" })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(text("Feature").value).toBe("-x/");
    expect(notices.notifyError).not.toHaveBeenCalled();
    // The same checks before anything is sent.
    fireEvent.change(text("Development"), { target: { value: "main" } });
    expect(within(section()).getByText("The production and development branches must be two different branches.")).toBeTruthy();
    expect((within(section()).getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("starts no further write for a repository that is gone, nor for the tab left", async () => {
    const create = deferred<null>();
    commands.branchCreate.mockReturnValue(create.promise);
    const repo = workbench(1, PLAIN);
    const { rerender } = open(workspace(repo.bench, "perseus"));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    fireEvent.click(within(section()).getByRole("button", { name: "Set up git flow" }));
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledOnce();
    // The tab closes (or its folder goes) while develop is being created.
    rerender(
      <>
        <Active ctx={null} />
        <SettingsDialog onClose={onClose} />
      </>,
    );
    await settle();
    expect(screen.queryByRole("region", { name: "Git flow" })).toBeNull();
    create.resolve(null);
    await settle();
    await settle();
    expect(commands.flowSetup).not.toHaveBeenCalled();
    expect(repo.watchers.size).toBe(0);

    // Another tab made active while the check runs: nothing is created for the first.
    const check = deferred<null>();
    commands.flowSetupCheck.mockReturnValue(check.promise);
    const first = workbench(1, PLAIN);
    rerender(
      <>
        <Active ctx={workspace(first.bench, "perseus")} />
        <SettingsDialog onClose={onClose} />
      </>,
    );
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Git flow" }));
    fireEvent.click(within(section()).getByRole("button", { name: "Set up git flow" }));
    await settle();
    expect(commands.flowSetupCheck).toHaveBeenCalledTimes(2);
    const second = workbench(2, READY);
    rerender(
      <>
        <Active ctx={workspace(second.bench, "web")} />
        <SettingsDialog onClose={onClose} />
      </>,
    );
    await settle();
    check.resolve(null);
    await settle();
    await settle();
    expect(commands.branchCreate).toHaveBeenCalledOnce();
    // The section is the second repository's.
    expect(within(section()).getByRole("button", { name: "Save" })).toBeTruthy();
  });
});

it("a refusal to start names branches and tags with hidden characters as code points", () => {
  const branch = "feature/lo\u202Egin";
  const refs: Refs_Serialize = {
    ...READY,
    locals: [...READY.locals, local(branch), local("release/1\u202E.3", { oid: oid("e") })],
    tags: [{ name: "v1\u202E.4", oid: oid("c") }],
  };
  expect(startRefusal(refs, FLOW, "Feature", branch, "lo\u202Egin")).toBe("A branch named feature/lo[U+202E]gin exists.");
  expect(startRefusal(refs, FLOW, "Release", "release/1.5", "1.5")).toBe("Finish release/1[U+202E].3 first: git flow keeps one release open at a time.");
  expect(startRefusal({ ...refs, locals: READY.locals }, { ...FLOW, version_tag: "v" }, "Release", "release/1\u202E.4", "1\u202E.4")).toBe("Tag v1[U+202E].4 exists already.");
});
