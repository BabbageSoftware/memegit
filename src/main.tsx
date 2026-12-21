import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { markFirstFrame } from "./measure/measure";
import "./styles/theme.css";

// Follows the system theme; the graph redraws when `data-theme` changes.
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
const applyTheme = () => (document.documentElement.dataset.theme = darkQuery.matches ? "dark" : "light");
applyTheme();
darkQuery.addEventListener("change", applyTheme);

/** Reports the first frame once the first render has committed and been presented. */
function Root() {
  useEffect(() => {
    markFirstFrame();
  }, []);
  return <App />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
