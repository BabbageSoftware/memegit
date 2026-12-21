import type { RepoId, RepoInfo } from "../../ipc/bindings";

type Props = {
  tabs: RepoInfo[];
  activeId: RepoId | null;
  onActivate: (id: RepoId) => void;
  onClose: (id: RepoId) => void;
  onOpen: () => void;
  onInit: () => void;
};

/** One tab per open repository, plus the Open and New buttons. */
export function TabBar({ tabs, activeId, onActivate, onClose, onOpen, onInit }: Props) {
  return (
    <nav className="flex h-9 shrink-0 items-stretch border-b border-border bg-surface text-sm">
      <div role="tablist" aria-label="Open repositories" className="flex min-w-0 items-stretch overflow-x-auto">
        {tabs.map((t) => {
          const active = t.id === activeId;
          return (
            <div
              key={t.id}
              className={`flex items-center border-r border-border ${active ? "bg-bg text-fg" : "text-fg-muted"}`}
            >
              <button
                role="tab"
                aria-selected={active}
                title={t.path}
                className="max-w-48 truncate py-1 pr-1 pl-3"
                onClick={() => onActivate(t.id)}
              >
                {t.name}
              </button>
              <button
                aria-label={`Close ${t.name}`}
                className="px-2 py-1 hover:text-fg"
                onClick={() => onClose(t.id)}
              >
                ×
              </button>
            </div>
          );
        })}
      </div>
      <button className="px-3 text-fg-muted hover:text-fg" onClick={onOpen}>
        Open…
      </button>
      <button className="px-3 text-fg-muted hover:text-fg" onClick={onInit}>
        New…
      </button>
    </nav>
  );
}

/**
 * The tab to activate after closing `closed`: unchanged unless it was the active one,
 * then the tab to its right, else to its left, else none. The core applies the same rule.
 */
export function activeAfterClose(tabs: RepoInfo[], closed: RepoId, activeId: RepoId | null): RepoId | null {
  if (closed !== activeId) return activeId;
  const i = tabs.findIndex((t) => t.id === closed);
  return (tabs[i + 1] ?? tabs[i - 1])?.id ?? null;
}
