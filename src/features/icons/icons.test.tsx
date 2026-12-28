/**
 * Tests of the app's own icon set (`icons.tsx`): what it exports, how every icon is drawn,
 * and that no two draw the same thing.
 */
import { render } from "@testing-library/react";
import { expect, test } from "vitest";
import { LOCAL_GLYPH } from "./hostPaths";
import * as icons from "./icons";

const NAMES = [
  "UndoIcon",
  "FetchIcon",
  "PullIcon",
  "PushIcon",
  "BranchIcon",
  "FlowIcon",
  "StashIcon",
  "PopIcon",
  "TerminalIcon",
  "RepoIcon",
  "LocalIcon",
  "RemoteIcon",
  "TagIcon",
  "StashesIcon",
  "SearchIcon",
  "ChevronRightIcon",
  "ChevronDownIcon",
  "CloseIcon",
  "SettingsIcon",
  "PlusIcon",
  "BellIcon",
  "ErrorMarkIcon",
  "InfoMarkIcon",
  "WarningMarkIcon",
  "WorktreeIcon",
  "ArrowUpIcon",
  "ArrowDownIcon",
  "ServerIcon",
  "PullRequestIcon",
  "HomeIcon",
  "AccountIcon",
  "PullReadyIcon",
  "PullWaitingIcon",
  "PullBlockedIcon",
  "ExitIcon",
  "SlidersIcon",
  "AppearanceIcon",
  "CloudIcon",
  "LinkIcon",
] as const;

test("the icon set exports exactly the icons other parts import", () => {
  expect(Object.keys(icons).sort()).toEqual([...NAMES].sort());
});

test("every icon is one hidden 16 px svg drawn in strokes, with no text, image or link", () => {
  for (const name of NAMES) {
    const Icon = icons[name];
    const { container, unmount } = render(<Icon className="size-4" />);
    const svgs = container.querySelectorAll("svg");
    expect(svgs, name).toHaveLength(1);
    const svg = svgs[0];
    expect(container.firstElementChild, name).toBe(svg);
    expect(svg.getAttribute("aria-hidden"), name).toBe("true");
    expect(svg.getAttribute("focusable"), name).toBe("false");
    expect(svg.getAttribute("viewBox"), name).toBe("0 0 16 16");
    expect(svg.getAttribute("width"), name).toBe("16");
    expect(svg.getAttribute("height"), name).toBe("16");
    expect(svg.getAttribute("fill"), name).toBe("none");
    expect(svg.getAttribute("stroke"), name).toBe("currentColor");
    expect(svg.getAttribute("stroke-width"), name).toBe("1.5");
    expect(svg.getAttribute("class"), name).toBe("size-4");
    expect(svg.textContent, name).toBe("");
    expect(svg.querySelector("image, text, use, title, foreignObject"), name).toBeNull();
    expect(svg.innerHTML, name).not.toMatch(/href/);
    expect(svg.childElementCount, name).toBeGreaterThan(0);
    unmount();
  }
});

test("no two icons draw the same thing", () => {
  const seen = new Map<string, string>();
  for (const name of NAMES) {
    const Icon = icons[name];
    const { container, unmount } = render(<Icon />);
    const inner = container.querySelector("svg")!.innerHTML;
    expect(seen.get(inner), `${name} repeats ${seen.get(inner)}`).toBeUndefined();
    seen.set(inner, name);
    unmount();
  }
});

test("LocalIcon draws the shared local glyph, the one the graph's local pills start with: a screen on a stand", () => {
  const { container } = render(<icons.LocalIcon />);
  const paths = container.querySelectorAll("svg > *");
  expect(paths).toHaveLength(1);
  expect(paths[0].tagName).toBe("path");
  expect(paths[0].getAttribute("d")).toBe(LOCAL_GLYPH);
  // The shapes it drew before: the screen (12 by 7.5 at 2,3, corners of 1), its neck and its foot.
  expect(LOCAL_GLYPH).toBe("M3 3h10a1 1 0 0 1 1 1v5.5a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM8 10.5v3M5.5 13.5h5");
});
