/**
 * Whether a clamped element cuts its text: its content is taller than its box. Measured
 * after layout; `Card` asks again when the text or the card's width changes. Tests replace
 * it (`setOverflowCheck`), since jsdom lays nothing out.
 */

const measured = (el: HTMLElement) => el.scrollHeight > el.clientHeight + 1;

let check: (el: HTMLElement) => boolean = measured;

export function overflows(el: HTMLElement): boolean {
  return check(el);
}

/** Tests: answers with `fn` instead of measuring; null measures again. */
export function setOverflowCheck(fn: ((el: HTMLElement) => boolean) | null): void {
  check = fn ?? measured;
}
