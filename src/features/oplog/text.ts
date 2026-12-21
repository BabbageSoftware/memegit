/**
 * Text from Git, a remote or a hook, made safe to show as plain text: control
 * characters (except line breaks and tabs) and every bidirectional mark, embedding,
 * override and isolate become a visible `[U+XXXX]`, so they cannot reorder, hide or
 * imitate what is around them. A carriage return (Git's progress lines) is a line break.
 */
// Built from code points, so this file holds none of the characters it matches.
const INVISIBLE = new RegExp(
  "[" +
    [
      "\\u0000-\\u0008",
      "\\u000b-\\u001f",
      "\\u007f-\\u009f",
      "\\u061c",
      "\\u200e\\u200f",
      "\\u202a-\\u202e",
      "\\u2066-\\u2069",
    ].join("") +
    "]",
  "gu",
);

export function visibleText(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(INVISIBLE, (c) => `[U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}]`);
}
