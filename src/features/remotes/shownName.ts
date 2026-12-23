/**
 * Whether a remote's name may be shown in a write's label: letters, digits, `.`, `_` and
 * `-`, at most 255. Such a name holds no password or token (one pasted into the wrong
 * field, or set up by hand, could).
 */
export function shownName(name: string): boolean {
  return /^[A-Za-z0-9._-]{1,255}$/.test(name);
}
