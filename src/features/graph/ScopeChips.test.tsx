/**
 * Tests of the scope chips above the graph (`ScopeChips.tsx`): the radio group, what a click
 * and the arrows ask for, Mine without `user.email`, and the chips' looks.
 */
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { GraphScope } from "../../ipc/bindings";
import type { GraphInfo } from "./GraphCanvas";
import { NO_EMAIL } from "./limitText";
import { ScopeChips } from "./ScopeChips";

afterEach(cleanup);

const info = (scope: GraphScope, email: string | null = "ana@example.com"): GraphInfo => ({ scope, limit: 1000, email });
const chip = (name: string) => screen.getByRole("radio", { name });
const checked = () =>
  screen
    .getAllByRole("radio")
    .filter((r) => r.getAttribute("aria-checked") === "true")
    .map((r) => r.textContent);

test("three chips in a radio group named Commits shown; the graph's scope is checked", () => {
  render(<ScopeChips info={info("CurrentBranch")} onChoose={() => {}} />);
  const group = screen.getByRole("radiogroup", { name: "Commits shown" });
  const radios = screen.getAllByRole("radio");
  expect(radios.map((r) => r.textContent)).toEqual(["All", "Current branch", "Mine"]);
  expect(radios.every((r) => group.contains(r))).toBe(true);
  expect(chip("All").getAttribute("aria-checked")).toBe("false");
  expect(chip("Current branch").getAttribute("aria-checked")).toBe("true");
  expect(chip("Mine").getAttribute("aria-checked")).toBe("false");
});

test("a click on an unchecked chip asks for its scope; the checked chip follows info only", () => {
  const onChoose = vi.fn();
  const { rerender } = render(<ScopeChips info={info("All")} onChoose={onChoose} />);
  fireEvent.click(chip("Mine"));
  expect(onChoose).toHaveBeenCalledTimes(1);
  expect(onChoose).toHaveBeenCalledWith("Mine");
  expect(checked()).toEqual(["All"]);
  rerender(<ScopeChips info={info("Mine")} onChoose={onChoose} />);
  expect(checked()).toEqual(["Mine"]);
});

test("a click on the checked chip asks for its scope too: the core judges against the scope last asked for", () => {
  const onChoose = vi.fn();
  render(<ScopeChips info={info("All")} onChoose={onChoose} />);
  fireEvent.click(chip("All"));
  expect(onChoose).toHaveBeenCalledTimes(1);
  expect(onChoose).toHaveBeenCalledWith("All");
  // Mine asked, then All again before Mine's answer: the chip shown is still All.
  fireEvent.click(chip("Mine"));
  fireEvent.click(chip("All"));
  expect(onChoose.mock.calls.map(([s]) => s)).toEqual(["All", "Mine", "All"]);
  expect(checked()).toEqual(["All"]);
});

test("Tab reaches only the checked chip; Right and Left move to the next and previous chip, wrapping, and choose it", () => {
  const onChoose = vi.fn();
  render(<ScopeChips info={info("CurrentBranch")} onChoose={onChoose} />);
  expect(screen.getAllByRole("radio").map((r) => r.tabIndex)).toEqual([-1, 0, -1]);
  chip("Current branch").focus();
  fireEvent.keyDown(chip("Current branch"), { key: "ArrowRight" });
  expect(document.activeElement).toBe(chip("Mine"));
  expect(onChoose).toHaveBeenLastCalledWith("Mine");
  fireEvent.keyDown(chip("Mine"), { key: "ArrowRight" });
  expect(document.activeElement).toBe(chip("All"));
  expect(onChoose).toHaveBeenLastCalledWith("All");
  fireEvent.keyDown(chip("All"), { key: "ArrowLeft" });
  expect(document.activeElement).toBe(chip("Mine"));
  expect(onChoose).toHaveBeenLastCalledWith("Mine");
  fireEvent.keyDown(chip("Mine"), { key: "ArrowLeft" });
  expect(document.activeElement).toBe(chip("Current branch"));
  // Back on the scope shown: asked too.
  expect(onChoose).toHaveBeenCalledTimes(4);
  expect(onChoose).toHaveBeenLastCalledWith("CurrentBranch");
});

test("Down and Up move to the next and previous chip, wrapping, and choose it, as Right and Left do", () => {
  const onChoose = vi.fn();
  render(<ScopeChips info={info("CurrentBranch")} onChoose={onChoose} />);
  chip("Current branch").focus();
  fireEvent.keyDown(chip("Current branch"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(chip("Mine"));
  expect(onChoose).toHaveBeenLastCalledWith("Mine");
  fireEvent.keyDown(chip("Mine"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(chip("All"));
  expect(onChoose).toHaveBeenLastCalledWith("All");
  fireEvent.keyDown(chip("All"), { key: "ArrowUp" });
  expect(document.activeElement).toBe(chip("Mine"));
  expect(onChoose).toHaveBeenLastCalledWith("Mine");
  expect(onChoose).toHaveBeenCalledTimes(3);
});

/** The text of the elements `el`'s `aria-describedby` names. */
const description = (el: HTMLElement) =>
  (el.getAttribute("aria-describedby") ?? "")
    .split(/\s+/)
    .filter(Boolean)
    .map((id) => document.getElementById(id)?.textContent ?? "")
    .join(" ");

test("without user.email Mine is unavailable, says why, and only a click on it asks (the core reads user.email again)", () => {
  const onChoose = vi.fn();
  render(<ScopeChips info={info("All", null)} onChoose={onChoose} />);
  const mine = chip("Mine");
  expect(mine.getAttribute("aria-disabled")).toBe("true");
  expect(mine.title).toBe(NO_EMAIL);
  // The reason reaches assistive technology too, from a visually hidden element.
  expect(description(mine)).toBe(NO_EMAIL);
  expect(document.getElementById(mine.getAttribute("aria-describedby")!)!.className).toContain("sr-only");
  expect(description(chip("All"))).toBe("");
  expect(chip("All").getAttribute("aria-disabled")).not.toBe("true");
  // B73: choosing Mine asks the core, which reads user.email again; it builds Mine only
  // with one.
  fireEvent.click(mine);
  expect(onChoose).toHaveBeenCalledTimes(1);
  expect(onChoose).toHaveBeenLastCalledWith("Mine");
  onChoose.mockClear();
  chip("All").focus();
  fireEvent.keyDown(chip("All"), { key: "ArrowLeft" });
  // Mine is skipped: wrapping left from All lands on Current branch.
  expect(document.activeElement).toBe(chip("Current branch"));
  expect(onChoose).toHaveBeenLastCalledWith("CurrentBranch");
  fireEvent.keyDown(chip("Current branch"), { key: "ArrowRight" });
  expect(document.activeElement).toBe(chip("All"));
  expect(onChoose).not.toHaveBeenCalledWith("Mine");
});

test("B73: back in the window after Mine's tip said to set user.email, the graph's scope is asked for again", () => {
  const onChoose = vi.fn();
  const { rerender } = render(<ScopeChips info={info("CurrentBranch", null)} onChoose={onChoose} />);
  // Not told yet: coming back asks nothing.
  fireEvent.focus(window);
  expect(onChoose).not.toHaveBeenCalled();
  fireEvent.mouseEnter(chip("Mine"));
  expect(onChoose).not.toHaveBeenCalled();
  fireEvent.focus(window);
  expect(onChoose).toHaveBeenCalledTimes(1);
  expect(onChoose).toHaveBeenLastCalledWith("CurrentBranch");
  // Still none: the next return asks again.
  fireEvent.focus(window);
  expect(onChoose).toHaveBeenCalledTimes(2);
  // Set: nothing more to read.
  rerender(<ScopeChips info={info("CurrentBranch")} onChoose={onChoose} />);
  fireEvent.focus(window);
  expect(onChoose).toHaveBeenCalledTimes(2);
});

test("review minor 3: focus on the chips (keyboard, screen reader) counts as the tip shown, as hover does", () => {
  for (const name of ["Mine", "All"]) {
    const onChoose = vi.fn();
    render(<ScopeChips info={info("All", null)} onChoose={onChoose} />);
    chip(name).focus();
    fireEvent.focus(window);
    expect(onChoose).toHaveBeenLastCalledWith("All");
    cleanup();
  }
});

test("before the graph reports, no chip is checked and none can be chosen", () => {
  const onChoose = vi.fn();
  render(<ScopeChips info={null} onChoose={onChoose} />);
  expect(checked()).toEqual([]);
  for (const r of screen.getAllByRole("radio")) {
    fireEvent.click(r);
    fireEvent.keyDown(r, { key: "ArrowRight" });
    fireEvent.keyDown(r, { key: "ArrowLeft" });
  }
  expect(onChoose).not.toHaveBeenCalled();
});

test("the checked chip differs from the others by more than colour", () => {
  render(<ScopeChips info={info("All")} onChoose={() => {}} />);
  const on = chip("All").className.split(/\s+/);
  const off = chip("Mine").className.split(/\s+/);
  const weight = on.filter((c) => /^font-|^border-\d|^ring-\d|^ring$/.test(c) && !off.includes(c));
  expect(weight.length).toBeGreaterThan(0);
  expect(on).toContain("font-semibold");
  expect(off).not.toContain("font-semibold");
});

test("a chip with keyboard focus shows a ring, set off from its border: no outline-none to cancel it", () => {
  render(<ScopeChips info={info("All")} onChoose={() => {}} />);
  for (const r of screen.getAllByRole("radio")) {
    const classes = r.className.split(/\s+/);
    expect(classes).toContain("focus-visible:outline-solid");
    // Apart from the checked chip's own border and ring.
    expect(classes).toContain("focus-visible:outline-offset-2");
    expect(classes).not.toContain("outline-none");
    expect(classes).not.toContain("outline-hidden");
  }
});
