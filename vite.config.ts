import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { configDefaults, defineConfig } from "vitest/config";
import { buildOs } from "./src/buildOs";

// Test files that touch no DOM, and import nothing that does or that branches on whether
// a `document` or `window` exists: they run under plain node and skip jsdom's set-up per
// file. Every other test file (and any new one) runs under jsdom. A file goes here only
// when its whole import chain was read.
const nodeTests = [
  "scripts/bindings.test.ts",
  "scripts/check-bundle.test.ts",
  "scripts/check-comments.test.ts",
  "scripts/check.test.ts",
  "scripts/third-party-notices.test.ts",
  "scripts/measure-scripts.test.ts",
  "src/buildOs.test.ts",
  "src/features/changes/message.test.ts",
  "src/features/graph/limitText.test.ts",
  "src/features/graph/remoteMarks.count.test.ts",
  "src/features/graph/run.test.ts",
  "src/features/palette/match.budget.test.ts",
  "src/features/palette/match.test.ts",
  "src/features/rebase/plan.test.ts",
  "src/features/refs/branchRemotes.test.ts",
  "src/features/refs/tree.test.ts",
  "src/features/remotes/host.test.ts",
  "src/features/remotes/shownName.test.ts",
  "src/features/working/shown.test.ts",
  "src/styles/cursor.test.ts",
  "src/styles/dividers.test.ts",
  "src/styles/theme.test.ts",
];

// Tauri loads the dev server at a fixed port and shows Rust errors in the terminal.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  // The system the interface is built for (`src/buildOs.ts`), read by `src/platform.ts`.
  define: { __MG_OS__: JSON.stringify(buildOs(process.env, process.platform)) },
  clearScreen: false,
  server: { port: 5173, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/target/**"] } },
  // React in a chunk of its own, preloaded with the entry (so the initial bundle check
  // still counts it): the entry chunk stays under the 500 kB warning without another lazy
  // boundary. Rolldown's `output.codeSplitting.groups` (Vite 8's `build.rolldownOptions`).
  build: {
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [{ name: "react", test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/ }],
        },
      },
    },
  },
  test: {
    environment: "jsdom",
    // After each test the platform is macOS again (`src/test/setup.ts`).
    setupFiles: ["src/test/setup.ts"],
    // On Windows a lazily loaded chunk (the conflict editor, the palette) can take seconds
    // to arrive while every worker is busy: waits there get longer. Elsewhere the defaults.
    ...(process.platform === "win32" ? { testTimeout: 20_000 } : {}),
    projects: [
      { extends: true, test: { name: "node", environment: "node", include: nodeTests } },
      {
        extends: true,
        test: {
          name: "dom",
          exclude: [...configDefaults.exclude, ...nodeTests],
          ...(process.platform === "win32" ? { setupFiles: ["src/test/setup.ts", "src/test/setupWindows.ts"] } : {}),
        },
      },
    ],
  },
});
