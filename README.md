# Tern

A small, native terminal app for macOS, written in Rust, for working in the terminal instead of opening VS Code,
Cursor or Antigravity. One process, about 85 MB idle, a 22 MB app.

- **Several terminals, each in its own folder.** The list on the left shows each terminal's project, folder, git
  branch and running program. The folder follows `cd`.
- **A menu on every terminal**: click its **⋯** or right-click it for Rename, Copy path, Show in Finder,
  **Colour** (a dot by its name), group options and Close.
- **Groups**: "Group this project's terminals" puts every terminal in the same git project under one header,
  named after the project, in its own colour. You can also move a terminal to any group or start a new one.
  Click a header to collapse it, double-click to rename it, or use its ⋯ for colour, a new terminal in the group,
  Ungroup and Close. ⌘T in a grouped terminal adds the new one to the same group.
- **Saved workspaces.** Terminals, their folders, names, colours and groups, open files and layout save as you work
  and come back when you reopen Tern. Reopen older ones from the welcome screen, **File → Open recent** or the
  workspace name.
- **Files button** (⌘B): the active terminal's project tree. Hover a folder for `>_` to open a terminal there.
  - **Search** box at the top: file names and text inside files, skipping what git ignores. Click a line to open
    the file there.
  - **New file / New folder**: buttons in the panel header (in the project), or right-click a row (in that folder).
    A name like `src/new.ts` makes the folders too.
  - **Drag a file or folder onto a terminal** to type its path, escaped for the shell. In Claude Code, a dropped
    image is attached. Files dragged from Finder work the same way.
- **Git button** (⇧⌘G): changed, staged and new files, with a count. Click one for a side-by-side diff.
  - **Changes** shows them as a list or a folder tree (the button next to Refresh switches; the choice is saved).
  - **History** shows the commits of every branch with a graph, branch and tag labels and their age. Click a
    commit for the files it changed, and a file for what the commit changed in it.
- **Branch button** at the top right shows the active terminal's branch. Click it to find a branch and switch to
  it (a remote branch becomes a local branch that tracks it). If git refuses, for example because local changes
  would be overwritten, its message is shown.
- **Open and edit any file**: syntax colours, search, save (⌘S). Files changed by another program (an AI agent, a
  build) reload by themselves; if you have unsaved edits, Tern asks first.
- **⌘-click** a path in terminal output (`src/app.ts:12:5`) or a link, or run **`tern <file>`** in a terminal.

On first launch it reads workspaces saved by the earlier Electron version of Tern, so they carry over.

## Memory and CPU

Measured with `node tests/measure.mjs` on an M-series Mac. One window, three terminals. Memory is Activity
Monitor's figure (physical footprint); CPU is the share of one core.

The first version of Tern was built on Electron (removed; see the git history). Compared:

| Situation | Electron (first version) | Electron (optimised) | Native |
| --- | --- | --- | --- |
| Processes | 4 | 4 | **1** |
| Idle, three terminals | 484 MB, 2.1% | 147 MB, 1.0% | **85 MB, 0–0.5%** |
| Files, two files and a diff open (settled) | 476 MB, 5.0% | 237 MB, 1.9% | **82–117 MB, 0%** |
| A hidden terminal printing 50 lines a second | 11.2% | 4.7% | **0.4–0.8%** |
| 300,000 lines printed at once | 613 MB after | 242 MB after | **118–123 MB after, 15–16%** |
| App size | 266 MB | 266 MB | **22 MB** |

### Compared with other terminals

`node tests/compare.mjs <three folders>` runs the same work in each app: three terminals, each running Claude Code,
in a 1512×949 window; then 1,000,000 lines printed at once and 50 lines a second, in the first terminal. Memory counts
every process of the app but not the shells and programs in it. Measured 3 December 2026 on an M4 Pro, one run:

| | Tern | Terminal (macOS) | Warp |
| --- | --- | --- | --- |
| Three Claude Code sessions, idle | **111 MB, 0%** | 167 MB, 0.1% | 623 MB, 1.6% |
| 1,000,000 lines at once | **3.0 s** (108% while running), 131 MB after | 14.7 s (22%), 180 MB after | — |
| 50 lines a second | **0.6%**, 114 MB | 10.2%, 257 MB | — |
| Settled after the output tests | **118 MB** | 229 MB | — |

Warp was measured as it was in use, not restarted: four Claude Code tabs, open for 11 hours, so its figure includes
their history; its CPU is from the one 5-second slice in which its sessions were idle (3.9% while they worked).
Terminal's three sessions are three stacked windows of the same size, since scripts cannot open its tabs without
Accessibility permission.

Why it is small:

- One process, drawn on the GPU by [GPUI](https://www.gpui.rs) (the framework behind the Zed editor), with
  components from [GPUI Kit](https://gpui-kit.com). No bundled browser.
- The terminal engine is [alacritty_terminal](https://crates.io/crates/alacritty_terminal). Hidden terminals keep
  their output but are not drawn.
- A terminal's folder and running program are read with macOS system calls (`proc_pidinfo`, `tcgetpgrp`), with
  no `lsof`. The git branch is looked up only after a command finishes.
- Cursors do not blink. A blinking editor cursor kept about 100 MB of graphics memory, so both cursors are steady.

## Build

Needs Rust (`brew install rustup && rustup default stable`). The first build compiles GPUI and takes a few minutes.

```sh
cargo run                    # development
./scripts/bundle.sh --install   # build Tern.app (release, ad-hoc signed) and put it in /Applications
```

## Checks

```sh
cargo test                                   # git status parsing, paths, saved workspaces, keys
cargo build --features test-support          # adds window screenshots for the tests
node tests/smoke.mjs                         # drives the app against a throwaway git repo
node tests/tabs.mjs                          # the terminal menu, colours and groups (real clicks)
node tests/mouse.mjs                         # the mouse wheel in full-screen programs and the shell
node tests/files.mjs                         # file search, new files and folders, dragging onto a terminal
node tests/git.mjs                           # git list and tree, history, commit diffs, switching branches
node tests/compare.mjs ~/a ~/b ~/c           # memory and CPU against Terminal and a running Warp
node tests/measure.mjs target/release/tern   # memory and CPU
```

The tests talk to the app through its control socket (`~/Library/Application Support/Tern/tern.sock`). Normally it
only accepts "open this file" (used by the `tern` command). Reading state, typing and screenshots work only
when the app was started with `TERN_TEST=1`.

## Code

- `src/terminal/` — shells (`mod.rs`), drawing and input (`view.rs`), key translation (`keys.rs`), the mouse wheel
  (`mouse.rs`).
- `src/workspace.rs` — the window: terminal list, panels, editor, saving.
- `src/explorer.rs`, `src/gitpanel.rs`, `src/branches.rs`, `src/editor.rs`, `src/welcome.rs` — the panels and
  screens.
- `src/store.rs` — saved workspaces (`state.json`). `src/search.rs` — file search. `src/git.rs`, `src/paths.rs`,
  `src/procinfo.rs` — helpers.
- `src/app.rs`, `src/actions.rs` — menus, shortcuts, windows. `src/control.rs` — the control socket.

Windows support: the terminal engine and GPUI both run on Windows. The parts that are macOS-only today are reading a
terminal's folder (Windows needs the shell to report it) and the app bundle script.
