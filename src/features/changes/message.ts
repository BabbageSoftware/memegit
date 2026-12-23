/**
 * The commit box keeps a message as two fields, a one-line summary and a description.
 * A whole message that arrives (amend's last message, an undone commit's) is split into
 * them; what is sent is joined from them. Both are pure.
 */

/**
 * Splits `message` into its first line (the summary) and the rest (the description).
 * Blank lines before the summary and between it and the description are dropped, as are
 * trailing spaces of each line and trailing blank lines; the description's indentation
 * stays. With no blank line after the first line, the rest of that paragraph is the
 * description, since the summary field holds one line.
 */
export function splitMessage(message: string): { summary: string; description: string } {
  const lines = message.split("\n").map((line) => line.trimEnd());
  let first = 0;
  while (first < lines.length && lines[first] === "") first++;
  if (first === lines.length) return { summary: "", description: "" };
  let rest = first + 1;
  while (rest < lines.length && lines[rest] === "") rest++;
  let end = lines.length;
  while (end > rest && lines[end - 1] === "") end--;
  return { summary: lines[first], description: lines.slice(rest, end).join("\n") };
}

/** The message sent: the summary, and when the description is not blank, a blank line and the description. */
export function joinMessage(summary: string, description: string): string {
  return description.trim() === "" ? summary : `${summary}\n\n${description}`;
}
