/**
 * The profile button, at the right end of the toolbar (design Part 2): `Sign in` when no
 * GitHub account is connected, which opens the Connect dialog; the account's login when
 * one is (through `oneLine`), which opens the settings at the GitHub section. Its group is
 * named `GitHub account`.
 *
 * It shows the account the interface already holds (`account.ts`) and asks the core
 * nothing to be drawn. Until something has read the account (nothing does at launch) it
 * says `Sign in`; pressed then, it reads the account once and goes where the answer says.
 * With sign-in not set up in this build, `Sign in` opens the settings, which say so.
 */
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { appContext } from "../actions/context";
import { AccountIcon } from "../icons/icons";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { knownAccount, tellAccount, useKnownAccount, type KnownAccount } from "./account";
import { openConnect } from "./connect";
import { askToShowGithubSection } from "./GithubSection";

export const SIGN_IN = "Sign in";

const button =
  "flex min-w-12 max-w-40 flex-col items-center justify-center gap-1 rounded px-1.5 py-1 text-fg-muted hover:bg-surface hover:text-fg";

/** Where a press goes for account `a`. */
function go(a: KnownAccount): void {
  if (a.connected || !a.setUp) {
    askToShowGithubSection();
    appContext()?.openSettings();
  } else {
    openConnect();
  }
}

function press(): void {
  const a = knownAccount();
  if (a !== null) return go(a);
  commands.githubStatus().then(
    (s) => {
      tellAccount(s);
      const now = knownAccount();
      if (now !== null) go(now);
    },
    (e) => notifyError(toCoreError(e)),
  );
}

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
