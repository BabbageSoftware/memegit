/**
 * `Choose a repository`: the signed-in person's GitHub repositories, most recently pushed
 * first, to fill the address field of the dialog it was opened from (`Add remote…`,
 * `Change address…`, Clone). Picking fills that field and closes the picker; nothing else
 * runs.
 *
 * The list is the core's, kept there for the session: opening the picker asks the core
 * to start listing (`githubReposStart(false)`), which answers at once with the list it
 * already has, if any, and asks GitHub nothing more. Pages are read from the core as they
 * arrive (`githubReposRead(from)`, every `POLL_MS` while loading), so lines appear while
 * the rest are coming and the filter and Cancel work all along. `Refresh` and `Retry` ask
 * the core for a new list. Closing stops a listing still loading, by its id.
 *
 * The filter narrows by any part of `owner/name`, in memory. Arrow keys move the choice,
 * Enter picks it, a double-click picks a line. Only the lines in view are in the document
 * (`FileList`), so a thousand cost the same as twenty. The `SSH` / `HTTPS` switch is
 * remembered until the app quits. Names are shown as plain text, as every name from
 * outside is.
 *
 * Opened for a repository with a GitHub remote (`related`), the picker asks the core once,
 * when it opens, for the repositories related to it (`githubRelated`: the one it was forked
 * from, marked `parent`, then its forks) and shows them first, under `Related`, the
 * filter narrowing them too. With none the group is absent; a failure is a notice, and the
 * picker works on without the group.
 */
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands, type ListedRepo, type ListState, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { FILE_ROW_HEIGHT, FileList } from "../changes/FileList";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";

/** How often the picker reads the core while pages are still coming. */
export const POLL_MS = 150;

export const HELP = "Repositories of an organisation that has not approved memegit are not listed.";
export const TRUNCATED = "Showing the first 1,000. Type the address for others.";
/** Said when the core's listing kept stopping underneath the picker. */
export const STOPPED = "The list stopped before it was complete. Try again.";

/** The address form picked addresses are given in. */
export type AddressForm = "SSH" | "HTTPS";

/** The form chosen last; kept until the app quits. */
let sessionForm: AddressForm = "SSH";

/** The address of `repo` in `form`, built from its two names. */
export function addressOf(repo: Pick<ListedRepo, "owner" | "name">, form: AddressForm): string {
  return form === "SSH" ? `git@github.com:${repo.owner}/${repo.name}.git` : `https://github.com/${repo.owner}/${repo.name}.git`;
}

/** Failures after which asking again may help. */
const RETRYABLE = new Set(["Network", "Timeout", "RateLimited", "Other"]);

type Props = {
  /** A repository was picked: its address in the chosen form. */
  onPick: (address: string) => void;
  onClose: () => void;
  /** Where focus goes when the picker closes; by default, back to what had it. */
  returnFocus?: () => HTMLElement | null;
  /** The repository whose related repositories are shown first; none when absent. */
  related?: RepoId;
};

/** A line of the list: a group's heading, the gap before the person's own, or a repository. */
type Row =
  | { kind: "heading"; key: string }
  | { kind: "gap"; key: string }
  | { kind: "repo"; key: string; repo: ListedRepo; parent: boolean; at: number };

/** The repositories related to the one the picker was opened for: the parent first, marked. */
type RelatedRepo = { repo: ListedRepo; parent: boolean };

export function RepoPicker({ onPick, onClose, returnFocus, related }: Props) {
  const titleId = useId();
  const filterInput = useRef<HTMLInputElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const [repos, setRepos] = useState<ListedRepo[]>([]);
  const [state, setState] = useState<ListState>("Loading");
  const [filter, setFilter] = useState("");
  const [chosen, setChosen] = useState(0);
  const [form, setForm] = useState<AddressForm>(sessionForm);
  // Bumped by Refresh and Retry: the effect below starts a new listing.
  const [asked, setAsked] = useState(0);
  const [relatedRepos, setRelatedRepos] = useState<RelatedRepo[]>([]);

  // Asked once, when the picker opens.
  useEffect(() => {
    if (related === undefined) return;
    let alive = true;
    commands.githubRelated(related).then(
      (r) => {
        if (!alive) return;
        const parent = r?.parent ? [{ repo: r.parent, parent: true }] : [];
        setRelatedRepos([...parent, ...(r?.forks ?? []).map((repo) => ({ repo, parent: false }))]);
      },
      notifyErrorOf,
    );
    return () => {
      alive = false;
    };
  }, []);

  // One run of the effect follows one listing. A picker mounted twice (StrictMode) has
  // its first run's listing cancelled by that run's cleanup; the second run, finding
  // the core's listing gone, asks again and follows what the core then has.
  useEffect(() => {
    let alive = true;
    let listing: number | null = null;
    let from = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;
    // How many times this run found its listing gone and asked again.
    let restarts = 0;
    const refresh = asked > 0;
    const fail = (e: unknown) => {
      // Shown in the picker while it is open; a notice once it has closed.
      if (alive) setState({ Failed: { problem: "Other", message: toCoreError(e).message } });
      else notifyError(toCoreError(e));
    };
    const start = (fresh: boolean) =>
      commands.githubReposStart(fresh).then((id) => {
        listing = id;
        from = 0;
        if (!alive) {
          commands.githubReposCancel(id).then(() => {}, notifyErrorOf);
          return;
        }
        setRepos([]);
        read();
      }, fail);
    const read = () =>
      commands.githubReposRead(from).then((page) => {
        if (!alive) return;
        if (page.listing !== listing) {
          // The listing this run follows is gone: follow the core's, or ask again.
          if (restarts++ < 2) start(false);
          else setState({ Failed: { problem: "Other", message: STOPPED } });
          return;
        }
        if (page.repos.length > 0) {
          const got = page.repos;
          from += got.length;
          setRepos((r) => r.concat(got));
        }
        setState(page.state);
        if (page.state === "Loading") timer = setTimeout(read, POLL_MS);
      }, fail);
    setState("Loading");
    start(refresh);
    return () => {
      alive = false;
      if (timer !== null) clearTimeout(timer);
      if (listing !== null) commands.githubReposCancel(listing).then(() => {}, notifyErrorOf);
    };
  }, [asked]);

  // The repositories that can be chosen, in order (the related ones first), and the lines
  // drawn: with related ones, their heading first and a gap before the person's own.
  const { shown, rows } = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    const matches = (r: ListedRepo) => needle === "" || `${r.owner}/${r.name}`.toLowerCase().includes(needle);
    const near = relatedRepos.filter((r) => matches(r.repo));
    const own = repos.filter(matches);
    const rows: Row[] = [];
    if (near.length > 0) {
      rows.push({ kind: "heading", key: "heading" });
      near.forEach((r, i) => rows.push({ kind: "repo", key: `related:${r.repo.owner}/${r.repo.name}`, repo: r.repo, parent: r.parent, at: i }));
      if (own.length > 0) rows.push({ kind: "gap", key: "gap" });
    }
    own.forEach((repo, i) => rows.push({ kind: "repo", key: `${repo.owner}/${repo.name}`, repo, parent: false, at: near.length + i }));
    return { shown: [...near.map((r) => r.repo), ...own], rows };
  }, [repos, relatedRepos, filter]);
  const at = Math.min(chosen, Math.max(0, shown.length - 1));

  // The chosen line stays in view.
  useEffect(() => {
    const box = scroller.current;
    if (!box) return;
    const line = rows.findIndex((r) => r.kind === "repo" && r.at === at);
    const top = Math.max(0, line) * FILE_ROW_HEIGHT;
    if (top < box.scrollTop) box.scrollTop = top;
    else if (top + FILE_ROW_HEIGHT > box.scrollTop + box.clientHeight) box.scrollTop = top + FILE_ROW_HEIGHT - box.clientHeight;
  }, [at]);

  const pick = (repo: ListedRepo | undefined) => {
    if (repo) onPick(addressOf(repo, form));
  };

  function key(e: KeyboardEvent) {
    // The picker is drawn in a layer of its own, but React passes its keys on to the
    // dialog that opened it (Enter there would send that dialog): none goes past here.
    e.stopPropagation();
    // With the list replaced by its failure, no line is shown: nothing to move to or pick.
    if (failed !== null) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Enter") e.preventDefault();
      return;
    }
    if (e.key === "ArrowDown") setChosen(Math.min(at + 1, Math.max(0, shown.length - 1)));
    else if (e.key === "ArrowUp") setChosen(Math.max(at - 1, 0));
    else if (e.key === "Enter") pick(shown[at]);
    else return;
    e.preventDefault();
  }

  const failed = typeof state === "object" ? (state.Failed ?? null) : null;
  const loading = state === "Loading";
  const truncated = typeof state === "object" && state.Done?.truncated === true;
  const button = "rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent";

  let note: string | null = null;
  if (failed === null && relatedRepos.length === 0) {
    if (loading && repos.length === 0) note = "Loading repositories…";
    else if (!loading && repos.length === 0) note = "No repositories.";
    else if (shown.length === 0) note = "No repository matches.";
  } else if (failed === null && shown.length === 0) note = "No repository matches.";

  return (
    <Modal rank="dialog" initialFocus={() => filterInput.current} onEscape={onClose} returnFocus={returnFocus}>
      {() => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex max-h-full w-full max-w-md flex-col gap-2 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <div className="flex items-center gap-2">
            <h2 id={titleId} className="flex-1 font-semibold">
              Choose a repository
            </h2>
            <button type="button" className={button} onClick={() => setAsked((n) => n + 1)}>
              Refresh
            </button>
          </div>
          <input
            ref={filterInput}
            value={filter}
            aria-label="Filter repositories"
            placeholder="filter…"
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            onKeyDown={key}
            onChange={(e) => {
              setFilter(e.target.value);
              setChosen(0);
            }}
            className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
          />
          <div ref={scroller} className="relative h-72 overflow-y-auto rounded border border-border">
            {failed ? (
              <div className="flex flex-col items-start gap-2 p-2">
                <p role="alert" className="select-text text-xs break-words text-danger">
                  {failed.message}
                </p>
                {RETRYABLE.has(failed.problem) && (
                  <button type="button" className={button} onClick={() => setAsked((n) => n + 1)}>
                    Retry
                  </button>
                )}
              </div>
            ) : (
              <>
                <FileList
                  label="Repositories"
                  items={rows}
                  itemKey={(row) => row.key}
                  scroller={scroller}
                  row={(row) => {
                    if (row.kind === "heading")
                      return (
                        <div data-testid="github-group" className="flex h-full items-end px-2 text-xs font-semibold text-fg-muted">
                          Related
                        </div>
                      );
                    if (row.kind === "gap") return <div aria-hidden="true" className="h-full border-b border-line" />;
                    const { repo: r, at: i } = row;
                    return (
                      <div
                        data-testid="github-repo"
                        aria-current={i === at ? "true" : undefined}
                        onClick={() => setChosen(i)}
                        onDoubleClick={() => pick(r)}
                        className={`flex h-full cursor-default items-center gap-2 px-2 font-mono text-xs ${i === at ? "bg-surface" : ""}`}
                      >
                        <span className="min-w-0 flex-1 truncate">{oneLine(`${r.owner}/${r.name}`)}</span>
                        {row.parent && <span className="text-fg-muted">parent</span>}
                        {r.private && <span className="text-fg-muted">private</span>}
                      </div>
                    );
                  }}
                />
                {note && <p className="absolute inset-x-0 top-0 p-2 text-xs text-fg-muted">{note}</p>}
              </>
            )}
          </div>
          {loading && repos.length > 0 && <p className="text-xs text-fg-muted">Loading more…</p>}
          {truncated && <p className="text-xs text-fg-muted">{TRUNCATED}</p>}
          <p className="text-xs text-fg-muted">{HELP}</p>
          <div className="flex items-center justify-between gap-2">
            <select
              aria-label="Address form"
              value={form}
              onChange={(e) => {
                const next = e.target.value === "HTTPS" ? "HTTPS" : "SSH";
                sessionForm = next;
                setForm(next);
              }}
              className="rounded border border-border bg-bg px-2 py-1 text-xs"
            >
              <option value="SSH">SSH</option>
              <option value="HTTPS">HTTPS</option>
            </select>
            <button type="button" className={button} onClick={onClose}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}

function notifyErrorOf(e: unknown) {
  notifyError(toCoreError(e));
}
