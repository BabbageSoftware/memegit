/**
 * Tests of turning a file diff into an editor document (`toDocument.ts`).
 */
import { expect, test } from "vitest";
import type { DiffLine_Serialize, FileDiff_Serialize } from "../../ipc/bindings";
import { toDocument } from "./toDocument";

const line = (kind: DiffLine_Serialize["kind"], old_no: number | null, new_no: number | null, text: string, no_newline = false) => ({
  kind,
  old_no,
  new_no,
  text,
  no_newline,
});

function textDiff(hunks: { lines: DiffLine_Serialize[] }[]): FileDiff_Serialize {
  return {
    path: "src/a.txt",
    old_path: null,
    kind: "Modified",
    body: { Text: hunks.map((h) => ({ old_start: 1, old_lines: 0, new_start: 1, new_lines: 0, lines: h.lines })) },
    truncated: false,
    crlf: false,
    stamp: "s",
  };
}

test("toDocument emits one line per DiffLine with matching meta", () => {
  const first = [line("Context", 1, 1, "keep"), line("Del", 2, null, "old"), line("Add", null, 2, "new")];
  const second = [line("Context", 10, 10, ""), line("Add", null, 11, "<b>last</b>", true)];
  const { text, lineMeta } = toDocument(textDiff([{ lines: first }, { lines: second }]));
  const lines = [...first, ...second];
  expect(text.split("\n")).toEqual(lines.map((l) => l.text));
  expect(lineMeta).toHaveLength(lines.length);
  lineMeta.forEach((meta, i) => {
    expect(meta.kind).toBe(lines[i].kind);
    expect(meta.oldNo).toBe(lines[i].old_no);
    expect(meta.newNo).toBe(lines[i].new_no);
    expect(meta.noNewline).toBe(lines[i].no_newline);
  });
  // Each hunk after the first starts a new block.
  expect(lineMeta.map((m) => m.hunkStart)).toEqual([false, false, false, true, false]);
});

test("toDocument gives an empty document for bodies without lines", () => {
  const bodies: FileDiff_Serialize["body"][] = ["Binary", { TooLarge: { bytes: 9 } }, { Text: [] }];
  for (const body of bodies) {
    expect(toDocument({ ...textDiff([]), body })).toEqual({ text: "", lineMeta: [] });
  }
});

test("toDocument accepts the optional numbers of a deserialized line", () => {
  const diff = textDiff([{ lines: [{ kind: "Add", text: "x", no_newline: false } as unknown as DiffLine_Serialize] }]);
  expect(toDocument(diff).lineMeta[0]).toMatchObject({ oldNo: null, newNo: null });
});
