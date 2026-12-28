/**
 * GitPerseus never updates a submodule's working tree (the core turns `submodule.recurse` off for
 * every command that writes one), so a switch, a pull or another step that moved HEAD can leave
 * a submodule at another commit than the branch now records. The core says so at most once per
 * write, after the write's result (`SubmodulesLeftBehind`), and this raises it as information under that repository, so the
 * changes panel's row for the submodule is not taken for the person's own change.
 */
import { events } from "../../ipc/bindings";
import { addNotification } from "../notify/store";
import { oneLine } from "../oplog/text";

/** What to run, the same for one submodule or several. */
const ADVICE = 'GitPerseus does not update submodules: run "git submodule update" in the terminal.';

/** The sentence for the submodules at `paths` (repository text, shown through `oneLine`). */
export function leftBehindMessage(paths: string[]): string {
  if (paths.length === 1) return `Submodule ${oneLine(paths[0])} is not at the commit this branch records. ${ADVICE}`;
  return `${paths.length} submodules are not at the commits this branch records. ${ADVICE}`;
}

/** Listens for the core's `SubmodulesLeftBehind`. Once per run; `onError` hears a failure to listen. */
export function startSubmodulesLeftBehind(onError: (e: unknown) => void): void {
  events.submodulesLeftBehind
    .listen(({ payload }) => {
      if (payload.paths.length === 0) return;
      addNotification({ kind: "info", message: leftBehindMessage(payload.paths), detail: null, repoId: payload.id });
    })
    .catch(onError);
}
