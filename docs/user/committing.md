# Committing

You commit what is staged.
The commit box sits under the lists of [working changes](working-changes.md).

## Make a commit

1. Stage the changes you want in the commit.
2. Type a one-line summary in the **Summary** field.
3. Optionally, type more in the **Description** field.
4. Choose **Commit**.

GitPerseus sends the summary, then a blank line and the description when there is one.
Git's hooks run as they do on the command line.
Your Git setting `commit.cleanup` applies.
Signing applies when your Git setup signs commits.

When the commit is made, both fields empty and the graph selects the new commit.

**Commit** stays disabled until it can work.
Its tooltip says why:

- "Stage changes first"
- "Write a message first"

Pressing Enter in **Summary** moves to **Description**.
No key makes the commit: you always choose **Commit**.

## The summary counter

A counter beside the summary shows how many of 72 characters are left.
Past 72 it goes below zero and turns red.
An emoji, and some other characters, count as two.
GitPerseus never refuses a long summary.
72 characters is the length Git's tools show in full.

## Paste a whole message

If you paste text of several lines into **Summary** while **Description** is empty, GitPerseus
splits it.
The first line becomes the summary, and the rest the description.

## Your draft is kept

The message you are writing is kept for each tab while it is open.
It survives selecting a commit in the graph and switching tabs.
It is gone when you close the tab.

When you undo a commit, its message comes back into the box if both fields are empty.
Anything you had already written stays.

## Amend the last commit

1. Tick **Amend last commit**.
   If the box is empty, it fills with the last commit's message.
2. Change the message, stage more changes, or both.
3. Choose **Amend**.

Amending needs only a summary: you can reword the last commit with nothing staged.

With no commit yet, ticking the box shows "There is no commit to amend yet." and unticks it.

You can also start an amend with **Amend last commit…** in the menu of HEAD's commit, or from the
[command palette](command-palette.md).

Amend and commit can be undone with ⌘Z (Ctrl+Z on Windows and Linux).
See [Undo](undo.md).

## When a commit fails

A failed commit keeps both fields.
Git's output shows in the notification.

- "The commit message is empty; write a message first."
  Write a summary.
  Lines that Git treats as comments do not count.
- "Nothing is staged to commit; stage changes first."
  Stage at least one change.
- "The commit was refused, most likely by a hook; see its output."
  Read the hook's output in the notification, fix the cause, and commit again.
- "git commit failed: " followed by Git's own reason.
  Read Git's reason.

When Git has no name or email for you, the message is:
"Git does not know who you are. Set your name and email with
`git config --global user.name "Your Name"` and `git config --global user.email you@example.com`,
then commit again."
Run those two commands in the [terminal](terminal.md) with your own name and email.

When signing cannot ask for your key's passphrase, the message adds "Install a graphical pinentry
(for example pinentry-mac) to sign commits from GitPerseus."

If you see "The commit was made, but HEAD could not be read.", the commit exists.
Look at the graph before you commit again.
