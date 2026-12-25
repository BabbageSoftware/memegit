/**
 * `Set up git flow` (once set up, or naming a branch that does not exist: `Git flow
 * settings`, with `Save`): the git flow form (`FlowForm`, shared with the settings' `Git
 * flow` section) in a dialog, with `Cancel`. Mounted while open only; it closes once git flow
 * is set up. Once cancelled or withdrawn it starts no further write.
 */
import { useEffect, useId, useRef } from "react";
import { Modal } from "../layout/Modal";
import type { Workbench } from "../refs/actions";
import { FlowForm, flowSettingsMode } from "./FlowForm";

/** `bench`: the repository it sets up; `onClose`: closes the dialog (after a save, or on Cancel or Escape). */
type Props = { bench: Workbench; onClose: () => void };

/** The set up (or settings) dialog around `FlowForm`; its writes go through the form's `write` calls. */
export function FlowSetupDialog({ bench, onClose }: Props) {
  const titleId = useId();
  const productionField = useRef<HTMLSelectElement>(null);
  // Set once the dialog is gone: no further write starts, and a refusal is a notice.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);
  const close = () => {
    gone.current = true;
    onClose();
  };
  const title = flowSettingsMode(bench.refs()) ? "Git flow settings" : "Set up git flow";
  return (
    <Modal rank="dialog" initialFocus={() => productionField.current} onEscape={close}>
      {() => (
        <FlowForm
          bench={bench}
          layout="dialog"
          gone={gone}
          onSaved={close}
          onCancel={close}
          productionRef={productionField}
          formProps={{
            role: "dialog",
            "aria-modal": true,
            "aria-labelledby": titleId,
            className: "flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg",
          }}
          header={
            <h2 id={titleId} className="font-semibold">
              {title}
            </h2>
          }
        />
      )}
    </Modal>
  );
}
