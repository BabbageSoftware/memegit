# The project

Where GitPerseus stands, and the projects it is built on.

## Status

GitPerseus is at version 0.2.5. Releases are on [GitHub](https://github.com/BabbageSoftware/perseus/releases); you can also build it from source.
The Windows installer is not signed. The Mac app is signed ad hoc (no Apple certificate) and is not
notarised.

| Platform | Support |
| --- | --- |
| macOS 13.3 or later | Supported. |
| Linux | Does not build. The core's platform module stops the build: "GitPerseus: Linux is not ported yet". |
| Windows 10 or 11 (x64) | Supported: an installer is on each release. [Building on Windows](develop/windows.md) says what a Windows build needs. |

## Acknowledgements

GitPerseus stands on these projects:

- [Git](https://git-scm.com), which GitPerseus runs for its writes.
- [Tauri](https://tauri.app), the window and the bridge between the interface and the core.
- [gitoxide](https://github.com/GitoxideLabs/gitoxide) (`gix`), which reads repositories
  in-process.
- [React](https://react.dev), the interface.
- [CodeMirror](https://codemirror.net), the diff and conflict editors.
- [xterm.js](https://xtermjs.org), the terminal.
- [tree-sitter](https://tree-sitter.github.io/tree-sitter/), the parsers behind automatic
  resolution.
- [weave](https://github.com/Ataraxy-Labs/weave), the syntax-aware three-way merge behind
  automatic resolution.
