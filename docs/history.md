# How Tern was built

A record of what was built, in what order, and why. The README says what Tern does today; this file keeps the
decisions behind it, the problems hit on the way and what was left out on purpose.

## The goal

Work in the terminal and never open VS Code, Cursor or Antigravity just to look at files or git. Tern has only
the features that make that possible:

- several terminals, each tied to a folder;
- workspaces that save themselves and reopen from recents, with every terminal back in its folder;
- one button for a file browser that opens and shows any file;
- one button for git status.

Scope rule: few features. A new feature has to serve one of the four above.

## Timeline (all on 2026-12-03)

1. **Written from scratch.** Warp was the reference point for a modern terminal, but it does far more than the four
   features needed, so Tern started from an empty folder with only those.
2. **Electron version** (commit `305ef3f`). Electron with xterm.js and node-pty for terminals, Monaco for files,
   bundled by esbuild, Playwright for end-to-end tests. It worked but idled at 484 MB in 4 processes.
3. **Electron optimised.** Down to 147 MB idle and 1.0% CPU, still 4 processes and a 266 MB app.
4. **Native rewrite in Rust.** To cut memory and CPU further, with Windows support possible later. Chosen stack: GPUI (the
   framework behind the Zed editor) through GPUI Kit 0.12 and gpui-component, with alacritty_terminal 0.26 as the
   terminal engine. Result: 1 process, about 85 MB idle, 0–0.5% CPU, a 22–23 MB app.
5. **Terminal menu, colours and groups.** A ⋯ button and right-click menu on each terminal (Rename, Copy path,
   Show in Finder, Colour, group options, Close). Named groups plus a one-click "group this project's terminals".
6. **Electron removed** (commit `80e5cb5`). The Rust app moved to the repository root.
7. **Duplicate in Spotlight fixed.** The bundle script now builds into `target/app.noindex/`, which Spotlight
   skips, and `--install` copies the app into /Applications.
8. **Mouse wheel in Claude Code fixed** (details under Problems fixed).
9. **File browser: search, new files and folders, drag to terminal.** So files can be found and created
   without an editor, and dragged straight into Claude Code running in a terminal.
10. **Git: list or tree view, commit history with a graph, a branch switcher.** To match what VS Code
    shows: changed files by folder, every commit and branch, and switching branches from the top right.
11. **Compared with Warp and Terminal** (`tests/compare.mjs`): with three Claude Code sessions Tern used 111 MB,
    Terminal 167 MB and a Warp already in use 623 MB; Tern printed a million lines about 5× faster than Terminal
    and used 0.6% CPU for steady output against Terminal's 10.2%. Warp was measured as it was, not restarted.
12. **Tinted terminal rows, a light theme and a settings file.** A coloured terminal showed only a small dot, which
    was easy to miss; now its whole row is tinted. The terminal list can hide the folder, branch and running
    program lines (down to names only). Themes: dark, light, or following macOS. Everything is in one
    `settings.json`, which the settings button under the list and the View menu also change. Measured before and
    after on the same machine (three runs of `tests/measure.mjs` each): idle 80–83 MB and 0% CPU both; a hidden
    terminal printing 0.4% both; a burst 15–16% both; files open settled at 64–111 MB before and 84–111 MB after
    (that scenario swings by about 25 MB from run to run in both); binary 165 KB larger.

## Decisions and why

| Decision | Why |
| --- | --- |
| Rust + GPUI instead of Electron | One process drawn on the GPU, no bundled browser; GPUI and alacritty_terminal both run on Windows. |
| alacritty_terminal as the terminal engine | A proven engine; hidden terminals keep their output but are not drawn. |
| Read a terminal's folder with `proc_pidinfo`, its program with `tcgetpgrp` | Polling `lsof` cost CPU; system calls are nearly free. |
| Look up the git branch only after a command finishes | Avoids running git while the shell is busy. |
| Re-check the folder on every quiet pause, plus once after each command | Fixes a race where `cd` output arrived after the check (it flaked under CPU load). |
| Steady cursors (no blinking) | A blinking editor cursor kept about 100 MB of graphics memory. |
| Check open files for outside changes every 2 s, always | Agents and builds change files while the window is in the background. |
| Save to `state.json` in Application Support; import the Electron `workspaces.json` on first run | Workspaces carry over from the Electron version. |
| Control socket (`tern.sock`, mode 0600) accepts only "open this file" unless started with `TERN_TEST=1` | The `tern <file>` command needs it; typing, reading state and screenshots are test-only. |
| Find the `tern` command next to the app, or by walking up to the repo | A path baked in at build time broke after the repo moved. |
| Build the app in `target/app.noindex/` | Spotlight indexed the build copy and listed Tern twice. |
| Mouse wheel: reports to programs that ask, ↑/↓ in other full-screen programs, else scrollback | What other terminals do; Claude Code's full-screen mode scrolls its own view from wheel reports. |
| One search box for file names and text in files | Covers both "find a file" and "find where this is used" without a second panel. |
| Search with the `ignore` crate's parallel walker, skipping gitignored, binary and >1 MB files; 200 names, 1,000 lines | Same rules as ripgrep. Single-threaded on GPUI's background executor took 34 s cold on a 21,000-file folder; parallel takes under 1 s warm. |
| A dropped path is typed backslash-escaped, as a paste | Matches Terminal.app, so shells read it; as a paste, Claude Code attaches dropped images. |
| New items: header buttons create in the project, right-click creates in that folder; a name may contain folders | Few controls; `src/new.ts` covers nested folders without extra steps. |
| History lists every branch, remote branch and tag (not the stash), 300 commits at a time | "See all the commits and branches"; 300 reads in about 0.2 s on a repository with 2,500 commits. |
| Graph lanes are kept in place (no shifting) and freed slots reused; past 10 lanes they share the last, drawn faint | A real repository needed 38 lanes; folding keeps every commit's dot without a graph wider than the panel. |
| Each history row is as wide as its own lanes | A fixed width set by the widest row pushed most commit messages far right. |
| A remote branch label is left out when its local branch is on the same commit | Two labels for one branch crowded out the message; ahead/behind already shows in the panel header. |
| Branch switching runs `git switch` (`-c … --track` for a remote branch) and shows git's message on failure | Tern does not stash or force anything; git decides, and its reason is clear enough to act on. |
| After a switch, the panels and every terminal's branch label are read again | A switch from the button is not a terminal command, so nothing else would notice it. |
| A coloured terminal's whole row is tinted (16% of the colour, stronger on hover and when active) instead of a dot | The dot was easy to miss; a tint is seen at a glance and costs nothing to draw. |
| Settings in one JSON file, `settings.json` next to `state.json`, not YAML or TOML | serde_json is already in the app (no new dependency, no bigger binary) and `state.json` is JSON too. YAML would add a crate and indentation mistakes. Parsing takes microseconds, once. |
| Re-read `settings.json` only when its modification time changes: checked on the existing 2-second open-file timer, when a window comes forward, and at once when Tern saves it | No file-watcher thread and no new timer: one file-status call that rides on work already done. |
| Colours are named tokens in a table of atomics; a theme switch refills the table and redraws | A colour lookup is one load and nothing is cached per view, so switching theme costs one redraw. Colours set in `settings.json` go into the same table. |
| A menu change rewrites the whole settings file, keeping keys Tern doesn't know | The file then lists every option and its value, which documents it; plain JSON can't carry comments. |
| A settings file that isn't valid JSON is ignored (previous settings stay); other mistakes are repaired and reported | A half-typed edit never breaks the app, and the message says what to fix. |
| "Match system" follows macOS through GPUI's appearance observer; Dark and Light also set the native appearance | No polling; alerts and the file picker match the chosen theme. |
| Dim terminal text is blended a third of the way to the background (was: two-thirds brightness) | Works on a light background too. |
| Release build: thin LTO, stripped, abort on panic | Smaller, faster binary. |
| Keep macOS-only code in `procinfo.rs`, `control.rs` (Unix socket) and `scripts/bundle.sh` | Keeps the Windows port contained. |

Measure memory and CPU (`node tests/measure.mjs`) before and after changes: several obvious choices measured worse.

## Problems fixed

- node-pty `posix_spawnp failed` (Electron): its spawn-helper lacked the execute bit; fixed in postinstall.
- A terminal's folder did not update after `cd`: the race above.
- Test actions were flaky in background windows: tests call the handlers directly.
- The test mouse hook crashed through re-entrant view updates: the test socket (`src/control.rs`) now dispatches
  input at window level, outside any view update.
- `tern: command not found` after the repo moved: the baked-in path above.
- Two Terns in Spotlight: the `.noindex` build folder above.
- Scrolling in Claude Code went wrong: with `"tui": "fullscreen"` Claude Code takes the alternate screen and asks for
  mouse reports (`?1000/1002/1003/1006`). Tern did not support mouse reporting, so the wheel became ↑/↓ keys, which
  Claude Code reads as prompt-history keys. The wheel now sends wheel reports to programs that ask for them
  (`src/terminal/mouse.rs`, checked by `tests/mouse.mjs`); arrow keys remain only for programs like `less`.

- The drag test failed about one run in four: a test window behind other windows had not drawn its latest
  state, and GPUI hit-tests the pointer against the last drawn frame. The test socket now draws the window before
  sending pointer or key input and before screenshots.

## Left out on purpose

- Search across the editor tabs on the right: declined.
- The rest of what Warp does: only the four features above were wanted.

## Still open

- Windows: reading a terminal's folder needs the shell to report it there, and the app needs a Windows package.
