/**
 * `Choose from GitHub…`, beside a field where a GitHub address is typed: shown only when
 * the account the interface already holds is connected (`useKnownAccount`; nothing is read
 * when the dialog opens: the status read may be the session's first Keychain read) and no
 * status read since said it cannot list repositories. It opens the repository picker; a pick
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

type Props = {
  /** The picked repository's address. */
  onPick: (address: string) => void;
  /** The address field the pick fills: it has the focus after a pick. */
  field?: () => HTMLElement | null;
  /** The repository whose related repositories the picker shows first; none when absent. */
  related?: RepoId;
};

export function ChooseFromGithub({ onPick, field, related }: Props) {
  const account = useKnownAccount();
  // A status read since (after the picker closed) said the account cannot list.
  const [refused, setRefused] = useState(false);
  const canList = account?.connected === true && !refused;
  const [open, setOpen] = useState(false);
  const alive = useRef(true);
  const button = useRef<HTMLButtonElement>(null);
  const picked = useRef(false);

  const read = () =>
    commands.githubStatus().then(
      (s) => {
        // What the dialog learned, the profile button shows too.
        if (s) tellAccount(s);
        if (alive.current) setRefused(!(s?.connected === true && s?.can_list === true));
      },
      (e) => notifyError(toCoreError(e)),
    );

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
          onClick={() => {
            picked.current = false;
            setOpen(true);
          }}
          className="shrink-0 rounded border border-border px-2 py-1 text-xs whitespace-nowrap hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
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
