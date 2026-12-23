/**
 * The configured remote that remote branch `name` (`origin/main`) belongs to: the longest
 * of `remotes` it starts with, followed by `/` (`upstream/x` is `upstream`'s, not `up`'s);
 * null when none does (a branch left by a remote that was removed).
 */
export function remoteOf(name: string, remotes: readonly string[]): string | null {
  let owner: string | null = null;
  for (const r of remotes) if ((owner === null || r.length > owner.length) && name.startsWith(`${r}/`)) owner = r;
  return owner;
}
