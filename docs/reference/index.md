# Reference

These pages list what crosses between GitPerseus's parts and what it keeps: the commands
the interface can call, the events the command layer sends back, the settings file, the Git
configuration keys and the environment of the Git processes it starts, and the keys and mouse
gestures the interface handles. Each list was built from a search of the code; the pages under
[../architecture/](../architecture/index.md) explain why the rules are as they are, and the
pages under [../user/](../user/index.md) explain how to use each feature.

- [commands.md](commands.md): every command registered with the interface.
- [events.md](events.md): every event the command layer sends to the interface.
- [settings.md](settings.md): the settings file, each field with its default and range, and
  what is kept elsewhere.
- [git-config.md](git-config.md): the Git configuration keys the app's code reads, writes or
  gives one command, and the environment of the Git processes it starts.
- [shortcuts.md](shortcuts.md): the keyboard shortcuts, and the mouse gestures that have no
  button.
