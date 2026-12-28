/**
 * The sign-in's part of the app's notices, and the Connect dialog opened from outside
 * Settings. Mounted once by the app.
 *
 * The core decides when the GitHub sign-in does not answer a run and tells it with an
 * event, at most once per repository per app run, before the run starts.
 * Each one that arrives is shown as information, whichever tab is shown, named as its
 * tab is (the inbox shows the name through `oneLine`); nothing is de-duplicated or
 * predicted here:
 * - `GithubSignInNeeded`: {@link NEEDED}, with `Connect…`;
 * - `GithubSignInBlocked`: {@link BLOCKED};
 * - `GithubSignInPushBlocked`: {@link PUSH_BLOCKED}.
 *
 * A run that fails as `SignInFailed` is told by the failure notice every operation gets
 * (`notifyError`), which offers `Connect…` for that kind.
 *
 * None of this ever raises a password dialog: the core answers a sign-in run itself.
 * Listening is not a call to the core, so nothing is asked at launch. If one of the three
 * cannot be listened to, the others are stopped too and the failure is logged.
 */
import { lazy, Suspense, useEffect } from "react";
import { events, type RepoId } from "../../ipc/bindings";
import { addNotification } from "../notify/store";
import { closeConnect, connectAction, useConnectAsk } from "./connect";

// Loaded when first opened: not part of the first paint.
const ConnectDialog = lazy(() => import("./ConnectDialog").then((m) => ({ default: m.ConnectDialog })));

/** No account connected (or no token) as an HTTPS run to `github.com` starts: offered with `Connect…`. */
export const NEEDED = "Connect to GitHub to use HTTPS without a password.";
/** The repository's own Git settings change how it connects, so the core keeps the sign-in out of its runs. */
export const BLOCKED = "This repository's own Git settings change how it connects. GitPerseus will not use your GitHub sign-in here.";
/** The repository runs its own program on push, so the core keeps the sign-in out of its pushes. */
export const PUSH_BLOCKED = "This repository runs its own program when you push. GitPerseus will not use your GitHub sign-in for pushes here.";

/**
 * Raises one sign-in notice under repository `repoId` (null: the app's); with `withConnect`
 * it offers `Connect…` and its card does not leave by itself; otherwise it leaves as
 * information does.
 */
function inform(message: string, repoId: RepoId | null, withConnect: boolean): void {
  addNotification({ kind: "info", message, detail: null, repoId, action: withConnect ? connectAction() : null, leaves: !withConnect });
}

/** Listens for the core's three sign-in events and shows the Connect dialog while asked for (`openConnect`). */
export function SignInLayer() {
  const ask = useConnectAsk();

  useEffect(() => {
    let live = true;
    const stops: (() => void)[] = [];
    const started = [
      events.githubSignInNeeded.listen(({ payload }) => inform(NEEDED, payload.id ?? null, true)),
      events.githubSignInBlocked.listen(({ payload }) => inform(BLOCKED, payload.id ?? null, false)),
      events.githubSignInPushBlocked.listen(({ payload }) => inform(PUSH_BLOCKED, payload.id ?? null, false)),
    ];
    Promise.allSettled(started).then((results) => {
      const fns = results.flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
      const failed = results.find((r): r is PromiseRejectedResult => r.status === "rejected");
      if (failed) console.error("could not listen to the sign-in's notices", failed.reason);
      if (live && !failed) stops.push(...fns);
      else fns.forEach((f) => f());
    });
    return () => {
      live = false;
      stops.forEach((s) => s());
    };
  }, []);

  if (ask === null) return null;
  return (
    <Suspense fallback={null}>
      <ConnectDialog
        onConnected={() => {
          // The dialog reads the account (its login) itself.
          closeConnect();
          ask.onConnected();
        }}
        onClose={closeConnect}
      />
    </Suspense>
  );
}
