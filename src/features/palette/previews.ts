/**
 * The core's command templates (`preview_templates`), asked for once at start and kept,
 * so an action row can show the Git command it runs without asking the core.
 */
import { commands, type CoreError, type PreviewKey } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

let templates: ReadonlyMap<PreviewKey, string> | null = null;
let asking = false;

/** Asks for the templates unless they are held or on their way; a failure is reported. */
export function loadPreviews(report: (e: CoreError) => void): void {
  if (templates || asking) return;
  asking = true;
  commands.previewTemplates().then(
    (list) => {
      asking = false;
      templates = new Map(list.map((t) => [t.key, t.template]));
    },
    (e) => {
      asking = false;
      report(toCoreError(e));
    },
  );
}

/** The template of variant `key`; null for none, or before the templates are in. */
export function previewText(key: PreviewKey | null): string | null {
  return key === null ? null : (templates?.get(key) ?? null);
}

/** Tests only: forgets the templates, as at start. */
export function resetPreviewsForTests(): void {
  templates = null;
  asking = false;
}
