/**
 * The layout of the settings screen's sections: a section with its name as the heading,
 * and rows in a grid, the row's label in a left column, right-aligned, its control in the
 * right column with any help (muted) and error under it.
 */
import { useId, type ReactNode } from "react";

/** The muted help under a control. */
export const HELP = "text-xs text-fg-muted";

/** A row's props. */
type RowProps = {
  /** The row's name, in the left column. */
  label: string;
  /** The control the label names; without it the label is plain text (`labelId` names a group). */
  htmlFor?: string;
  /** The label's element id, for a group or control that names itself by it. */
  labelId?: string;
  /** The control, its help and its error, stacked in the right column. */
  children: ReactNode;
};

/** One row: `label` on the left (a `label` element for `htmlFor`, else plain text), `children` on the right. */
export function Row({ label, htmlFor, labelId, children }: RowProps) {
  const labelClass = "pt-1 text-right text-fg-muted";
  return (
    <div className="grid grid-cols-[13rem_minmax(0,1fr)] items-start gap-x-6">
      {htmlFor ? (
        <label id={labelId} htmlFor={htmlFor} data-row-label="" className={labelClass}>
          {label}
        </label>
      ) : (
        <span id={labelId} data-row-label="" className={labelClass}>
          {label}
        </span>
      )}
      <div className="flex min-w-0 flex-col items-start gap-1">{children}</div>
    </div>
  );
}

/** A group of rows under a smaller heading, named by it (`Branches`, `Prefixes`). */
export function RowGroup({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <div role="group" aria-labelledby={id} className="flex flex-col gap-4">
      <h3 id={id} className="text-xs font-semibold text-fg-muted">
        {title}
      </h3>
      {children}
    </div>
  );
}

/** One section of the screen: shown only while chosen; what it holds stays while hidden. */
export function Section({ title, shown, children }: { title: string; shown: boolean; children: ReactNode }) {
  const id = useId();
  return (
    <section hidden={!shown} aria-labelledby={id} className="flex max-w-3xl flex-col gap-6">
      <h2 id={id} className="text-lg font-semibold">
        {title}
      </h2>
      {children}
    </section>
  );
}
