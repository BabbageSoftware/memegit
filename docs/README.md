# GitPerseus documentation

GitPerseus is a Git client for Windows and macOS. Its documentation has four parts, each for a different reader.
Start with the part that fits what you want to do.

| Part | For | What it holds |
| --- | --- | --- |
| [user/](user/index.md) | a person using the app | how to do each task in the window, what each message means and what to do next |
| [architecture/](architecture/index.md) | a developer who wants to know how the app works | the layers, how reads and writes run, the rules each part keeps and why |
| [reference/](reference/index.md) | a developer who needs one exact fact | lists built from the code: commands, events, settings, Git configuration keys, shortcuts |
| [develop/](develop/index.md) | a developer who builds, tests or changes the app | the commands to run, the checks, the benchmarks, the conventions, step-by-step guides |

## Pages to start with

For the person using the app:

- [Installing GitPerseus](user/installing.md)
- [Getting started](user/getting-started.md)
- [Conflicts](user/conflicts.md) and [Automatic conflict resolution](user/auto-resolve.md)
- [Undo](user/undo.md)
- [Troubleshooting](user/troubleshooting.md)
- [Keyboard shortcuts](reference/shortcuts.md)

For a developer:

- [The whole app on one page](architecture/index.md)
- [Security rules](architecture/security.md)
- [Writes](architecture/writes.md) and [Reads](architecture/reads.md)
- [Commands](reference/commands.md) and [Settings file](reference/settings.md)
- [Building and running](develop/building.md) and [Checks](develop/checks.md)
- [Adding a command](develop/adding-a-command.md) and
  [Adding a language to automatic resolution](develop/adding-a-language.md)

## The project

[project.md](project.md) says where GitPerseus stands (its version and the systems it runs on) and
names the projects it is built on.

## Manual checks

[smoke/](smoke/) holds the manual smoke checklists, one or more per milestone: what only the real
window can show, ticked by hand after a build.
