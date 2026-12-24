/**
 * Everything loaded with the editors' code, as one chunk (`editorChunk.ts` loads this
 * module on first use): the diff editor and the text editor (`DiffEditor.tsx`, the door to
 * CodeMirror) and what only they use: the conflict editor's blocks, its part of the bar and
 * its side panes (`ConflictWorkbench.tsx`), and the blocks' marker test, which `Save and
 * mark resolved` uses to ask first while any marker line is left.
 */
export { default, TextEditor } from "./DiffEditor";
export { ConflictWorkbench } from "../conflicts/ConflictWorkbench";
export { hasMarkerLine } from "../conflicts/blocks";
