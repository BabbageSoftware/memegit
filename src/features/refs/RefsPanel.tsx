/**
 * The references sidebar: local branches (HEAD marked, with ahead and behind counts),
 * remote branches, tags and stashes, exactly as `refs_list` returns them. Names come
 * from the repository and are rendered only as text.
 */
import { useEffect, useImperativeHandle, useRef, useState, type ReactNode, type Ref } from "react";
import { commands, type RepoId, type Refs_Serialize } from "../../ipc/bindings";

/** Height of one line of the panel; only the lines in view are in the document. */
const LINE_HEIGHT = 22;
/** Lines kept in the document beyond each edge of the view. */
const OVERSCAN = 12;
/** Assumed view height until the panel has been measured. */
const DEFAULT_VIEW = 800;

const SECTIONS = ["Local", "Remote", "Tags", "Stashes"] as const;
type SectionName = (typeof SECTIONS)[number];

/** One line's content, made only when the line is in view. */
type Line = () => ReactNode;

/** What other parts of the interface can ask of the panel. */
export type RefsHandle = {
  /** Reads the references again. */
  refresh(): void;
};

type Props = {
  repoId: RepoId;
  /** A reference was chosen: show its commit. */
  onJump: (oid: string) => void;
  onError?: (e: unknown) => void;
  ref?: Ref<RefsHandle>;
};

export function RefsPanel({ repoId, onJump, onError, ref }: Props) {
  const [refs, setRefs] = useState<Refs_Serialize | null>(null);
  const latest = useRef(0);
  const report = useRef(onError);
  report.current = onError;
  const scroller = useRef<HTMLElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [view, setView] = useState(DEFAULT_VIEW);
  const [closed, setClosed] = useState<ReadonlySet<SectionName>>(new Set());

  function refresh() {
    // Only the newest read is shown: an older reply arriving late is dropped.
    const asked = ++latest.current;
    commands.refsList(repoId).then(
      (r) => {
        if (asked === latest.current) setRefs(r);
      },
      (e) => report.current?.(e),
    );
  }

  useEffect(() => {
    setRefs(null);
    refresh();
    return () => {
      latest.current++;
    };
  }, [repoId]);

  useImperativeHandle(ref, () => ({ refresh }));

  useEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(() => setView(el.clientHeight || DEFAULT_VIEW));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);

  const sections = refs ? lines(refs, onJump) : null;
  const first = Math.max(0, Math.floor(scrollTop / LINE_HEIGHT) - OVERSCAN);
  const last = Math.ceil((scrollTop + view) / LINE_HEIGHT) + OVERSCAN;
  let at = 0;
  const groups: ReactNode[] = [];
  for (const name of SECTIONS) {
    const items = sections?.[name] ?? [];
    const open = !closed.has(name);
    const top = at;
    at += 1 + (open ? items.length : 0);
    if (!sections || at <= first || top >= last) continue;
    const shown: ReactNode[] = [];
    if (top >= first) {
      shown.push(
        <button
          key="header"
          aria-expanded={open}
          style={{ top: top * LINE_HEIGHT, height: LINE_HEIGHT }}
          className="absolute inset-x-0 flex items-center gap-1 px-3 text-left text-xs font-semibold tracking-wider text-fg-muted uppercase"
          onClick={() =>
            setClosed((c) => {
              const next = new Set(c);
              if (open) next.add(name);
              else next.delete(name);
              return next;
            })
          }
        >
          <span aria-hidden="true">{open ? "▾" : "▸"}</span>
          {name} <span className="font-normal tabular-nums">{items.length}</span>
        </button>,
      );
    }
    if (open) {
      const from = Math.max(0, first - top - 1);
      const to = Math.min(items.length, last - top - 1);
      for (let i = from; i < to; i++) {
        shown.push(
          <div key={i} style={{ top: (top + 1 + i) * LINE_HEIGHT, height: LINE_HEIGHT }} className="absolute inset-x-0">
            {items[i]()}
          </div>,
        );
      }
    }
    groups.push(
      <div key={name} role="group" aria-label={`${name} (${items.length})`}>
        {shown}
      </div>,
    );
  }

  return (
    <nav
      ref={scroller}
      aria-label="References"
      className="h-full overflow-y-auto text-sm select-none"
      onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
    >
      <div className="relative" style={{ height: at * LINE_HEIGHT }}>
        {groups}
      </div>
    </nav>
  );
}

/** Every line of every section, each drawn on demand. */
function lines(refs: Refs_Serialize, onJump: (oid: string) => void): Record<SectionName, Line[]> {
  const head = refs.head;
  const local: Line[] = [];
  if ("Detached" in head && head.Detached !== undefined) {
    const oid = head.Detached;
    local.push(() => (
      <Item current onClick={() => onJump(oid)}>
        <span className="truncate">detached at {oid.slice(0, 7)}</span>
        <HeadMark />
      </Item>
    ));
  }
  if ("Unborn" in head && head.Unborn !== undefined) {
    const name = head.Unborn;
    local.push(() => (
      <Item current>
        <span className="truncate">{name}</span>
        <span className="shrink-0 text-xs text-fg-muted">no commits</span>
        <HeadMark />
      </Item>
    ));
  }
  for (const b of refs.locals) {
    local.push(() => (
      <Item current={b.is_head} onClick={() => onJump(b.oid)} title={b.upstream ?? undefined}>
        <span className="truncate">{b.name}</span>
        {(b.ahead > 0 || b.behind > 0) && (
          <span
            className="shrink-0 text-xs text-fg-muted tabular-nums"
            title={`${b.ahead} ahead of and ${b.behind} behind ${b.upstream ?? "its upstream"}`}
          >
            {b.ahead > 0 && `↑${b.ahead}`}
            {b.ahead > 0 && b.behind > 0 && " "}
            {b.behind > 0 && `↓${b.behind}`}
          </span>
        )}
        {b.is_head && <HeadMark />}
      </Item>
    ));
  }
  return {
    Local: local,
    // A tag on something other than a commit has no commit to show.
    Remote: refs.remotes.map((r) => () => (
      <Item onClick={r.oid ? () => onJump(r.oid!) : undefined}>
        <span className="truncate">{r.name}</span>
      </Item>
    )),
    Tags: refs.tags.map((t) => () => (
      <Item onClick={t.oid ? () => onJump(t.oid!) : undefined}>
        <span className="truncate">{t.name}</span>
      </Item>
    )),
    Stashes: refs.stashes.map((st) => () => (
      <Item onClick={() => onJump(st.oid)} title={st.message}>
        <span className="shrink-0 text-fg-muted tabular-nums">{st.index}</span>
        <span className="truncate">{st.message}</span>
      </Item>
    )),
  };
}

type ItemProps = { current?: boolean; onClick?: () => void; title?: string; children: ReactNode };

/** One line; a button when choosing it does something. */
function Item({ current, onClick, title, children }: ItemProps) {
  const className = `flex h-full w-full min-w-0 items-center gap-2 pr-3 pl-6 text-left text-fg ${
    current ? "font-semibold" : ""
  }`;
  return onClick ? (
    <button
      className={`${className} hover:bg-bg`}
      aria-current={current ? "true" : undefined}
      title={title}
      onClick={onClick}
    >
      {children}
    </button>
  ) : (
    <div className={className} aria-current={current ? "true" : undefined} title={title}>
      {children}
    </div>
  );
}

function HeadMark() {
  return (
    <span className="ml-auto shrink-0 rounded-sm bg-accent px-1 text-[10px] leading-4 font-semibold text-bg">HEAD</span>
  );
}

