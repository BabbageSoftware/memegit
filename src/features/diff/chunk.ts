/**
 * Everything loaded with the editors' code, as one chunk (`editorChunk.ts` loads this
 * module on first use): the diff editor and the text editor (`DiffEditor.tsx`, the door to
 * CodeMirror) and what only they use: the conflict editor's blocks, bar, switch and side
 * panes (`ConflictWorkbench.tsx`).
 */
export { default, TextEditor } from "./DiffEditor";
export { ConflictWorkbench, ViewSwitch } from "../conflicts/ConflictWorkbench";
