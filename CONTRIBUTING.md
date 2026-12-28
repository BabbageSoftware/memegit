# Contributing to GitPerseus

This page says how to build GitPerseus, what to run before a pull request, the rules a review holds
a change to, and what a bug report needs.

## Build and run

Install the [requirements](README.md#requirements), the Xcode Command Line Tools among them, then:

```sh
npm ci
npm run tauri dev
```

[docs/develop/building.md](docs/develop/building.md) has the rest: the toolchain, the dependencies,
the build profiles and what the app needs at run time. Windows is not supported yet; the port is in progress,
and [docs/develop/windows.md](docs/develop/windows.md) says how to build it on a Windows PC meanwhile.

## Before a pull request

Run the full check once, when the change is ready:

```sh
npm run check
```

It type checks the interface, checks its comments, runs the interface tests, builds the interface
and checks the size it loads at launch; on the Rust side it runs `cargo fmt --check`, clippy with
warnings as errors, the check that the third-party notices are current, and the Rust tests. While you work, run only the tests that prove the change.
What each step proves, and how to run one test, is in
[docs/develop/checks.md](docs/develop/checks.md). A change to the speed of the core passes the gates
in [docs/develop/benchmarks-and-gates.md](docs/develop/benchmarks-and-gates.md).

## What a review holds a change to

The ones that matter most (all of them: [docs/develop/conventions.md](docs/develop/conventions.md)):

- **Tests first.** New behaviour starts with a failing test. A change that must not alter
  behaviour keeps the existing tests green without changing them.
- **Comments as strong as the code.** A comment says what the code does now, no more and no less.
  Every interface file has a header, and the declarations the check names (top-level ones,
  members of exported types) have one: `npm run check:comments` fails without them.
- **The security rules are binding.**
  [docs/architecture/security.md](docs/architecture/security.md) lists each rule, why it exists
  and where it is kept. A new feature follows the rule it falls under.
- **`src/ipc/bindings.ts` is generated.** Do not edit it by hand. After changing a command or a type
  that crosses to the interface, run `npm run bindings` and commit the result.
- **`src-tauri/resources/THIRD-PARTY-NOTICES.txt` is generated.** Do not edit it by hand. After
  adding, removing or updating a dependency (a crate or an npm package), run `npm run notices`
  and commit the result.
- **Commit messages** follow [the history's form](docs/develop/conventions.md#commit-messages).

## Where to start

- [Adding a command](docs/develop/adding-a-command.md) follows a read and a write through every
  layer and ends with a checklist.
- [Adding a language to automatic resolution](docs/develop/adding-a-language.md) says where the
  languages are decided and which cases to add.

## Reporting a bug

Open an issue with:

- your macOS version and your Git version (`git --version`);
- the entry of the operation log for the command that went wrong, with its output (choose
  **Show in operation log** on the notice); read it first and remove anything private;
- the steps that lead to the problem, what you expected, and what happened.

Report a security problem privately instead, as the [README](README.md#security) says.

## Licence

By sending a contribution, you agree that it is released under the project's
[MIT License](LICENSE).
