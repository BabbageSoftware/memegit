/**
 * Tests of the servers' icons (`HostIcon.tsx`, `hostPaths.ts`): each mark's path unaltered,
 * the app's own glyph for another server.
 */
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

test("the three marks are Simple Icons' paths as fetched on 2026-12-24, character for character", () => {
  expect(HOST_MARKS).toEqual({
    github:
      "M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12",
    gitlab:
      "m23.6004 9.5927-.0337-.0862L20.3.9814a.851.851 0 0 0-.3362-.405.8748.8748 0 0 0-.9997.0539.8748.8748 0 0 0-.29.4399l-2.2055 6.748H7.5375l-2.2057-6.748a.8573.8573 0 0 0-.29-.4412.8748.8748 0 0 0-.9997-.0537.8585.8585 0 0 0-.3362.4049L.4332 9.5015l-.0325.0862a6.0657 6.0657 0 0 0 2.0119 7.0105l.0113.0087.03.0213 4.976 3.7264 2.462 1.8633 1.4995 1.1321a1.0085 1.0085 0 0 0 1.2197 0l1.4995-1.1321 2.4619-1.8633 5.006-3.7489.0125-.01a6.0682 6.0682 0 0 0 2.0094-7.003z",
    bitbucket:
      "M.778 1.213a.768.768 0 00-.768.892l3.263 19.81c.084.5.515.868 1.022.873H19.95a.772.772 0 00.77-.646l3.27-20.03a.768.768 0 00-.768-.891zM14.52 15.53H9.522L8.17 8.466h7.561z",
  });
});
