import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import DiffEditor from "./DiffEditor";
import type { LineMeta } from "./toDocument";

afterEach(cleanup);

test("control and bidirectional characters are shown visibly, one line per diff line", () => {
  const lines = ["a\u202aem\u202cb", "\u202bx\u202dy\u202ez", "\u2066i\u2067j\u2068k\u2069", "c\u0007d\re", "plain"];
  const meta: LineMeta[] = lines.map((_, i) => ({ kind: "Context", oldNo: i + 1, newNo: i + 1, hunkStart: false, noNewline: false, hunk: 0, line: i }));
  const { container } = render(<DiffEditor text={lines.join("\n")} lineMeta={meta} />);
  expect(container.querySelectorAll(".cm-line")).toHaveLength(lines.length);
  const marked = [...container.querySelectorAll(".cm-specialChar")].map((e) => e.getAttribute("title"));
  expect(marked).toHaveLength(11);
  expect(container.querySelector(".cm-content")!.textContent).not.toMatch(/[\u202a-\u202e\u2066-\u2069\u0007\r]/);
});
