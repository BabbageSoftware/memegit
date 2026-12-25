/**
 * The core's command templates (`preview_templates`), asked for at start and kept, so an
 * action row can show the Git command it runs without asking the core. Asked again when
 * the palette opens and none are held (the first read failed); the palette re-renders
 * when they arrive.
 */
import { useSyncExternalStore } from "react";
import { commands, type CoreError, type PreviewKey } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

/** The templates by write variant; null until a read has succeeded. */
let templates: ReadonlyMap<PreviewKey, string> | null = null;
/** A `preview_templates` request is on its way, so a second is not sent. */
let asking = false;
/** The renders following `usePreviews`, told when the templates arrive. */
const listeners = new Set<() => void>();

/** Asks for the templates unless they are held or on their way; a failure is reported. */
export function loadPreviews(report: (e: CoreError) => void): void {
  if (templates || asking) return;
  asking = true;
  commands.previewTemplates().then(
    (list) => {
      asking = false;
      templates = new Map(list.map((t) => [t.key, t.template]));
      for (const l of [...listeners]) l();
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

/** The templates held now, re-rendering when they arrive. */
export function usePreviews(): ReadonlyMap<PreviewKey, string> | null {
  return useSyncExternalStore(subscribe, () => templates);
}

/** One subscribe for every render: subscribed once while mounted, not every render. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Tests only: forgets the templates, as at start. */
export function resetPreviewsForTests(): void {
  templates = null;
  asking = false;
}
