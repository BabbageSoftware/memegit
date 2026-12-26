/**
 * The one layer stack every modal surface uses: the credential prompt above a
 * confirmation above the settings, clone and name dialogs. Everything below the top layer
 * is inert, keys are handled for the top layer wherever focus has fallen, scrims keep
 * focus, and focus goes back where it was when a layer closes. Danger actions and a
 * prompt's Send are not armed for a moment after they appear.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  pickDirectory: vi.fn(),
  clone: vi.fn(),
  // Not connected to GitHub: no `Choose from GitHub…` in the address dialogs.
  githubStatus: vi.fn(() => Promise.resolve(null)),
  promptAnswer: vi.fn(() => Promise.resolve(null)),
  promptCurrent: vi.fn(() => Promise.resolve([])),
  opCancel: vi.fn(() => Promise.resolve(null)),
}));
type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.map.set(name, (listeners.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return {
    commands,
    events: {
      stepsChanged: { listen: () => Promise.resolve(() => {}) },
      promptRequested: event("requested"),
      promptWithdrawn: event("withdrawn"),
      opProgress: event("progress"),
      clonePasswordIgnored: event("passwordIgnored"),
    },
  };
});

import { passArming } from "../../test/clock";
import { confirm } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { Menu } from "../menu/Menu";
import { NameDialog } from "../refs/BranchDialog";
import { CloneDialog } from "../remotes/CloneDialog";
import { cloneRepo, resetOpsForTests } from "../remotes/ops";
import { RunningIndicator } from "../status/RunningIndicator";
import { STATUS_BAR_HEIGHT } from "../status/StatusBar";
import { CLEAR_OF_STATUS_BAR, STATUS_BAR_PX } from "./bars";
import { PromptLayer, resetPromptsForTests } from "../remotes/PromptDialog";

const settle = async () => {
  for (let i = 0; i < 3; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

async function emit(name: string, payload: unknown) {
  await act(async () => (listeners.map.get(name) ?? []).forEach((l) => l({ payload })));
  await settle();
}

const prompt = (id = 1) => ({
  prompt_id: id,
  text: "Password for 'https://git.example.com': ",
  secret: true,
  context: { op_id: null, operation: "Fetch", asker: { kind: "Repository", id: 1, name: "app" } },
});

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map.clear();
  resetPromptsForTests();
  resetOpsForTests();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function Name({ onClose = () => {}, onSubmit = () => Promise.resolve(true) }: { onClose?: () => void; onSubmit?: () => Promise<boolean> }) {
  return (
    <NameDialog
      title="New branch from main"
      label="Branch name"
      action="Create branch"
      option={{ label: "Switch to the new branch", checked: true }}
      busy={null}
      onSubmit={onSubmit}
      onClose={onClose}
    />
  );
}

const inert = (el: Element) => el.closest("[inert]") !== null;

test("a name dialog under a confirmation is inert, and Tab then Space typed for it never confirms", async () => {
  const answered = vi.fn();
  render(
    <>
      <button>page</button>
      <Name />
      <ConfirmDialog />
    </>,
  );
  const page = screen.getByRole("button", { name: "page" });
  const field = screen.getByLabelText("Branch name");
  expect(document.activeElement).toBe(field);
  // Everything below the dialog is inert, the dialog itself is not.
  expect(inert(page)).toBe(true);
  expect(inert(field)).toBe(false);

  act(() => void confirm({ title: "Force push?", body: "Lost.", action: "Force push", danger: true }).then(answered));
  await settle();
  const alert = screen.getByRole("alertdialog");
  expect(inert(field)).toBe(true);
  expect(inert(alert)).toBe(false);
  expect(inert(page)).toBe(true);
  // Tab stays inside the confirmation; the arming delay keeps a quick Space or Enter off the action.
  fireEvent.keyDown(document.activeElement!, { key: "Tab" });
  expect(document.activeElement).toBe(within(alert).getByRole("button", { name: "Force push" }));
  fireEvent.keyDown(document.activeElement!, { key: "Tab" });
  expect(document.activeElement).toBe(within(alert).getByRole("button", { name: "Cancel" }));
  fireEvent.keyDown(document.activeElement!, { key: "Tab" });
  fireEvent.click(within(alert).getByRole("button", { name: "Force push" }));
  await settle();
  expect(answered).not.toHaveBeenCalled();

  fireEvent.keyDown(alert, { key: "Escape" });
  await settle();
  expect(answered).toHaveBeenCalledWith(false);
  // The dialog below is live again.
  expect(inert(field)).toBe(false);
});

test("a clone dialog under a prompt is inert, Tab is trapped in the prompt, and focus comes back", async () => {
  render(
    <>
      <CloneDialog onClose={() => {}} onCloned={() => {}} />
      <PromptLayer />
    </>,
  );
  await settle();
  const address = screen.getByRole("textbox");
  expect(document.activeElement).toBe(address);
  await emit("requested", prompt());
  const dialog = screen.getByRole("dialog", { name: /asks for a secret/ });
  const secret = within(dialog).getByLabelText("Secret answer");
  expect(document.activeElement).toBe(secret);
  expect(inert(address)).toBe(true);
  for (let i = 0; i < 5; i++) {
    fireEvent.keyDown(document.activeElement!, { key: "Tab" });
    expect(dialog.contains(document.activeElement)).toBe(true);
  }
  // An Escape aimed at the dialog below does nothing to it.
  fireEvent.keyDown(address, { key: "Escape" });
  expect(screen.getByRole("dialog", { name: "Clone a repository" })).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Refuse" }));
  await settle();
  expect(commands.promptAnswer).toHaveBeenCalledWith(1, null);
  expect(inert(address)).toBe(false);
  expect(document.activeElement).toBe(address);
});

test("after focus fell to the page, Escape still closes the dialog and Tab goes back inside", async () => {
  const onClose = vi.fn();
  render(<Name onClose={onClose} />);
  const dialog = screen.getByRole("dialog");
  (document.activeElement as HTMLElement).blur();
  expect(document.activeElement).toBe(document.body);
  fireEvent.keyDown(document.body, { key: "Tab" });
  expect(dialog.contains(document.activeElement)).toBe(true);
  (document.activeElement as HTMLElement).blur();
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a press on the scrim keeps focus in the dialog", () => {
  render(<Name />);
  const field = screen.getByLabelText("Branch name");
  const scrim = field.closest("[data-mg-layer]")!;
  expect(fireEvent.mouseDown(scrim)).toBe(false);
});

test("a confirmation's danger action does nothing for a moment after it appears, by pointer or keyboard", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  render(<ConfirmDialog />);
  const answered = vi.fn();
  act(() => void confirm({ title: "Drop stash 0?", body: "Lost.", action: "Drop", danger: true }).then(answered));
  await settle();
  const drop = screen.getByRole("button", { name: "Drop" });
  fireEvent.click(drop, { detail: 1 });
  drop.focus();
  fireEvent.click(drop, { detail: 0 });
  await settle();
  expect(answered).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(drop);
  await settle();
  expect(answered).toHaveBeenCalledWith(true);
});

test("a prompt ignores Send for a moment after it appears, and drops what was typed", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  render(<PromptLayer />);
  await settle();
  await emit("requested", prompt());
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "meant for the terminal" } });
  fireEvent.submit(screen.getByRole("dialog"));
  expect(commands.promptAnswer).not.toHaveBeenCalled();
  expect(field.value).toBe("");
  passArming();
  fireEvent.change(field, { target: { value: "pw" } });
  fireEvent.submit(screen.getByRole("dialog"));
  expect(commands.promptAnswer).toHaveBeenCalledWith(1, "pw");
});

test("an open menu closes when a layer comes up", async () => {
  const onClose = vi.fn();
  render(
    <>
      <Menu label="Branch main" x={0} y={0} items={[{ label: "Switch", onSelect: () => {} }]} onClose={onClose} />
      <ConfirmDialog />
    </>,
  );
  expect(onClose).not.toHaveBeenCalled();
  act(() => void confirm({ title: "Drop?", body: "Lost.", action: "Drop", danger: true }));
  await settle();
  expect(onClose).toHaveBeenCalled();
});

test("the running indicator's Cancel stays reachable above every layer", async () => {
  commands.clone.mockReturnValue(new Promise(() => {}));
  render(
    <>
      <Name />
      <RunningIndicator repoId={null} />
    </>,
  );
  act(() => void cloneRepo("https://git.example.com/team/app.git", "/tmp/dest"));
  await settle();
  const cancel = within(screen.getByRole("group", { name: "Running operations" })).getByRole("button", { name: "Cancel Cloning into /tmp/dest" });
  expect(inert(cancel)).toBe(false);
  const field = screen.getByLabelText("Branch name");
  expect(document.activeElement).toBe(field);
  // Pressing it does not take focus out of the dialog.
  expect(fireEvent.mouseDown(cancel)).toBe(false);
  fireEvent.click(cancel);
  await settle();
  expect(commands.opCancel).toHaveBeenCalled();
});

test("a layer's dialog box keeps clear of the status bar, where the running indicator stays; nothing docks along the top", async () => {
  commands.clone.mockReturnValue(new Promise(() => {}));
  render(
    <>
      <Name />
      <RunningIndicator repoId={null} />
    </>,
  );
  act(() => void cloneRepo("https://git.example.com/team/app.git", "/tmp/dest"));
  await settle();
  const layer = document.querySelector<HTMLElement>("[data-mg-layer]")!;
  // The box is centred in the layer's padding and never taller than it (`max-h-full`): its
  // bottom edge stays at least the bottom padding above the window's bottom edge.
  expect(layer.className).toContain(CLEAR_OF_STATUS_BAR);
  expect(layer.className).not.toContain("pt-14");
  expect((layer.firstElementChild as HTMLElement).className).toContain("max-h-full");
  const reserve = Number(/^pb-(\d+)$/.exec(CLEAR_OF_STATUS_BAR)![1]) * 4;
  expect(reserve).toBeGreaterThan(STATUS_BAR_PX);
  expect(STATUS_BAR_HEIGHT).toBe(`h-${STATUS_BAR_PX / 4}`);
  // The indicator stands on the status bar's line, at the window's bottom edge, no higher.
  const indicator = screen.getByRole("group", { name: "Running operations" });
  expect(indicator.className).toMatch(/\bbottom-0\b/);
  expect(indicator.className).toMatch(/\bh-6\b/);
  // No band along the top edge any more.
  expect(document.querySelector("[data-placement]")).toBeNull();
  expect(inert(within(indicator).getByRole("button", { name: "Cancel Cloning into /tmp/dest" }))).toBe(false);
});

test("Escape or Tab during an input method's composition is left to it: the dialog stays, with what was typed (B62)", () => {
  const onClose = vi.fn();
  render(<Name onClose={onClose} />);
  const field = screen.getByLabelText("Branch name") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "にほ" } });
  fireEvent.keyDown(field, { key: "Escape", isComposing: true });
  fireEvent.keyDown(field, { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(field, { key: "Tab", isComposing: true });
  expect(onClose).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(field);
  expect(field.value).toBe("にほ");
  fireEvent.keyDown(field, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});
