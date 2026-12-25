/**
 * Which server a remote's address points at, read from the address alone: its SSH form
 * (`git@host:path`, `ssh://[user@]host[:port]/path`) or its URL form
 * (`https://[user@]host[:port]/path`). Only `github.com`, `gitlab.com` and `bitbucket.org`
 * are known, and only on an exact match of the whole host name, letter case ignored and one
 * trailing dot dropped. Anything else, an address that cannot be read with certainty, and a
 * local path, is another server.
 *
 * The address is untrusted text: it is only parsed here, never used to load anything. The
 * host given back is made only of letters, digits, `.`, `_` and `-` (or an IPv6 literal in
 * brackets), so it may be shown as it is.
 */

/** The kind of server a remote is on. */
export type HostKind = "github" | "gitlab" | "bitbucket" | "other";

/** A remote's server: its kind, and its host name for display; null when the address gives none. */
export type Host = { kind: HostKind; host: string | null };

/** The known servers, by their exact lowercase host name. */
const KNOWN = new Map<string, HostKind>([
  ["github.com", "github"],
  ["gitlab.com", "gitlab"],
  ["bitbucket.org", "bitbucket"],
]);

/** The known servers' names, as people know them. */
export const SERVER_NAMES: Record<Exclude<HostKind, "other">, string> = { github: "GitHub", gitlab: "GitLab", bitbucket: "Bitbucket" };

/** Another server, with no host to show: what an unreadable address or a local path gives. */
const NONE: Host = { kind: "other", host: null };

/** Control characters anywhere make the address unreadable. */
const CONTROL = /[\u0000-\u001f\u007f]/;
/** A scheme and `://`, then the rest. */
const URL_FORM = /^([A-Za-z][A-Za-z0-9+.-]*):\/\/(.*)$/s;
/**
 * Git's short SSH form: an optional user (no `@`, `/`, `:`, brackets or backslash), then a
 * host or a bracketed IPv6 literal, then `:`. A `/` before the first `:` makes it a path.
 */
const SCP_FORM = /^(?:[^@/:[\]\\]+@)?(\[[^\]/@]*\]|[^@/:[\]\\]+):/;
/** One label of a host name, ASCII only, checked before any change of case. */
const LABEL = /^(?!-)[A-Za-z0-9_-]{1,63}(?<!-)$/;
/** What a bracketed IPv6 literal may hold: hex digits, `:` and `.`. */
const IPV6 = /^[0-9A-Fa-f:.]+$/;

/** The server of `address` (a remote's first address as the core gives it). */
export function hostOf(address: string | null | undefined): Host {
  if (!address || CONTROL.test(address)) return NONE;
  const url = URL_FORM.exec(address);
  if (url !== null) {
    if (url[1].toLowerCase() === "file") return NONE;
    const authority = url[2].split(/[/?#]/, 1)[0];
    if (authority.includes("\\")) return NONE;
    const at = authority.split("@");
    if (at.length > 2) return NONE;
    return hostPort(at[at.length - 1]);
  }
  const scp = SCP_FORM.exec(address);
  if (scp === null) return NONE;
  return host(scp[1]);
}

/** `host[:port]` or `[ipv6][:port]` of a URL's authority. */
function hostPort(text: string): Host {
  let name = text;
  let port: string | null = null;
  if (text.startsWith("[")) {
    const close = text.indexOf("]");
    if (close < 0) return NONE;
    name = text.slice(0, close + 1);
    const rest = text.slice(close + 1);
    if (rest !== "") {
      if (!rest.startsWith(":")) return NONE;
      port = rest.slice(1);
    }
  } else {
    const colon = text.indexOf(":");
    if (colon >= 0) {
      name = text.slice(0, colon);
      port = text.slice(colon + 1);
    }
  }
  if (port !== null && !/^\d{1,5}$/.test(port)) return NONE;
  return host(name);
}

/** A host name or a bracketed IPv6 literal, checked and given its kind. */
function host(name: string): Host {
  if (name.startsWith("[")) {
    const inner = name.slice(1, -1);
    if (!name.endsWith("]") || !IPV6.test(inner) || !inner.includes(":")) return NONE;
    return { kind: "other", host: `[${inner.toLowerCase()}]` };
  }
  const bare = name.endsWith(".") ? name.slice(0, -1) : name;
  if (bare.length === 0 || bare.length > 253 || !bare.split(".").every((label) => LABEL.test(label))) return NONE;
  const lower = bare.toLowerCase();
  return { kind: KNOWN.get(lower) ?? "other", host: lower };
}

/** What to call a remote's server: a known server's name, else its host name; null when there is none. */
export function serverName(server: Host): string | null {
  return server.kind === "other" ? server.host : SERVER_NAMES[server.kind];
}
