import { render } from "@testing-library/react";
import { expect, test } from "vitest";
import { HostIcon } from "./HostIcon";
import { HOST_MARKS, SERVER_GLYPH } from "./hostPaths";
import { ServerIcon } from "./icons";

test("each known server's icon is its mark's one path, unaltered, filled in the text colour", () => {
  for (const kind of ["github", "gitlab", "bitbucket"] as const) {
    const { container, unmount } = render(<HostIcon kind={kind} className="size-3" />);
    const svg = container.querySelector("svg")!;
    expect(container.firstElementChild, kind).toBe(svg);
    expect(svg.getAttribute("viewBox"), kind).toBe("0 0 24 24");
    expect(svg.getAttribute("fill"), kind).toBe("currentColor");
    expect(svg.getAttribute("stroke"), kind).toBeNull();
    expect(svg.getAttribute("aria-hidden"), kind).toBe("true");
    expect(svg.getAttribute("focusable"), kind).toBe("false");
    expect(svg.getAttribute("class"), kind).toBe("size-3");
    const paths = svg.querySelectorAll("path");
    expect(paths, kind).toHaveLength(1);
    expect(svg.childElementCount, kind).toBe(1);
    expect(paths[0].getAttribute("d"), kind).toBe(HOST_MARKS[kind]);
    expect(paths[0].getAttributeNames().sort(), kind).toEqual(["d"]);
    expect(svg.textContent, kind).toBe("");
    unmount();
  }
});

test("another server's icon is the app's own server glyph", () => {
  const a = render(<HostIcon kind="other" className="size-3" />).container.innerHTML;
  const b = render(<ServerIcon className="size-3" />).container.innerHTML;
  expect(a).toBe(b);
  expect(b).toContain(`d="${SERVER_GLYPH}"`);
});

test("the three marks are Simple Icons' paths as fetched on 2026-12-24", () => {
  expect(HOST_MARKS.github.startsWith("M12 .297c-6.63 0-12 5.373-12 12 0 5.303")).toBe(true);
  expect(HOST_MARKS.github.endsWith("C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12")).toBe(true);
  expect(HOST_MARKS.gitlab.startsWith("m23.6004 9.5927-.0337-.0862L20.3.9814")).toBe(true);
  expect(HOST_MARKS.gitlab.endsWith("a6.0682 6.0682 0 0 0 2.0094-7.003z")).toBe(true);
  expect(HOST_MARKS.bitbucket).toBe(
    "M.778 1.213a.768.768 0 00-.768.892l3.263 19.81c.084.5.515.868 1.022.873H19.95a.772.772 0 00.77-.646l3.27-20.03a.768.768 0 00-.768-.891zM14.52 15.53H9.522L8.17 8.466h7.561z",
  );
});
