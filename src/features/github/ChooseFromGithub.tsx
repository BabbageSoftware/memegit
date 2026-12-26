/**
 * `Choose from GitHub…`, beside a field where a GitHub address is typed: shown while the
 * account the interface holds is connected or not known yet (`useKnownAccount`; nothing is
 * read when the dialog opens: the status read may be the session's first read of the system store),
 * unless a status read since said it cannot list repositories. Pressed while the account is
 * not known, it reads the status once (the button busy meanwhile, keeping its focus; a failed
 * read is told) and opens the picker only for a connected account that can list; otherwise
 * the button goes, and focus it held moves to the address field (`field`).
 * It opens the repository picker; a pick
 * hands the address to `onPick`, which fills the field as typing would. When the picker
 * closes the status is read again: a listing GitHub refused may have changed it. After a
 * pick, focus goes to the address field (`field`), so the next Enter confirms the dialog
 * beneath; after Cancel or Escape, back to the button. With `related` (the open repository,
 * given when it has a GitHub remote), the picker shows its `Related` group first.
 */
import { Suspense, lazy, useEffect, useRef, useState } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { tellAccount, useKnownAccount } from "./account";

// The picker is a dialog of its own: loaded when first opened, never in the first load.
const RepoPicker = lazy(() => import("./RepoPicker").then((m) => ({ default: m.RepoPicker })));

/** What the button is given by the dialog holding the address field. */
type Props = {
  /** The picked repository's address. */
  onPick: (address: string) => void;
  /** The address field the pick fills: it has the focus after a pick. */
  field?: () => HTMLElement | null;
  /** The repository whose related repositories the picker shows first; none when absent. */
  related?: RepoId;
};

/** The button and, while open, the repository picker; see the header. */
export function ChooseFromGithub({ onPick, field, related }: Props) {
  const account = useKnownAccount();
  // A status read since (after the picker closed) said the account cannot list.
  const [refused, setRefused] = useState(false);
  const canList = (account === null || account.connected) && !refused;
  const [open, setOpen] = useState(false);
  // The status read a press made while the account was not known, until it answers.
  const [checking, setChecking] = useState(false);
  const alive = useRef(true);
  const button = useRef<HTMLButtonElement>(null);
  const picked = useRef(false);

  /** Reads the status; resolves whether the account is connected and can list (false on a failure, which is told). */
  const read = (): Promise<boolean> =>
    commands.githubStatus().then(
      (s) => {
        // What the dialog learned, the profile button shows too.
        if (s) tellAccount(s);
        const able = s?.connected === true && s?.can_list === true;
        if (alive.current) {
          // The button goes: focus it held moves to the address field beside it, not to the page.
          if (!able && document.activeElement === button.current) field?.()?.focus();
          setRefused(!able);
        }
        return able;
      },
      (e) => {
        notifyError(toCoreError(e));
        return false;
      },
    );

  function press() {
    if (checking) return;
    picked.current = false;
    if (account !== null) {
      setOpen(true);
      return;
    }
    // Not known yet: the person's press may cost one read; the picker opens only if it can list.
    setChecking(true);
    void read().then((able) => {
      if (!alive.current) return;
      setChecking(false);
      if (able) setOpen(true);
    });
  }

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const close = () => {
    setOpen(false);
    read();
  };

  if (!canList && !open) return null;
  return (
    <>
      {canList && (
        <button
          ref={button}
          type="button"
          // Busy, not disabled: a disabled button would drop the focus it holds.
          aria-disabled={checking || undefined}
          aria-busy={checking || undefined}
          onClick={press}
          className="shrink-0 rounded border border-border px-2 py-1 text-xs whitespace-nowrap hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent aria-disabled:text-fg-muted aria-disabled:hover:bg-transparent"
        >
          Choose from GitHub…
        </button>
      )}
      {open && (
        <Suspense fallback={null}>
          <RepoPicker
            related={related}
            onPick={(address) => {
              picked.current = true;
              close();
              onPick(address);
            }}
            onClose={close}
            returnFocus={() =>
              picked.current ? (field?.() ?? button.current) : button.current
            }
          />
        </Suspense>
      )}
    </>
  );
}
