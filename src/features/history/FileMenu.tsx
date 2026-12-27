/**
 * The context menu of a file in a list (the working changes, a commit's changed files):
 * `File history`. Opened by a right click on the file's row, or by the context-menu key or
 * Shift+F10 while the row has the focus (`fileMenuEvents`), and only on a file: a list's
 * heading or empty space opens nothing.
 */
import type { KeyboardEvent, MouseEvent } from "react";
import { Menu } from "../menu/Menu";
import { oneLine } from "../oplog/text";

/** A file's menu, open at a point. */
export type OpenFileMenu = {
  /** The file's repo-relative path. */
  path: string;
  /** The commit its history is read as of (a full id); null: HEAD. */
  from: string | null;
  /** Why `File history` cannot be chosen (the file is in no commit yet); null when it can. */
  disabled: string | null;
  /** Where the menu opens, in window pixels. */
  x: number;
  /** See `x`. */
  y: number;
};

/** The handlers that open a row's menu at the pointer or, from the keyboard, under the row. */
export function fileMenuEvents(open: (x: number, y: number) => void) {
  return {
    onContextMenu: (e: MouseEvent) => {
      e.preventDefault();
      open(e.clientX, e.clientY);
    },
    onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
      if (e.key !== "ContextMenu" && !(e.key === "F10" && e.shiftKey)) return;
      e.preventDefault();
      const box = e.currentTarget.getBoundingClientRect();
      open(box.left + 24, box.bottom);
    },
  };
}

/** The menu of `menu.path`, with `File history`, which runs `onFileHistory`. */
export function FileMenu({ menu, onFileHistory, onClose }: { menu: OpenFileMenu; onFileHistory: (path: string, from: string | null) => void; onClose: () => void }) {
  return (
    <Menu
      label={`File ${oneLine(menu.path)}`}
      x={menu.x}
      y={menu.y}
      items={[
        {
          label: "File history",
          disabled: menu.disabled !== null,
          title: menu.disabled ?? undefined,
          onSelect: () => onFileHistory(menu.path, menu.from),
        },
      ]}
      onClose={onClose}
    />
  );
}
