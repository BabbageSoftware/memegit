/**
 * New versions of GitPerseus, from the project's GitHub releases (`src-tauri/src/updates.rs`).
 *
 * `startUpdates` runs once the app has started. The first time (`auto_update` still null
 * in the settings) it asks, in a notice that stays until answered, whether updates install
 * automatically; a notice closed without an answer asks again at the next start. Then it
 * looks for a new version at once and every {@link CHECK_EVERY_MS}:
 *
 * - updates install automatically: the new version is downloaded in the background and
 *   installed when GitPerseus quits; a notice says so and offers `Restart now`.
 * - otherwise: a notice says a new version is available and offers `Update now`. It stays
 *   until dismissed, and every later look raises it again while the version is still new,
 *   so the person is reminded.
 *
 * A failed look is only logged: being offline is not worth a notice. A failed download or
 * install is reported.
 */
import { commands, type Settings, type UpdateFound } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { addNotification } from "../notify/store";

/** Time between looks for a new version: six hours. */
export const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;

/** The timer of the next look, while updates are started. */
let timer: ReturnType<typeof setInterval> | null = null;
/** The version already downloaded to install at quit, so a later look does not say it again. */
let ready: string | null = null;

/** The first start's question, in a notice that stays until one of its buttons is pressed. */
function askOnce(): void {
  const choose = (on: boolean) => (dismiss: () => void) => {
    dismiss();
    commands.settingsSetAutoUpdate(on).then(
      () => void look(),
      (e) => notifyError(toCoreError(e)),
    );
  };
  addNotification({
    kind: "info",
    message: "Install new versions of GitPerseus automatically? They download in the background and install when you quit GitPerseus. You can change this in Settings.",
    detail: null,
    action: { label: "Install automatically", repoId: null, run: choose(true) },
    also: { label: "Ask me first", repoId: null, run: choose(false) },
    leaves: false,
    inStatusBar: false,
  });
}

/** Installs the version found now; the app then restarts. A failure is reported. */
function installNow(dismiss: () => void): void {
  dismiss();
  commands.updateInstall().then(
    () => {},
    (e) => notifyError(toCoreError(e)),
  );
}

/** Says `found` is ready and installs when GitPerseus quits, offering a restart now. */
function sayReady(found: UpdateFound): void {
  addNotification({
    kind: "info",
    message: `GitPerseus ${found.version} is ready. It installs when you quit GitPerseus.`,
    detail: found.notes ?? null,
    action: { label: "Restart now", repoId: null, run: installNow },
    leaves: false,
    inStatusBar: false,
  });
}

/** Reminds that `found` is available, offering to install it now. */
function remind(found: UpdateFound): void {
  addNotification({
    kind: "info",
    message: `GitPerseus ${found.version} is available. You have ${found.current_version}.`,
    detail: found.notes ?? null,
    action: { label: "Update now", repoId: null, run: installNow },
    leaves: false,
    inStatusBar: false,
  });
}

/**
 * Looks for a new version once and acts on it as the file's opening comment says, with the
 * settings' answer as it is now. Resolves when done; never rejects.
 */
export async function look(): Promise<void> {
  let found: UpdateFound | null | undefined;
  let automatic: boolean;
  try {
    found = await commands.updateCheck();
    if (!found) return;
    automatic = (await commands.settingsGet()).auto_update === true;
  } catch (e) {
    console.warn("perseus: could not look for a new version:", toCoreError(e).message);
    return;
  }
  if (!automatic) {
    remind(found);
    return;
  }
  if (ready === found.version) return;
  try {
    await commands.updateDownload();
  } catch (e) {
    notifyError(toCoreError(e));
    return;
  }
  ready = found.version;
  sayReady(found);
}

/**
 * Starts updates once the app has started: the first start's question when it has not been
 * answered, then a look now and every {@link CHECK_EVERY_MS}. A second call does nothing.
 */
export function startUpdates(): void {
  if (timer !== null) return;
  timer = setInterval(() => void look(), CHECK_EVERY_MS);
  void askIfUnanswered();
  void look();
}

/** The launch's one settings read (`main.tsx`), handed in by `readUpdateAnswer`. */
let launchRead: Promise<Settings> | null = null;

/** Keeps the launch's settings read, from which `startUpdates` learns whether to ask the first start's question. */
export function readUpdateAnswer(read: Promise<Settings>): void {
  launchRead = read;
  // Its failure is told by the theme's reader.
  read.catch(() => {});
}

/** Asks the first start's question when the launch's settings have no answer yet; a failed read asks nothing. */
async function askIfUnanswered(): Promise<void> {
  try {
    // Null only from a core that has never been answered; a test's stand-in leaves it out.
    if (launchRead && (await launchRead)?.auto_update === null) askOnce();
  } catch {
    // The next start asks again.
  }
}

/** Stops the timer and forgets what was downloaded; for tests. */
export function stopUpdatesForTests(): void {
  if (timer !== null) clearInterval(timer);
  timer = null;
  ready = null;
  launchRead = null;
}
