// Runs before the first paint, as a classic script in <head> (the content security
// policy allows no inline script). The core gave the window the saved theme's
// appearance at launch (none for System), so the system colour scheme the web view
// reports is already the right one; `src/features/settings/theme.ts` takes over later.
document.documentElement.dataset.theme = window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
