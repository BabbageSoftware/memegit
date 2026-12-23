import { useEffect } from "react";
import App from "./App";
import { markFirstFrame } from "./measure/measure";
import { autoFetchAfterFirstFrame } from "./features/remotes/autoFetch";

/** Reports the first frame once the first render has committed and been presented. */
export function Root() {
  useEffect(() => {
    // Only once the first frame is marked may the first background fetch start.
    markFirstFrame().then(autoFetchAfterFirstFrame);
  }, []);
  return <App />;
}
