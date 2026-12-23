# Notifications: the status bar, toasts and an inbox

The owner, 2026-12-23: "find a way to display notifications better then at the moment. Error notification is displayed at the very top. This is not good." Of five ideas the owner chose three together: "i want 2 and 1, but with 4 as well" (the status bar reports failures; toasts in the bottom-right; an inbox).

## Today

A failure is a full-width band at the top of the window, under the tabs. It pushes the whole layout down, up to five stack, and each stays until dismissed. Information (startup notices, "Undone: …", the graph's limit notes) is another band in the same place.

## What changes

Nothing a notification does moves the layout any more. No band appears at the top. There is one store of notifications and three places that show it.

### 1. Toasts, bottom-right

- A notification raises a card in the bottom-right corner, above the status bar, floating over the window. Running operations (the progress toast) keep their place; notification cards stack above them.
- An error's card stays until dismissed. An information card leaves by itself after 6 seconds; the timer waits while the pointer is over the card or focus is inside it.
- A card shows: a mark for its kind (drawn for this app: a cross for an error, a dot for information), the message, Git's output when there is some (three lines, with `Show more` / `Show less`), `Show in operation log` when the failure has a log entry, the notification's own action when it has one (`Force push…`), and `Dismiss`.
- At most three cards show. With more, a line under them says `+N more` and opens the inbox.
- Dismissing a card does not delete the notification: it stays in the inbox.
- While a dialog is open the cards stay where they are, above the dialog's backdrop, and can be dismissed by pointer. Cost: on a small window a card can cover a corner of a dialog.

### 2. The status bar

- The right end of the status bar shows the newest result: the last step's receipt, as today, or the newest unread error when that is newer (an error is not always a step: a refusal runs no command).
- A failure there carries the cross mark, the danger colour, and one short flash of its background when it arrives (no flash when the system asks for reduced motion).
- Pressing a failure opens its card upward from the status bar, the same card as the toast, also when the toast was dismissed. Pressing a receipt that succeeded opens the step in the operation log, as today.

### 3. The inbox

- A bell in the top-right corner, with the other corner buttons, drawn for this app. A count on it says how many notifications are unread; no count when none are.
- Pressing it opens a panel under it: every notification of this session, newest first, each with its time, its repository's name when it has one, the same content and buttons as its card, and `Dismiss`, which here removes it. `Clear all` empties the list. Empty: `No notifications.`
- Opening the panel marks everything read. The panel closes with Escape, with a press outside it, or with the bell.
- The palette gains `Show notifications` (id `notifications.show`).
- The inbox keeps the newest 50. It is not saved: a restart starts empty.

## Rules

- The same failure again while it is unread is not a second notification: its entry moves to the top with a count (`×2`), and its card is raised again.
- An error is announced once (`role="alert"`, on its card). Information is announced politely. The inbox list and the status bar are not live regions.
- Git's output can hold anything: message and detail are shown as text, through the same cleaning as today.
- A notification whose action no longer holds (its offer was withdrawn, its repository's tab was closed) loses the button everywhere, as today.
- The two startup notices (the login shell's environment, the missing password helper) are information that does not leave by itself; they wait in the inbox after their card is dismissed.
- Colours from the theme's tokens, both themes, text at 4.5:1. Icons drawn for this app.
- Nothing here runs on the graph's frame or on pointer moves.

## Decided without the owner

- Errors stay as cards until dismissed, information leaves after 6 seconds. Cost: three undismissed errors hold the corner.
- The inbox is a panel under the bell, not a side drawer. Cost: it covers the top-right of the graph while open.
- Not saved across restarts. Cost: yesterday's failure is only in the operation log.
- Pressing a failed receipt opens the card, not the log. Cost: one more press to reach the log (the card has the link).

## Anti-goals

A failure nobody sees. A notification that moves what the person is working on.
