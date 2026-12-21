/**
 * Text from Git, a remote or a hook, made safe to show as plain text: control
 * characters (except line breaks and tabs), every bidirectional mark, embedding,
 * override and isolate, zero-width and invisible format characters, and the Unicode
 * line and paragraph separators become a visible `[U+XXXX]`, so they cannot reorder,
 * hide or imitate what is around them. A carriage return (Git's progress lines) is a line break.
 */
// Built from code points, so this file holds none of the characters it matches.
const INVISIBLE = new RegExp(
  "[" +
    [
      "\\u0000-\\u0008",
      "\\u000b-\\u001f",
      "\\u007f-\\u009f",
      "\\u061c",
      "\\u200b-\\u200f",
      "\\u2028\\u2029",
      "\\u202a-\\u202e",
      "\\u2060-\\u2064",
      "\\u2066-\\u2069",
      "\\ufeff",
    ].join("") +
    "]",
  "gu",
);

export function visibleText(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(INVISIBLE, (c) => `[U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}]`);
}
