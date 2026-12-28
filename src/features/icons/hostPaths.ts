/**
 * The path data of the servers' marks and of the app's own server and local glyphs, shared by
 * the panel's icons (`HostIcon`, `LocalIcon`) and the graph's canvas (`graph/remoteMarks`).
 *
 * The three marks are the servers' own published marks, from the Simple Icons collection
 * (CC0 1.0, fetched 2026-12-24), one path each on a 24 px grid, filled. They are used
 * unaltered, never as the app's own icon, and only to say "this is on that server"; they
 * take the single text colour of what they sit in and are never otherwise recoloured.
 * Swapping them for glyphs drawn for this app is a change to this file alone.
 */
import type { HostKind } from "../remotes/host";

/** Each known server's mark: viewBox 0 0 24 24, filled with the nonzero rule. */
export const HOST_MARKS: Record<Exclude<HostKind, "other">, string> = {
  github:
    "M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12",
  gitlab:
    "m23.6004 9.5927-.0337-.0862L20.3.9814a.851.851 0 0 0-.3362-.405.8748.8748 0 0 0-.9997.0539.8748.8748 0 0 0-.29.4399l-2.2055 6.748H7.5375l-2.2057-6.748a.8573.8573 0 0 0-.29-.4412.8748.8748 0 0 0-.9997-.0537.8585.8585 0 0 0-.3362.4049L.4332 9.5015l-.0325.0862a6.0657 6.0657 0 0 0 2.0119 7.0105l.0113.0087.03.0213 4.976 3.7264 2.462 1.8633 1.4995 1.1321a1.0085 1.0085 0 0 0 1.2197 0l1.4995-1.1321 2.4619-1.8633 5.006-3.7489.0125-.01a6.0682 6.0682 0 0 0 2.0094-7.003z",
  bitbucket:
    "M.778 1.213a.768.768 0 00-.768.892l3.263 19.81c.084.5.515.868 1.022.873H19.95a.772.772 0 00.77-.646l3.27-20.03a.768.768 0 00-.768-.891zM14.52 15.53H9.522L8.17 8.466h7.561z",
};

/**
 * Another server: two stacked units of a rack, each with a light, drawn for this app on its
 * 16 px grid as a 1.5 px stroke with round caps and joins (`icons.tsx`'s style).
 */
export const SERVER_GLYPH =
  "M3.5 2.5h9a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1V3.5a1 1 0 0 1 1-1zM3.5 9h9a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1V10a1 1 0 0 1 1-1zM5 4.75h.01M5 11.25h.01";

/**
 * This computer: a screen on a stand (a 12 by 7.5 screen at 2,3 with corners of 1, its neck
 * and its foot), drawn for this app on its 16 px grid as a 1.5 px stroke with round caps and
 * joins. The panel's Local section (`LocalIcon`) and every local branch's pill in the graph
 * draw it.
 */
export const LOCAL_GLYPH = "M3 3h10a1 1 0 0 1 1 1v5.5a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM8 10.5v3M5.5 13.5h5";
