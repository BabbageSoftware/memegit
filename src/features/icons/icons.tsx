/**
 * memegit's own icons, drawn for this app from plain geometry (lines, arcs, circles and
 * rectangles) on a 16 px grid. Each is a 1.5 px stroke in `currentColor`, hidden from
 * assistive technology: the button or heading it sits in carries the words.
 */
import type { ReactNode } from "react";
import { SERVER_GLYPH } from "./hostPaths";

/** What every icon takes: classes for its size and colour (its stroke is `currentColor`). */
type IconProps = { className?: string };

/** The frame every icon draws in: a 16 px grid, a 1.5 px round stroke in `currentColor`, hidden from assistive technology. */
function Svg({ className, children }: IconProps & { children: ReactNode }) {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      {children}
    </svg>
  );
}

/** A hook turning back to the left. */
export function UndoIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M3.5 6.5h6.5a3 3 0 0 1 0 6H7" />
      <path d="M6 4 3.5 6.5 6 9" />
    </Svg>
  );
}

/** Most of a circle, its open end an arrowhead: the remote is asked again. */
export function FetchIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M13 8a5 5 0 1 1-1.8-3.85" />
      <path d="M12 2v2.75H9.25" />
    </Svg>
  );
}

/** An arrow down onto a line. */
export function PullIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M8 2.5V10" />
      <path d="M4.75 6.75 8 10l3.25-3.25" />
      <path d="M3 13.5h10" />
    </Svg>
  );
}

/** An arrow up from a line. */
export function PushIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M8 11V3.5" />
      <path d="M4.75 6.75 8 3.5l3.25 3.25" />
      <path d="M3 13.5h10" />
    </Svg>
  );
}

/** A trunk with a second line leaving it, each end a small circle. */
export function BranchIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="5" cy="3.5" r="1.5" />
      <circle cx="5" cy="12.5" r="1.5" />
      <circle cx="11.5" cy="5" r="1.5" />
      <path d="M5 5v6" />
      <path d="M11.5 6.5c0 2.5-6.5 1.5-6.5 4.5" />
    </Svg>
  );
}

/** A line that parts in two and meets again, each end a small circle: git flow's branches leaving and coming back. */
export function FlowIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="3" cy="8" r="1.5" />
      <circle cx="13" cy="8" r="1.5" />
      <path d="M4.5 8C6 8 6 4.5 8 4.5S10 8 11.5 8" />
      <path d="M4.5 8C6 8 6 11.5 8 11.5S10 8 11.5 8" />
    </Svg>
  );
}

/** An arrow going down into a tray. */
export function StashIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M2.5 9.5v4h11v-4" />
      <path d="M8 2.5V9" />
      <path d="M5.75 6.75 8 9l2.25-2.25" />
    </Svg>
  );
}

/** An arrow leaving a tray, upward. */
export function PopIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M2.5 9.5v4h11v-4" />
      <path d="M8 10.5V3" />
      <path d="M5.75 5.25 8 3l2.25 2.25" />
    </Svg>
  );
}

/** A prompt mark and a cursor line in a box. */
export function TerminalIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
      <path d="M5 6l2 2-2 2" />
      <path d="M8.5 10.5h2.5" />
    </Svg>
  );
}

/** A bound volume: a box with a spine. */
export function RepoIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <rect x="3" y="2" width="10" height="12" rx="1.5" />
      <path d="M5.75 2v12" />
    </Svg>
  );
}

/** A screen on a stand: this machine. */
export function LocalIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <rect x="2" y="3" width="12" height="7.5" rx="1" />
      <path d="M8 10.5v3" />
      <path d="M5.5 13.5h5" />
    </Svg>
  );
}

/** A globe: a circle with one meridian and the equator. */
export function RemoteIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="8" r="5.5" />
      <ellipse cx="8" cy="8" rx="2.25" ry="5.5" />
      <path d="M2.5 8h11" />
    </Svg>
  );
}

/** Two stacked units of a rack, each with a light: a remote on a server the app does not know by name. */
export function ServerIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d={SERVER_GLYPH} />
    </Svg>
  );
}

/** A label with a cut corner and a hole. */
export function TagIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M2.5 3.5v4l6 6 5-5-6-6h-4a1 1 0 0 0-1 1z" />
      <circle cx="5.75" cy="5.75" r="1.25" />
    </Svg>
  );
}

/** A tray under two shelves narrowing upward: what has been put away. */
export function StashesIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <rect x="2.5" y="9" width="11" height="4.5" rx="1" />
      <path d="M4 6.5h8" />
      <path d="M5.5 4h5" />
    </Svg>
  );
}

/** A lens with a handle. */
export function SearchIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="7" cy="7" r="4.25" />
      <path d="M10.25 10.25 13.5 13.5" />
    </Svg>
  );
}

/** A chevron pointing right: for example a folded section, folder or remote, or a separator between names in the toolbar. */
export function ChevronRightIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M6 3.5 10.5 8 6 12.5" />
    </Svg>
  );
}

/** A chevron pointing down: for example an open section, folder or remote, or a menu button's marker. */
export function ChevronDownIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M3.5 6 8 10.5 12.5 6" />
    </Svg>
  );
}

/** An arrow pointing up: one place higher. */
export function ArrowUpIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M8 13V3" />
      <path d="M4 7l4-4 4 4" />
    </Svg>
  );
}

/** An arrow pointing down: one place lower. */
export function ArrowDownIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M8 3v10" />
      <path d="M4 9l4 4 4-4" />
    </Svg>
  );
}

/** A cross: close, or take off a list. */
export function CloseIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M4 4l8 8" />
      <path d="M12 4l-8 8" />
    </Svg>
  );
}

/**
 * A gear: one outline of a wheel (root radius 5) with six flat-topped teeth (tip radius 6.5)
 * about as wide as the gaps between them, around a hub: the app's settings.
 */
export function SettingsIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M6.79 3.15L6.87 1.6 9.13 1.6 9.21 3.15A5 5 0 0 1 11.6 4.53L12.98 3.82 14.11 5.78 12.81 6.62A5 5 0 0 1 12.81 9.38L14.11 10.22 12.98 12.18 11.6 11.47A5 5 0 0 1 9.21 12.85L9.13 14.4 6.87 14.4 6.79 12.85A5 5 0 0 1 4.4 11.47L3.02 12.18 1.89 10.22 3.19 9.38A5 5 0 0 1 3.19 6.62L1.89 5.78 3.02 3.82 4.4 4.53Z" />
      <circle cx="8" cy="8" r="2" />
    </Svg>
  );
}

/**
 * A bell: a dome on straight sides standing on a wide base, with a short clapper under it:
 * the notifications.
 */
export function BellIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M4.25 11.5V7.25a3.75 3.75 0 0 1 7.5 0v4.25" />
      <path d="M2.75 11.5h10.5" />
      <path d="M6.75 13.75h2.5" />
      <path d="M8 2v1.5" />
    </Svg>
  );
}

/** A ring with a cross in it: a failure's mark. */
export function ErrorMarkIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="8" r="5.75" />
      <path d="M6 6l4 4" />
      <path d="M10 6l-4 4" />
    </Svg>
  );
}

/** A triangle with a line and a dot in it: a warning's mark (a remote memegit cannot reach). */
export function WarningMarkIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M8 2.25l6 10.5H2z" />
      <path d="M8 6.5v2.75" />
      <circle cx="8" cy="11.25" r="0.6" fill="currentColor" stroke="none" />
    </Svg>
  );
}

/** A ring with a filled dot in it: information's mark. */
export function InfoMarkIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="8" r="5.75" />
      <circle cx="8" cy="8" r="1.75" fill="currentColor" stroke="none" />
    </Svg>
  );
}

/** Two crossing strokes: add one more. */
export function PlusIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M8 3.5v9" />
      <path d="M3.5 8h9" />
    </Svg>
  );
}

/** A folder holding a branch's fork: a working folder of the repository. */
export function WorktreeIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z" />
      <path d="M6.5 7.5v3.5" />
      <path d="M6.5 9.25c0-1 .75-1.75 1.75-1.75h1.25" />
    </Svg>
  );
}

/** A house: a roof over walls, a door in the middle. The main worktree, the repository's own folder. */
export function HomeIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M2.5 7.5 8 3l5.5 4.5" />
      <path d="M4 6.5V13h8V6.5" />
      <path d="M6.75 13v-3h2.5v3" />
    </Svg>
  );
}

/** A branch rising from its tip and turning, an arrowhead pointing at a line: a branch asking to go into another. */
export function PullRequestIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="4.5" cy="12" r="1.5" />
      <path d="M4.5 10.5V8.5a3 3 0 0 1 3-3H10" />
      <path d="M8 3.5 10 5.5 8 7.5" />
      <path d="M12.75 2.5v11" />
    </Svg>
  );
}

/** A head over the curve of shoulders: the person's GitHub account. */
export function AccountIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="5.5" r="2.5" />
      <path d="M3 13.5a5 5 0 0 1 10 0" />
    </Svg>
  );
}

/** A tick inside a ring: a pull request ready to merge (checks passed, approved or no review asked). */
export function PullReadyIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="8" r="5.75" />
      <path d="M5.5 8.25 7.25 10l3.25-3.75" />
    </Svg>
  );
}

/** A clock's face, its hands at three: a pull request waiting (checks running, or a review pending). */
export function PullWaitingIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="8" r="5.75" />
      <path d="M8 5v3h2.5" />
    </Svg>
  );
}

/** A cross, no ring, its strokes long: a pull request blocked (a check failed, or changes were requested). */
export function PullBlockedIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M3.5 3.5l9 9" />
      <path d="M12.5 3.5l-9 9" />
    </Svg>
  );
}

/** An arrow leaving an open frame to the left: leave this screen. */
export function ExitIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M9 2.75h3.25a1 1 0 0 1 1 1v8.5a1 1 0 0 1-1 1H9" />
      <path d="M10.5 8H3" />
      <path d="M5.75 5.25 3 8l2.75 2.75" />
    </Svg>
  );
}

/** Three tracks, each with its knob at another place: the general settings. */
export function SlidersIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M2.5 4h11" />
      <path d="M2.5 8h11" />
      <path d="M2.5 12h11" />
      <circle cx="5.5" cy="4" r="1.25" />
      <circle cx="10.5" cy="8" r="1.25" />
      <circle cx="7" cy="12" r="1.25" />
    </Svg>
  );
}

/** A ring split down the middle, one half hatched: light and dark, the appearance. */
export function AppearanceIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <circle cx="8" cy="8" r="5.75" />
      <path d="M8 2.25v11.5" />
      <path d="M8 5h4.75" />
      <path d="M8 8h5.75" />
      <path d="M8 11h4.75" />
    </Svg>
  );
}

/** A cloud: the hosting service the app signs in to. */
export function CloudIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M4.5 12.5a2.75 2.75 0 0 1-.4-5.47 4 4 0 0 1 7.7-.78A3.13 3.13 0 0 1 11.5 12.5z" />
    </Svg>
  );
}

/** Two links of a chain, each half an open loop, hooked into the other: an address. */
export function LinkIcon({ className }: IconProps) {
  return (
    <Svg className={className}>
      <path d="M7 9a2.5 2.5 0 0 0 3.5 0l2-2a2.5 2.5 0 0 0-3.5-3.5l-.75.75" />
      <path d="M9 7a2.5 2.5 0 0 0-3.5 0l-2 2a2.5 2.5 0 0 0 3.5 3.5l.75-.75" />
    </Svg>
  );
}
