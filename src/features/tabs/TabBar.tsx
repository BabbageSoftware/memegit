import type { KeyboardEvent } from "react";
import type { RepoId, RepoInfo } from "../../ipc/bindings";
import { tabBarActions } from "../actions/appActions";
import { RepoIcon, SearchIcon, SettingsIcon } from "../icons/icons";

/** The strip's right-hand icon buttons: muted until hovered, with the tabs' accent focus outline. */
const CORNER_BUTTON =
  "flex min-w-9 items-center justify-center text-fg-muted hover:bg-raised hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent";

type Props = {
  tabs: RepoInfo[];
  activeId: RepoId | null;
  onActivate: (id: RepoId) => void;
  onClose: (id: RepoId) => void;
  onOpen: () => void;
  onInit: () => void;
  onClone: () => void;
  onSettings?: () => void;
  /** Opens the command palette (also Cmd+K). */
  onPalette?: () => void;
};

/**
 * One tab per open repository, plus the Open, New and Clone buttons, the command
 * palette's ⌘K, and Settings.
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
                title={t.path}
                className="flex max-w-48 min-w-0 items-center gap-1.5 py-1 pr-1 pl-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
                onClick={() => onActivate(t.id)}
                onKeyDown={(e) => onKey(e, i)}
              >
                <RepoIcon className="shrink-0" />
                <span className="truncate">{t.name}</span>
              </button>
              <button
                aria-label={`Close ${t.name}`}
                aria-hidden="true"
                tabIndex={-1}
                title={`Close ${t.name}`}
                className="px-2 py-1 hover:text-fg"
                onClick={() => onClose(t.id)}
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
          aria-keyshortcuts="Meta+K"
          title="Command palette (⌘K)"
          className={`ml-auto ${CORNER_BUTTON} gap-1.5 px-2.5`}
          onClick={onPalette}
        >
          <SearchIcon className="size-[18px] shrink-0" />
          {/* A key cap's outline around the shortcut: a control's outline, not a divider. */}
          <span className="rounded-sm border border-border px-1 text-sm leading-none">⌘K</span>
        </button>
      )}
      {settings && (
        <button
          aria-label={settings.label}
          title={settings.title}
          className={`${onPalette ? "" : "ml-auto "}${CORNER_BUTTON} px-2.5`}
          onClick={() => settings.run()}
        >
          <SettingsIcon className="size-[18px] shrink-0" />
        </button>
      )}
    </nav>
  );
}

