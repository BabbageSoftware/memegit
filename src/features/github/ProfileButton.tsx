/**
 * The profile button, at the right end of the toolbar: `Sign in` when no
 * GitHub account is connected, which opens the Connect dialog; the account's login when
 * one is (through `oneLine`), which opens the settings at the GitHub section. Its group is
 * named `GitHub account`.
 *
 * It shows the account the interface already holds (`account.ts`) and asks the core
 * nothing to be drawn. Until something has read the account (nothing does at launch) it
 * says `Sign in`; pressed then, it reads the account once (one read at a time: presses
 * while it runs add nothing) and goes where the answer says.
 * With sign-in not set up in this build, `Sign in` opens the settings, which say so.
 */
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { appContext } from "../actions/context";
import { AccountIcon } from "../icons/icons";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { askSettingsAt, knownAccount, tellAccount, useKnownAccount, type KnownAccount } from "./account";
import { openConnect } from "./connect";

/** The button's text when no account is connected or none is known yet. */
export const SIGN_IN = "Sign in";

/** The toolbar button's look: an icon over a short text, cut at the width. */
const button =
  "flex min-w-12 max-w-40 flex-col items-center justify-center gap-1 rounded px-1.5 py-1 text-fg-muted hover:bg-surface hover:text-fg";

/** Where a press goes for account `a`. */
function go(a: KnownAccount): void {
  if (a.connected || !a.setUp) {
    // Asked only when the settings do open: a flag left behind would send the next Settings
    // opened, by any route, to GitHub.
    const app = appContext();
    if (app === null) return;
    askSettingsAt("GitHub");
    app.openSettings();
  } else {
    openConnect();
  }
}

/** The read asked for by a press while the account was unknown; presses meanwhile add none. */
let reading = false;

/** A press: goes where the known account says, or reads it once first when none is known. */
function press(): void {
  const a = knownAccount();
  if (a !== null) return go(a);
  if (reading) return;
  reading = true;
  commands.githubStatus().then(
    (s) => {
      reading = false;
      tellAccount(s);
      const now = knownAccount();
      if (now !== null) go(now);
    },
    (e) => {
      reading = false;
      notifyError(toCoreError(e));
    },
  );
}

/** The button itself; it reads nothing to be drawn. */
export function ProfileButton() {
  const account = useKnownAccount();
  const connected = account?.connected === true;
  const text = connected ? oneLine(account.login ?? "GitHub") : SIGN_IN;
  return (
    <div role="group" aria-label="GitHub account" className="flex shrink-0 items-center">
      <button type="button" className={button} title={connected ? `GitHub: ${text}. Open the GitHub settings` : "Connect to GitHub"} onClick={press}>
        <AccountIcon className="shrink-0" />
        <span className="max-w-full truncate text-[11px] leading-none">{text}</span>
      </button>
    </div>
  );
}
