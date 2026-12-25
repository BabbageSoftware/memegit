/**
 * The bars at the top of the three panes, named once so their lines meet across the
 * dividers. Each pane's first bar (the references' filter, the graph's search, the
 * changes' top line) is `FIRST_BAR` tall on `surface`; the second (section headings, the
 * graph's heading line, the list headings) is `SECOND_BAR` tall on `raised`. Both
 * include their 1 px `line` divider underneath.
 */

/** A pane's first bar's height, in pixels, its divider included. */
export const FIRST_BAR = 30;
/** A pane's second bar's height, in pixels, its divider included. */
export const SECOND_BAR = 26;

/** The height of the text fields in a first bar: the references' filter and the commits' search. */
export const BAR_FIELD = 22;

/**
 * The mark of a focused text field, the same on every field: the accent outline. A field
 * that carries it must not also carry `outline-none`, which sets the outline style that
 * `outline-2` reads in Tailwind 4.
 */
export const FIELD_FOCUS = "focus-visible:outline-2 focus-visible:outline-accent";

/** A text field in a first bar: on `raised`, 12 px text, square corners, the shared focus mark. */
export const BAR_FIELD_CLASS = `rounded-sm border border-border bg-raised px-2 text-xs text-fg placeholder:text-fg-muted ${FIELD_FOCUS}`;
