import type { RepoId, RepoInfo } from "../../ipc/bindings";

type Props = {
  tabs: RepoInfo[];
  activeId: RepoId | null;
  onActivate: (id: RepoId) => void;
  onClose: (id: RepoId) => void;
  onOpen: () => void;
  onInit: () => void;
  onClone: () => void;
  onSettings?: () => void;
};

/** One tab per open repository, plus the Open, New and Clone buttons, and Settings. */
export function TabBar({ tabs, activeId, onActivate, onClose, onOpen, onInit, onClone, onSettings }: Props) {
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
      <button className="px-3 text-fg-muted hover:text-fg" onClick={onClone}>
        Clone…
      </button>
      {onSettings && (
        <button aria-label="Settings" title="Settings" className="ml-auto px-3 text-fg-muted hover:text-fg" onClick={onSettings}>
          ⚙
        </button>
      )}
    </nav>
  );
}

