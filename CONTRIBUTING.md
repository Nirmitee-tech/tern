# Contributing to Tern

Thanks for helping. Tern's goal is to let people keep their IDE closed: the terminal comes first, and next to it only
the parts of an IDE people really use, in an app that stays small and fast. This guide covers how to build it, how
the code is laid out, how to test a change, and what makes a change easy to accept.

## Before you start

- **Bugs**: open an issue with the steps, what you expected and what happened. A screenshot or a short recording
  helps a lot.
- **Small fixes** (typos, clear bugs, test gaps): send a pull request directly.
- **New features**: open an issue first and describe the task you still leave Tern for. Tern deliberately has few
  features; a feature fits when it saves a trip to the IDE and doesn't make the app noticeably heavier. Talking first
  saves you from building something that can't be merged.

## Build and run

You need macOS 13 or later, Apple's command line tools and Rust:

```sh
xcode-select --install
brew install rustup && rustup default stable
```

Then:

```sh
git clone https://github.com/gulshanAI/tern.git
cd tern
TERN_USER_DATA=/tmp/tern-dev cargo run
```

The first build compiles GPUI and takes a few minutes; later builds take seconds.

`TERN_USER_DATA` points Tern at its own data folder (saved workspaces and the control socket), so a development
build doesn't share state with a Tern you have installed. `TERN_FRESH=1` starts without reopening the last windows.

To build the app bundle: `./scripts/bundle.sh` (it lands in `target/app.noindex/Tern.app`; add `--install` to copy
it to /Applications).

## How the code is laid out

| Path | What it does |
| --- | --- |
| `src/main.rs`, `src/app.rs`, `src/actions.rs` | Start-up, windows, menus and keyboard shortcuts |
| `src/workspace.rs` | A window: the terminal list or projects and tabs, groups, panels, editor area, saving |
| `src/terminal/mod.rs` | Starting a shell in a pseudo-terminal (alacritty_terminal) |
| `src/terminal/view.rs` | Drawing a terminal, selection, scrolling, ⌘-click, dropped files |
| `src/terminal/keys.rs`, `src/terminal/mouse.rs` | Keystrokes and mouse wheel to bytes for the program |
| `src/terminal/complete.rs` | Path suggestions at the prompt: reading the typed command line, matching a folder's entries |
| `src/explorer.rs`, `src/search.rs` | The file tree, search, new files and folders |
| `src/gitpanel.rs`, `src/branches.rs`, `src/git.rs` | Git changes (stage, revert, commit, push), history graph, branch switcher, and running git |
| `src/watch.rs` | Watching a repository for changes (FSEvents), so git, diffs and files follow along |
| `src/editor.rs` | Open files and diffs |
| `src/store.rs` | Saved workspaces (`state.json`) |
| `src/settings.rs`, `src/theme.rs` | `settings.json`, and the colours of the dark and light themes |
| `src/settings_page.rs` | The Settings page shown in place of the terminals |
| `src/control.rs` | The local socket used by the `tern` command and by the tests |
| `src/procinfo.rs`, `src/paths.rs`, `src/ui.rs` | Helpers |
| `bin/tern` | The `tern <file>` shell command |
| `tests/` | End-to-end tests and benchmarks (Node scripts) |
| `docs/history.md` | The decision log: what was built, why, and what was tried |

Tern is built on [GPUI](https://www.gpui.rs) through [GPUI Kit](https://github.com/longbridge/gpui-kit). Read
`docs/history.md` before larger changes: it explains choices that look odd at first, such as why cursors don't blink.

## Tests

```sh
cargo test                                   # unit tests: git parsing, graph layout, search, paths, keys, store, settings
cargo build --features test-support          # a debug build the end-to-end tests drive (adds screenshots)
node tests/smoke.mjs                         # terminals, files, editor and git against a throwaway repository
node tests/tabs.mjs                          # the terminal menu, colours and groups, with real clicks
node tests/mouse.mjs                         # the mouse wheel in full-screen programs and the shell
node tests/files.mjs                         # file search, new files and folders, dragging onto a terminal
node tests/git.mjs                           # git list and tree, history, branches, live updates, stage/revert/commit/push
node tests/settings.mjs                      # tinted rows, what the list shows, the light theme, settings.json reloads, the Settings page
node tests/complete.mjs                      # Tab reaching the shell, path suggestions after cd, cat, ls
node tests/projects.mjs                      # the tabs layout: projects, tabs, ⌘T, ⌘1…⌘9, a new project, ⇧⌘N
node tests/drag.mjs                          # dragging projects, sections and tabs, and terminals into groups, with real drags
```

The end-to-end tests need Node 18 or later. Each starts its own Tern with a temporary data folder and drives it
through the control socket, so they don't touch your workspaces. A window appears while they run. Set `TERN_SHOTS`
to a folder to keep their screenshots, and `TERN_KEEP=1` to keep their temporary files.

The control socket accepts test commands only when Tern was started with `TERN_TEST=1`: `state` (what's on screen),
`type`, `key` (with `mods` such as `"cmd-shift"`), `mouse` (click, move, scroll, drag, file drop), `action`, `tab`,
`project`, `explorer`, `git`, `branch`,
`settings`, `screenshot` and `quit`. They're implemented in `src/control.rs` and `test_command` in `src/workspace.rs`. A new
feature should come with a test in this style, and new logic with unit tests.

## Keep it small and fast

Low memory and CPU are the point of Tern, so a change must not make them worse without a good reason. For changes
to drawing, terminals, panels or anything that runs in the background:

```sh
cargo build --release
node tests/measure.mjs target/release/tern   # idle, files open, background output, a burst of output
```

Run it before and after your change and put both results in the pull request. `node tests/compare.mjs <three
folders>` compares Tern with Terminal and Warp on the same work.

Some things learned the hard way, all in `docs/history.md`: a blinking cursor kept about 100 MB of graphics memory;
polling `lsof` cost CPU where a system call costs nothing; work that runs on a timer should run only when its
result can be seen.

Colours come from `theme.rs` tokens (`c(theme::TEXT)`), never hex values in views, so the light theme and the
colours people set in `settings.json` reach every part of the app.

## Style

- Run `cargo fmt` (the settings are in `rustfmt.toml`). The build should have no warnings.
- Comments say why, not what.
- Text people see is plain and short, in sentence case, and names things the way a user would.
- Keep macOS-only code in the places listed under Windows and Linux below, so porting stays possible.

## Pull requests

- One topic per pull request, with a description of what changed and why, how you tested it, and before/after
  numbers when performance could be affected.
- Small, focused commits with messages that explain the reason for the change.
- When you make a decision others will wonder about, add a line to `docs/history.md`.
- CI runs `cargo fmt --check`, `cargo test` and a release build on every pull request.

## Windows and Linux

Tern is macOS-only today, but most of it isn't. GPUI and alacritty_terminal run on Windows and Linux. The
macOS-specific parts are:

- `src/procinfo.rs`: reading a terminal's folder and running program (`proc_pidinfo`, `tcgetpgrp`). Linux can read
  `/proc`; Windows needs the shell to report its folder.
- `src/control.rs`: a Unix socket for the `tern` command and tests (a named pipe on Windows).
- `scripts/bundle.sh`: the `.app` bundle.

If you want to work on a port, open an issue so we can plan it together.

## Code of conduct

Everyone taking part is expected to follow the [code of conduct](CODE_OF_CONDUCT.md).
