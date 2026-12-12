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
git clone https://github.com/Nirmitee-tech/tern.git
cd tern
TERN_USER_DATA=/tmp/tern-dev cargo run
```

The first build compiles GPUI and takes a few minutes; later builds take seconds.

`TERN_USER_DATA` points Tern at its own data folder (saved workspaces and the control socket), so a development
build doesn't share state with a Tern you have installed. `TERN_FRESH=1` starts without reopening the last windows.

To build the app bundle: `./scripts/bundle.sh` (it lands in `target/app.noindex/Tern.app`; add `--install` to copy
it to /Applications, `--zip` and `--dmg` to also make the zip and the disk image a release carries, with their
checksums, and `--universal` to build one app for Apple silicon and Intel Macs, as releases are).

## How the code is laid out

| Path | What it does |
| --- | --- |
| `src/main.rs`, `src/app.rs`, `src/actions.rs` | Start-up, windows, menus and keyboard shortcuts |
| `src/workspace.rs` | A window: the terminal list or projects and tabs, groups and sections, dragging, panels, editor area, saving |
| `src/arrange.rs` | The order of terminals: keeping sections and projects together, moving dragged ones |
| `src/terminal/mod.rs` | Starting a shell in a pseudo-terminal (alacritty_terminal) |
| `src/terminal/view.rs` | Drawing a terminal, selection, scrolling, ⌘-click, dropped files |
| `src/terminal/keys.rs`, `src/terminal/mouse.rs` | Keystrokes and mouse wheel to bytes for the program |
| `src/terminal/complete.rs` | Path suggestions at the prompt: reading the typed command line, matching a folder's entries |
| `src/explorer.rs`, `src/search.rs` | The file tree, search, new files and folders |
| `src/gitpanel.rs`, `src/branches.rs`, `src/git.rs` | Git changes (stage, revert, commit, push), history graph, branch switcher, and running git |
| `src/watch.rs` | Watching a repository for changes (FSEvents), so git, diffs and files follow along |
| `src/editor.rs` | Open files and diffs |
| `src/palette.rs`, `src/format.rs` | The command palette and quick open; Format document (finding and running formatters) |
| `src/store.rs` | Saved workspaces (`state.json`) |
| `src/settings.rs`, `src/theme.rs` | `settings.json`, and the colours of the dark and light themes |
| `src/settings_page.rs` | The Settings page shown in place of the terminals |
| `src/control.rs` | The local socket used by the `tern` command and by the tests |
| `src/update.rs` | Updates from GitHub releases: checking, downloading, checking the download, replacing the app |
| `src/procinfo.rs`, `src/paths.rs`, `src/ui.rs` | Helpers |
| `bin/tern` | The `tern <file>` shell command |
| `scripts/` | `bundle.sh` builds Tern.app, `release.sh` publishes a version, `install.sh` installs the latest release |
| `Casks/tern.rb` | The Homebrew cask: this repository is also its tap |
| `packaging/chocolatey/` | The Chocolatey package for Windows, not published until Tern builds there |
| `site/` | The website (one static page), published to GitHub Pages by `.github/workflows/pages.yml` |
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
node tests/projects.mjs                      # the tabs layout: projects, tabs, ⌘T, ⌘1…⌘9, a new project, ⇧⌘N, each project's own files and panels
node tests/drag.mjs                          # dragging projects, sections and tabs, and terminals into groups, with real drags
node tests/panes.mjs                         # each project's own files and panels over a restart, from an older state.json, and as groups change
node tests/update.mjs                        # the updater against a release made on disk: offer, checksum, install, restart
node tests/paste.mjs                         # ⌘V: text, and an image as Ctrl+V for Claude Code and Codex (uses your clipboard)
node tests/gitpanel.mjs                      # the Git header: a long branch name, pull and push; reverting a folder
node tests/palette.mjs                       # ⇧⌘P and ⌘P with real keys, Format document (rustfmt), ⌘1…⌘9 and ⌥⌘1…⌥⌘9
node tests/sidebar.mjs                       # the list collapsed to project squares: real clicks, ⌘1…⌘9, both layouts, a restart
```

The end-to-end tests need Node 18 or later. Each starts its own Tern with a temporary data folder and drives it
through the control socket, so they don't touch your workspaces. A window appears while they run. Set `TERN_SHOTS`
to a folder to keep their screenshots, and `TERN_KEEP=1` to keep their temporary files.

To check the Intel build on an Apple silicon Mac, build it with `cargo build --features test-support --target
x86_64-apple-darwin` and pass `target/x86_64-apple-darwin/debug/tern` to a test: it runs under Rosetta. On macOS 27,
Rosetta can't start Apple's `/usr/bin/git` (its command line tools are arm64 only), so for tests that use git put a
`git` first in `PATH` that runs `exec arch -arm64 /usr/bin/git "$@"`.

The control socket accepts test commands only when Tern was started with `TERN_TEST=1`: `state` (what's on screen),
`type`, `key` (with `mods` such as `"cmd-shift"`), `mouse` (click, move, scroll, drag, file drop), `action`, `tab`,
`project`, `explorer`, `git`, `branch`,
`settings`, `settings_page`, `update`, `screenshot` and `quit`. They're implemented in `src/control.rs` and `test_command` in `src/workspace.rs`. A new
feature should come with a test in this style, and new logic with unit tests.

## Keep it small and fast

Low memory and CPU are the point of Tern, so a change must not make them worse without a good reason. For changes
to drawing, terminals, panels or anything that runs in the background:

```sh
cargo build --release
node tests/measure.mjs target/release/tern   # idle, files open, background output, a burst of output
```

Run it before and after your change and put both results in the pull request. `node tests/compare-ide.mjs <three folders>` compares
Tern with VS Code, Cursor and Antigravity on three projects with Claude Code in each (the README's table). `node tests/compare.mjs <three
folders>` compares Tern with Terminal and Warp on the same work.

Some things learned the hard way, all in `docs/history.md`: a blinking cursor kept about 100 MB of graphics memory;
polling `lsof` cost CPU where a system call costs nothing; work that runs on a timer should run only when its
result can be seen.

Colours come from `theme.rs` tokens (`c(theme::TEXT)`), never hex values in views, so the light theme and the
colours people set in `settings.json` reach every part of the app.

## Style

- Run `cargo fmt` (the settings are in `rustfmt.toml`). The build should have no warnings, and neither should
  `cargo clippy --features test-support --all-targets`.
- Nothing in the app panics on purpose: a release build aborts on a panic, and every terminal ends with it. Shape
  the data so the case cannot happen (a field rather than a lookup that may fail), or handle it.
- Comments say why, not what.
- Text people see is plain and short, in sentence case, and names things the way a user would.
- Keep macOS-only code in the places listed under Windows and Linux below, so porting stays possible.

## Pull requests

- One topic per pull request, with a description of what changed and why, how you tested it, and before/after
  numbers when performance could be affected.
- Small, focused commits with messages that explain the reason for the change.
- When you make a decision others will wonder about, add a line to `docs/history.md`.
- CI runs `cargo fmt --check`, `cargo test` and a release build on every pull request.

## Releasing

Installed copies of Tern update themselves from this repository's GitHub releases, so a release reaches everyone
within six hours (or at once from **Check for Updates…**). To publish one, from an up-to-date `main` with nothing
uncommitted:

```sh
scripts/release.sh 0.3.1
```

It sets the version in `Cargo.toml`, commits, tags `v0.3.1` and pushes. The Release workflow
(`.github/workflows/release.yml`) then runs the unit tests, builds one Tern.app for Apple silicon and Intel Macs
with `scripts/bundle.sh --universal --zip --dmg` and publishes `Tern-macos.zip` (for the updater, the install script
and Homebrew) and `Tern.dmg` (for the website's download button), each with its `.sha256`, as the release, with
notes from the commits since the last one. The Homebrew cask always installs the latest release, so it needs no
change.
It refuses a tag that doesn't match `Cargo.toml`. A version only ever goes up: Tern offers a release only when its
version is newer than its own.

The app is signed ad hoc. Tern's updater and `scripts/install.sh` download with curl, which doesn't quarantine
files, and the Homebrew cask clears the quarantine flag after installing, so macOS opens the app without asking.
The disk image downloaded in a browser needs **Open Anyway** in System Settings → Privacy & Security once (on
macOS 13 and 14, right-click → **Open**). Signing with a Developer ID and notarizing would remove that step.

## Windows and Linux

Tern is macOS-only today, but most of it isn't. GPUI and alacritty_terminal run on Windows and Linux. The
macOS-specific parts are:

- `src/procinfo.rs`: reading a terminal's folder and running program (`proc_pidinfo`, `tcgetpgrp`). Linux can read
  `/proc`; Windows needs the shell to report its folder.
- `src/control.rs`: a Unix socket for the `tern` command and tests (a named pipe on Windows).
- `src/terminal/mod.rs`: the shell runs on a Unix pty, `$SHELL` with `-l`, and `PATH` is joined with `:`.
- `src/update.rs`: the updater runs `curl`, `ditto`, `shasum`, `plutil` and `codesign`, and reopens the app with `open`.
- `src/app.rs`: shortcuts are `cmd-…` (`secondary-…` would be ⌘ on macOS and Ctrl elsewhere).
- `scripts/bundle.sh`: the `.app` bundle.

The Windows port is tracked in [issue #5](https://github.com/Nirmitee-tech/tern/issues/5), which lists these in
more detail. Its Chocolatey package is ready in `packaging/chocolatey`; see its README for what it expects from a
release. If you want to work on a port, comment there or open an issue so we can plan it together.

## Code of conduct

Everyone taking part is expected to follow the [code of conduct](CODE_OF_CONDUCT.md).
