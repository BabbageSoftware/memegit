/**
 * One file's diff, read-only: its path, a notice when there is no text to show or only
 * part of it, and the lines in a CodeMirror editor. The editor's code is loaded the
 * first time a diff with lines is shown, never before.
 */
import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import type { FileDiff } from "../../ipc/bindings";
import { toDocument } from "./toDocument";

type EditorModule = typeof import("./DiffEditor");

let editorModule: EditorModule | null = null;
let editorLoading: Promise<EditorModule> | null = null;

/** Loads the editor's code, once. */
function loadEditor(): Promise<EditorModule> {
  editorLoading ??= import("./DiffEditor").then(
    (m) => (editorModule = m),
    (e) => {
      editorLoading = null; // a later diff tries again
      throw e;
    },
  );
  return editorLoading;
}

/**
 * The editor, through `React.lazy`, rendered only once its code is in. Its loader then
 * hands the module over synchronously, so the editor never suspends: React holds back
 * revealing suspended content for up to 300 ms after a fallback, which would delay
 * every first diff by that much.
 */
const DiffEditor = lazy(() => {
  const loaded = editorModule;
  if (!loaded) return loadEditor();
  const now: PromiseLike<EditorModule> = { then: (use) => Promise.resolve(use!(loaded) as never) };
  return now as Promise<EditorModule>;
});

type Props = { diff: FileDiff };

export function DiffView({ diff }: Props) {
  const doc = useMemo(() => toDocument(diff), [diff]);
  const hasLines = doc.lineMeta.length > 0;
  const [editor, setEditor] = useState<"loading" | "ready" | "failed">(editorModule ? "ready" : "loading");

  useEffect(() => {
    if (!hasLines || editor !== "loading") return;
    let current = true;
    loadEditor().then(
      () => current && setEditor("ready"),
      (e) => {
        console.error("could not load the diff editor", e);
        if (current) setEditor("failed");
      },
    );
    return () => {
      current = false;
    };
  }, [hasLines, editor]);

  const body = diff.body;
  let notice: string | null = null;
  if (body === "Binary") notice = "Binary file: no line changes to show.";
  else if ("TooLarge" in body && body.TooLarge) {
    notice = `This file is too large to compare (${formatBytes(body.TooLarge.bytes)}).`;
  } else if (doc.lineMeta.length === 0) notice = "No changes to the content.";
  else if (editor === "failed") notice = "The diff editor could not be loaded. Choose the file again to retry.";
  else if (diff.truncated) notice = `Only the first ${doc.lineMeta.length.toLocaleString("en")} lines of this diff are shown.`;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex h-7 shrink-0 items-center gap-2 border-b border-border px-3 text-xs">
        {diff.old_path && diff.old_path !== diff.path && (
          <>
            <span className="truncate text-fg-muted">{diff.old_path}</span>
            <span aria-hidden="true" className="text-fg-muted">
              →
            </span>
          </>
        )}
        <span className="truncate font-medium">{diff.path}</span>
        {diff.crlf && <span className="shrink-0 text-fg-muted">CRLF</span>}
      </header>
      {notice && (
        <p role="note" className="shrink-0 border-b border-border bg-surface px-3 py-1 text-xs text-fg-muted">
          {notice}
        </p>
      )}
      {hasLines && editor === "ready" && (
        <div className="min-h-0 flex-1">
          <Suspense fallback={null}>
            <DiffEditor text={doc.text} lineMeta={doc.lineMeta} label={`Diff of ${diff.path}`} />
          </Suspense>
        </div>
      )}
    </div>
  );
}

/** Bytes as people read them, in decimal units. */
function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
  if (bytes >= 1_000) return `${(bytes / 1_000).toFixed(1)} kB`;
  return `${bytes} bytes`;
}
