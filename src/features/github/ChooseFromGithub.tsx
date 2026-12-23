/**
 * `Choose from GitHub…`, beside a field where a GitHub address is typed: shown only when
 * the core says the sign-in is connected and can list repositories (`githubStatus`, read
 * when the dialog opens; no request to GitHub). It opens the repository picker; a pick
 * hands the address to `onPick`, which fills the field as typing would. When the picker
 * closes the status is read again: a listing GitHub refused may have changed it.
 */
import { useEffect, useRef, useState } from "react";
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { RepoPicker } from "./RepoPicker";

type Props = {
  /** The picked repository's address. */
  onPick: (address: string) => void;
};

export function ChooseFromGithub({ onPick }: Props) {
  const [canList, setCanList] = useState(false);
  const [open, setOpen] = useState(false);
  const alive = useRef(true);

  const read = () =>
    commands.githubStatus().then(
      (s) => alive.current && setCanList(s?.connected === true && s?.can_list === true),
      (e) => notifyError(toCoreError(e)),
    );

  useEffect(() => {
    alive.current = true;
    read();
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
          type="button"
          onClick={() => setOpen(true)}
          className="shrink-0 rounded border border-border px-2 py-1 text-xs whitespace-nowrap hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
        >
          Choose from GitHub…
        </button>
      )}
      {open && (
        <RepoPicker
          onPick={(address) => {
            close();
            onPick(address);
          }}
          onClose={close}
        />
      )}
    </>
  );
}
