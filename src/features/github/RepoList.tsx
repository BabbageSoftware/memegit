/**
 * The signed-in person's GitHub repositories as a list to take one from, shared by the
 * repository picker (`Choose a repository`) and the `GitHub` tab of `Add a remote`: one
 * listing, one filter, one choice of address form.
 *
 * The list is the core's, kept there for the session: showing the list asks the core to
 * start listing (`githubReposStart(false)`), which answers at once with the list it
 * already has, if any, and asks GitHub nothing more. Pages are read from the core as they
 * arrive (`githubReposRead(from)`, every `POLL_MS` while loading), so lines appear while
 * the rest are coming and the filter works all along. `Refresh` (drawn by the surface,
 * through `heading`) and `Retry` ask the core for a new list. Going away stops a listing
 * still loading, by its id.
 *
 * Under the list, always: a repository may be missing because its organisation has not
 * approved GitPerseus, with `Grant access on GitHub`, which asks the core to open GitPerseus's
 * access page on GitHub (the core builds the address).
 *
 * The filter narrows by any part of `owner/name`, in memory. Only the lines in view are in
 * the document (`FileList`), so a thousand cost the same as twenty. The `SSH` / `HTTPS`
 * switch is remembered until the app quits. Names are shown as plain text on one line, as
 * every name from outside is. A repository taken is handed over with the address the app
 * builds for it from its two names (`addressOf`).
 *
 * How a line is taken (`take`):
 * - `pick` (the picker): the first line shown is chosen until another is; the arrow keys
 *   move the choice, Enter or a double-click takes it; a new filter puts the choice back on
 *   the first line. No key goes past the list (Enter there would send the dialog beneath).
 * - `select` (Add remote's tab): none is chosen until a line is clicked or an arrow key
 *   moves onto one, and that choice is taken at once, as is a change of address form while
 *   one is chosen. A filter that hides the chosen line drops the choice (`onTake(null)`), as
 *   the picker drops its choice on a new filter: what is taken is always a line in view.
 *   Enter is left to the form around.
 *
 * With `related` (a repository with a GitHub remote), the core is asked once, when the list
 * is first shown, for the repositories related to it (`githubRelated`: the one it was forked
 * from, marked `parent`, then its forks), shown first under `Related`, the filter narrowing
 * them too. With none the group is absent; a failure is a notice, and the list works on
 * without the group. A listing that ends failed is told to `onFailed`; its failure replaces
 * the person's own lines, under the Related group, which stays.
 */
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { commands, type ListedRepo, type ListState, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { FILE_ROW_HEIGHT, FileList } from "../changes/FileList";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { openAppAccess } from "./access";
import { GRANT_ACCESS, MISSING_REPOSITORY } from "./sentences";

/** How often the list reads the core while pages are still coming. */
export const POLL_MS = 150;

/**
 * Always under the list: why a repository the person expects may be missing, followed by
 * a link-styled `Grant access on GitHub` that opens GitPerseus's access page on GitHub.
 */
export const HELP = MISSING_REPOSITORY;
/** The button after `HELP` (the sentence `sentences.ts` keeps). */
export { GRANT_ACCESS };
/** Under the list when the core stopped listing at 1,000. */
export const TRUNCATED = "Showing the first 1,000. Type the address for others.";
/** Said when the core's listing kept stopping underneath the list. */
export const STOPPED = "The list stopped before it was complete. Try again.";

/** The address form taken addresses are given in. */
export type AddressForm = "SSH" | "HTTPS";

/** The form chosen last; kept until the app quits. */
let sessionForm: AddressForm = "SSH";

/** The address of `repo` in `form`, built from its two names. */
export function addressOf(repo: Pick<ListedRepo, "owner" | "name">, form: AddressForm): string {
  return form === "SSH" ? `git@github.com:${repo.owner}/${repo.name}.git` : `https://github.com/${repo.owner}/${repo.name}.git`;
}

/** A repository taken from the list, with the address the app built for it. */
export type Taken = { repo: ListedRepo; address: string };

/** Failures after which asking again may help. */
const RETRYABLE = new Set(["Network", "Timeout", "RateLimited", "Other"]);

/** What a surface gives the list: how a line is taken and what it draws around it. */
type Props = {
  /** How a line is taken: see the file's comment. */
  take: "pick" | "select";
  /** A repository was taken: picked (`pick`) or chosen (`select`); null when a filter hid the choice (`select`). */
  onTake: (taken: Taken | null) => void;
  /** The repository whose related repositories are shown first; none when absent. */
  related?: RepoId;
  /** Drawn above the filter, given what `Refresh` runs. */
  heading: (refresh: () => void) => ReactNode;
  /** Drawn beside the address form switch. */
  footer?: ReactNode;
  /** The filter field, for the surface to focus (the picker's first focus). */
  filterRef?: RefObject<HTMLInputElement | null>;
  /** The listing ended failed. */
  onFailed?: () => void;
  /** The list box's height class. */
  height?: string;
};

/** A line of the list: a group's heading, the gap before the person's own, or a repository. */
type Row =
  | { kind: "heading"; key: string }
  | { kind: "gap"; key: string }
  | { kind: "repo"; key: string; repo: ListedRepo; parent: boolean; at: number };

/** The repositories related to the one the list was shown for: the parent first, marked. */
type RelatedRepo = { repo: ListedRepo; parent: boolean };

/**
 * The list, its filter and the address form switch; see the header. Every name is from
 * GitHub, checked by the core for a login's or a repository name's shape, and shown
 * through `oneLine`.
 */
export function RepoList({ take, onTake, related, heading, footer, filterRef, onFailed, height = "h-72" }: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [repos, setRepos] = useState<ListedRepo[]>([]);
  const [state, setState] = useState<ListState>("Loading");
  const [filter, setFilter] = useState("");
  // The chosen line, by its key; null for none (`pick`: the first line shown).
  const [chosen, setChosen] = useState<{ key: string; repo: ListedRepo } | null>(null);
  const [form, setForm] = useState<AddressForm>(sessionForm);
  // Bumped by Refresh and Retry: the effect below starts a new listing.
  const [asked, setAsked] = useState(0);
  const [relatedRepos, setRelatedRepos] = useState<RelatedRepo[]>([]);
  const failedRef = useRef(onFailed);
  failedRef.current = onFailed;

  // Asked once, when the list is first shown.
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

  // One run of the effect follows one listing. A list mounted twice (StrictMode) has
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
    const failed = (s: ListState) => {
      setState(s);
      failedRef.current?.();
    };
    const fail = (e: unknown) => {
      // Shown in the list while it is shown; a notice once it has gone.
      if (alive) failed({ Failed: { problem: "Other", message: toCoreError(e).message } });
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
          else failed({ Failed: { problem: "Other", message: STOPPED } });
          return;
        }
        if (page.repos.length > 0) {
          const got = page.repos;
          from += got.length;
          setRepos((r) => r.concat(got));
        }
        if (typeof page.state === "object" && page.state.Failed) failed(page.state);
        else setState(page.state);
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

  const failed = typeof state === "object" ? (state.Failed ?? null) : null;
  // The repositories that can be chosen, in order (the related ones first), with their
  // lines' keys, and the lines drawn: with related ones, their heading first and a gap
  // before the person's own. The person's own listing failed: the related ones only, above
  // the failure.
  const failedNow = failed !== null;
  const { shown, keys, rows } = useMemo(() => {
    const matches = (r: ListedRepo) => filterMatches(r, filter);
    const near = relatedRepos.filter((r) => matches(r.repo));
    const own = failedNow ? [] : repos.filter(matches);
    const rows: Row[] = [];
    if (near.length > 0) {
      rows.push({ kind: "heading", key: "heading" });
      near.forEach((r, i) => rows.push({ kind: "repo", key: `related:${r.repo.owner}/${r.repo.name}`, repo: r.repo, parent: r.parent, at: i }));
      if (own.length > 0) rows.push({ kind: "gap", key: "gap" });
    }
    own.forEach((repo, i) => rows.push({ kind: "repo", key: `${repo.owner}/${repo.name}`, repo, parent: false, at: near.length + i }));
    const repoRows = rows.filter((r) => r.kind === "repo");
    return { shown: repoRows.map((r) => r.repo), keys: repoRows.map((r) => r.key), rows };
  }, [repos, relatedRepos, filter, failedNow]);
  const found = chosen === null ? -1 : keys.indexOf(chosen.key);
  // The chosen line among those shown; -1 for none.
  const at = found >= 0 ? found : take === "pick" && shown.length > 0 ? 0 : -1;

  // The chosen line stays in view.
  useEffect(() => {
    const box = scroller.current;
    if (!box || at < 0) return;
    const line = rows.findIndex((r) => r.kind === "repo" && r.at === at);
    const top = Math.max(0, line) * FILE_ROW_HEIGHT;
    if (top < box.scrollTop) box.scrollTop = top;
    else if (top + FILE_ROW_HEIGHT > box.scrollTop + box.clientHeight) box.scrollTop = top + FILE_ROW_HEIGHT - box.clientHeight;
  }, [at]);

  const takeRepo = (repo: ListedRepo | undefined, inForm = form) => {
    if (repo) onTake({ repo, address: addressOf(repo, inForm) });
  };

  /** Line `i` of those shown becomes the chosen one; in `select`, it is taken. */
  const choose = (i: number) => {
    const repo = shown[i];
    if (repo === undefined) return;
    setChosen({ key: keys[i], repo });
    if (take === "select") takeRepo(repo);
  };

  function key(e: KeyboardEvent) {
    // In the picker, a layer of its own, React passes keys on to the dialog that opened
    // it (Enter there would send that dialog): none goes past here.
    if (take === "pick") e.stopPropagation();
    // With the list replaced by its failure and no related line, nothing to move to or pick.
    if (failed !== null && shown.length === 0) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp" || (take === "pick" && e.key === "Enter")) e.preventDefault();
      return;
    }
    if (e.key === "ArrowDown") {
      if (shown.length > 0) choose(Math.min(at + 1, shown.length - 1));
    } else if (e.key === "ArrowUp") {
      if (shown.length > 0) choose(Math.max(at - 1, 0));
    } else if (e.key === "Enter" && take === "pick") takeRepo(shown[at]);
    else return;
    e.preventDefault();
  }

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
    <>
      {heading(() => setAsked((n) => n + 1))}
      <input
        ref={filterRef}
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
          if (take === "pick") setChosen(null);
          else if (chosen !== null && !filterMatches(chosen.repo, e.target.value)) {
            setChosen(null);
            onTake(null);
          }
        }}
        className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
      />
      <div ref={scroller} className={`relative ${height} overflow-y-auto rounded border border-border`}>
        <FileList
          label="Repositories"
          items={rows}
          itemKey={(row) => row.key}
          scroller={scroller}
          row={(row) => {
            if (row.kind === "heading")
              return (
                // Named as a heading, so a screen reader says the lines under it are the related ones.
                <div data-testid="github-group" role="heading" aria-level={3} className="flex h-full items-end px-2 text-xs font-semibold text-fg-muted">
                  Related
                </div>
              );
            if (row.kind === "gap") return <div aria-hidden="true" className="h-full border-b border-line" />;
            const { repo: r, at: i } = row;
            return (
              <div
                data-testid="github-repo"
                aria-current={i === at ? "true" : undefined}
                onClick={() => choose(i)}
                onDoubleClick={() => (take === "pick" ? takeRepo(r) : choose(i))}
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
        {failed && (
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
        )}
      </div>
      {loading && repos.length > 0 && <p className="text-xs text-fg-muted">Loading more…</p>}
      {truncated && <p className="text-xs text-fg-muted">{TRUNCATED}</p>}
      <p className="text-xs text-fg-muted">
        {HELP}{" "}
        <button
          type="button"
          className="text-accent underline-offset-2 hover:underline focus-visible:outline-2 focus-visible:outline-accent"
          onClick={() => openAppAccess((e) => notifyError(e))}
        >
          {GRANT_ACCESS}
        </button>
      </p>
      <div className="flex items-center justify-between gap-2">
        <select
          aria-label="Address form"
          value={form}
          onChange={(e) => {
            const next = e.target.value === "HTTPS" ? "HTTPS" : "SSH";
            sessionForm = next;
            setForm(next);
            // In `select`, the chosen one is taken again in the new form, shown or not.
            if (take === "select" && chosen !== null) takeRepo(chosen.repo, next);
          }}
          className="rounded border border-border bg-bg px-2 py-1 text-xs"
        >
          <option value="SSH">SSH</option>
          <option value="HTTPS">HTTPS</option>
        </select>
        {footer}
      </div>
    </>
  );
}

/** Whether `repo` is shown under filter `filter`: any part of `owner/name`, letter case aside. */
function filterMatches(repo: ListedRepo, filter: string): boolean {
  const needle = filter.trim().toLowerCase();
  return needle === "" || `${repo.owner}/${repo.name}`.toLowerCase().includes(needle);
}

/** A failure the list does not show (a cancel, the related read) is a notice. */
function notifyErrorOf(e: unknown) {
  notifyError(toCoreError(e));
}
