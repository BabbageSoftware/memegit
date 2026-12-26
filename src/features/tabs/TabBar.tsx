/**
 * The strip at the top of the window: the open repositories' tabs, the Open, New and Clone
 * buttons, the command palette's button, the notifications' bell and Settings. The tab's
 * name, its tooltip (the repository's path) and its close button's name and tooltip go
 * through `oneLine`.
 */
import type { KeyboardEvent } from "react";
import type { RepoId, RepoInfo } from "../../ipc/bindings";
import { isMac, keyLabel } from "../../platform";
import { closeTabAction, tabBarActions } from "../actions/appActions";
import { BellIcon, RepoIcon, SearchIcon, SettingsIcon } from "../icons/icons";
import { INBOX_TOGGLE, toggleInbox, useInboxOpen } from "../notify/Inbox";
import { useNotifications } from "../notify/store";
import { oneLine } from "../oplog/text";

/** The strip's right-hand icon buttons: muted until hovered, with the tabs' accent focus outline. */
const CORNER_BUTTON =
  "flex min-w-9 items-center justify-center text-fg-muted hover:bg-raised hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent";

/** The strip's props. */
type Props = {
  /** The open repositories, in tab order. */
  tabs: RepoInfo[];
  /** The active tab's repository, or null with none. */
  activeId: RepoId | null;
  /** A tab was chosen, by pointer or by an arrow key, Home or End. */
  onActivate: (id: RepoId) => void;
  /** A tab's × was pressed, or Delete on the focused tab: close it (the app may ask first). */
  onClose: (id: RepoId) => void;
  /** The Open button: open a repository. */
  onOpen: () => void;
  /** The New button: make a new repository. */
  onInit: () => void;
  /** The Clone button: clone a repository. */
  onClone: () => void;
  /** Opens Settings; with none, the Settings button is left out. */
  onSettings?: () => void;
  /** Opens the command palette (also its shortcut, ⌘K or Ctrl+K). */
  onPalette?: () => void;
};

/**
 * One tab per open repository, plus the Open, New and Clone buttons, the command
 * palette's shortcut, the notifications' bell (with how many are unread), and Settings.
 *
 * The tab list holds only tabs. One tab is in the Tab order (the active one); the arrow
 * keys, Home and End move between tabs and show the tab reached, and Delete closes the
 * focused tab. Each tab's × is for the pointer: it is left out of the Tab order and of
 * what assistive technology reads, which offers Delete instead.
 */
export function TabBar({ tabs, activeId, onActivate, onClose, onOpen, onInit, onClone, onSettings, onPalette }: Props) {
  const [open, init, clone, settings] = tabBarActions({ openRepo: onOpen, initRepo: onInit, cloneRepo: onClone, openSettings: onSettings });
  const focusable = tabs.some((t) => t.id === activeId) ? activeId : (tabs[0]?.id ?? null);

  function onKey(e: KeyboardEvent<HTMLButtonElement>, i: number) {
    if (e.key === "Delete") {
      e.preventDefault();
      onClose(tabs[i].id);
      return;
    }
    const to =
      e.key === "ArrowRight" ? (i + 1) % tabs.length
      : e.key === "ArrowLeft" ? (i - 1 + tabs.length) % tabs.length
      : e.key === "Home" ? 0
      : e.key === "End" ? tabs.length - 1
      : null;
    if (to === null) return;
    e.preventDefault();
    const list = e.currentTarget.closest("[role=tablist]");
    list?.querySelectorAll<HTMLElement>("[role=tab]")[to]?.focus();
    onActivate(tabs[to].id);
  }

  return (
    <nav className="flex h-9 shrink-0 items-stretch border-b border-line bg-surface text-sm">
      <div role="tablist" aria-label="Open repositories" className="flex min-w-0 items-stretch overflow-x-auto">
        {tabs.map((t, i) => {
          const active = t.id === activeId;
          // The ×: the palette's close of the same tab, in the same words.
          const close = closeTabAction(t.id, t.name, onClose);
          return (
            <div
              key={t.id}
              role="presentation"
              // The active tab: raised, joining the toolbar under it, with a 2 px accent line on top.
              className={`flex items-center border-t-2 border-r border-r-line ${active ? "border-t-accent bg-raised text-fg" : "border-t-transparent text-fg-muted"}`}
            >
              <button
                role="tab"
                aria-selected={active}
                aria-keyshortcuts="Delete"
                tabIndex={t.id === focusable ? 0 : -1}
                title={oneLine(t.path)}
                className="flex max-w-48 min-w-0 items-center gap-1.5 py-1 pr-1 pl-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
                onClick={() => onActivate(t.id)}
                onKeyDown={(e) => onKey(e, i)}
              >
                <RepoIcon className="shrink-0" />
                <span className="truncate">{oneLine(t.name)}</span>
              </button>
              <button
                aria-label={oneLine(close.label)}
                aria-hidden="true"
                tabIndex={-1}
                title={oneLine(close.label)}
                className="px-2 py-1 hover:text-fg"
                onClick={close.run}
              >
                ×
              </button>
            </div>
          );
        })}
      </div>
      {[open, init, clone].map((a) => (
        <button key={a.id} className="px-3 text-fg-muted hover:text-fg" onClick={() => a.run()}>
          {a.short ?? a.label}
        </button>
      ))}
      {onPalette && (
        <button
          aria-label="Command palette"
          aria-keyshortcuts={isMac() ? "Meta+K" : "Control+K"}
          title={`Command palette (${keyLabel("K")})`}
          className={`ml-auto ${CORNER_BUTTON} gap-1.5 px-2.5`}
          onClick={onPalette}
        >
          <SearchIcon className="size-[18px] shrink-0" />
          <span className="rounded-sm border border-border px-1 text-sm leading-none">{keyLabel("K")}</span>
        </button>
      )}
      <Bell first={!onPalette} />
      {settings && (
        <button
          aria-label={settings.label}
          title={settings.title}
          className={`${CORNER_BUTTON} px-2.5`}
          onClick={() => settings.run()}
        >
          <SettingsIcon className="size-[18px] shrink-0" />
        </button>
      )}
    </nav>
  );
}

/**
 * The bell: opens and closes the inbox. A count on it says how many notifications are
 * unread; its name says it too (`Notifications, 2 unread`).
 */
function Bell({ first }: { first: boolean }) {
  const unread = useNotifications().filter((n) => n.unread).length;
  const open = useInboxOpen();
  return (
    <button
      {...{ [INBOX_TOGGLE]: "" }}
      aria-label={unread > 0 ? `Notifications, ${unread} unread` : "Notifications"}
      aria-expanded={open}
      aria-haspopup="dialog"
      title="Notifications"
      className={`relative ${first ? "ml-auto " : ""}${CORNER_BUTTON} px-2.5`}
      onClick={toggleInbox}
    >
      <BellIcon className="size-[18px] shrink-0" />
      {unread > 0 && (
        <span
          aria-hidden="true"
          className="absolute top-1 right-1 min-w-4 rounded-full bg-accent px-1 text-center text-[10px] leading-4 font-semibold text-bg"
        >
          {unread > 99 ? "99+" : unread}
        </span>
      )}
    </button>
  );
}
