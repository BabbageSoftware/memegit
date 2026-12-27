/**
 * `Choose a repository`: the signed-in person's GitHub repositories, most recently pushed
 * first, to fill the address field of the dialog it was opened from (`Change address…`,
 * Clone). Picking fills that field and closes the picker; nothing else runs.
 *
 * The list is the shared repository list (`RepoList`, taking a line by picking): its
 * listing, filter, `Related` group and address form are described there. Arrow keys move
 * the choice, Enter picks it, a double-click picks a line. `Refresh` asks the core for a new
 * list; closing stops a listing still loading, by its id.
 */
import { useId, useRef } from "react";
import type { RepoId } from "../../ipc/bindings";
import { Modal } from "../layout/Modal";
import { RepoList } from "./RepoList";

export { GRANT_ACCESS, HELP, POLL_MS, STOPPED, TRUNCATED, addressOf, type AddressForm } from "./RepoList";

/** What the picker is opened with, by `ChooseFromGithub`. */
type Props = {
  /** A repository was picked: its address in the chosen form. */
  onPick: (address: string) => void;
  /** Closes the picker without a pick: Cancel or Escape. */
  onClose: () => void;
  /** Where focus goes when the picker closes; by default, back to what had it. */
  returnFocus?: () => HTMLElement | null;
  /** The repository whose related repositories are shown first; none when absent. */
  related?: RepoId;
};

/** The picker's `Refresh` and `Cancel` buttons. */
const button = "rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent";

/** The picker dialog around the shared list; see the header. */
export function RepoPicker({ onPick, onClose, returnFocus, related }: Props) {
  const titleId = useId();
  const filterInput = useRef<HTMLInputElement>(null);

  return (
    <Modal rank="dialog" initialFocus={() => filterInput.current} onEscape={onClose} returnFocus={returnFocus}>
      {() => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex max-h-full w-full max-w-md flex-col gap-2 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <RepoList
            take="pick"
            onTake={(taken) => taken && onPick(taken.address)}
            related={related}
            filterRef={filterInput}
            heading={(refresh) => (
              <div className="flex items-center gap-2">
                <h2 id={titleId} className="flex-1 font-semibold">
                  Choose a repository
                </h2>
                <button type="button" className={button} onClick={refresh}>
                  Refresh
                </button>
              </div>
            )}
            footer={
              <button type="button" className={button} onClick={onClose}>
                Cancel
              </button>
            }
          />
        </div>
      )}
    </Modal>
  );
}
