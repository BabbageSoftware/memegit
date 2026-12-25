/**
 * Whether a clamped element cuts its text: its content is taller than its box. Measured
 * after layout; `Card` asks again when the text or the card's width changes. Tests replace
 * it (`setOverflowCheck`), since jsdom lays nothing out.
 */

/** The real check: content more than a pixel taller than the box. */
const measured = (el: HTMLElement) => el.scrollHeight > el.clientHeight + 1;

/** The check in use: `measured`, or a test's stand-in. */
let check: (el: HTMLElement) => boolean = measured;

/** Whether `el` cuts its text now; reads layout, so call it after layout, not per frame. */
export function overflows(el: HTMLElement): boolean {
  return check(el);
}

/** Tests: answers with `fn` instead of measuring; null measures again. */
export function setOverflowCheck(fn: ((el: HTMLElement) => boolean) | null): void {
  check = fn ?? measured;
}
