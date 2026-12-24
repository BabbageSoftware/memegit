/**
 * A remote's server as an icon for the interface: a known server's own mark (`hostPaths`),
 * filled in `currentColor`, or for any other server the app's own server glyph. Hidden from
 * assistive technology: the line it sits in says the server's name in words.
 */
import type { HostKind } from "../remotes/host";
import { HOST_MARKS } from "./hostPaths";
import { ServerIcon } from "./icons";

export function HostIcon({ kind, className }: { kind: HostKind; className?: string }) {
  if (kind === "other") return <ServerIcon className={className} />;
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" focusable="false" className={className}>
      <path d={HOST_MARKS[kind]} />
    </svg>
  );
}
