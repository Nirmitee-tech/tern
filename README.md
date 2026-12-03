# Tern

A small terminal app for macOS that replaces opening VS Code, Cursor or Antigravity just to get at a project.
It does five things:

- **Several terminals, each in its own folder.** The list on the left shows every terminal with its folder,
  git branch and whatever program is running in it. The folder updates as you `cd`.
- **Saved workspaces.** A workspace is a set of terminals and the folders they are in, plus the files you had open.
  It saves itself as you work. Reopen it from the welcome screen, **File → Open recent**, or the workspace name in
  the title bar, and every terminal starts back in its folder.
- **Files button** (⌘B): the folder tree for the active terminal's project (its git repository, or its folder).
  Click a file to open it; hover a folder and click `>_` to open a terminal there.
- **Git button** (⇧⌘G): changed, staged and new files in the active terminal's repository, with a count on the button.
  Click a file to see its changes side by side.
- **Open and edit any file** in VS Code's own editor (Monaco), with syntax highlighting, search and save (⌘S).
  Files changed by another program (for example an AI agent in a terminal) reload automatically.

## Opening files from the terminal

- **⌘-click** a file path in terminal output (`src/app.ts:12:5` opens at line 12, column 5). ⌘-click also opens links.
- Run **`tern <file>`** in a Tern terminal. A file that does not exist yet opens empty and is created when you save.

## Keys

| Keys | Does |
| --- | --- |
| ⌘T | New terminal in the same folder |
| ⇧⌘T | New terminal in another folder |
| ⌘1 … ⌘9, ⇧⌘[ / ⇧⌘] | Switch terminals |
| ⌘W | Close the file or terminal you are in |
| ⌘K | Clear the terminal |
| ⌘J | Back to the terminal |
| ⌘B / ⇧⌘G | Files / Git status |
| ⌘O | Open a folder as a new workspace |
| ⇧⌘N | New window |
| ⌘= / ⌘- / ⌘0 | Text size |
| ⌥← ⌥→, ⌘← ⌘→ | Move by word / to line start and end (in the terminal) |
| ⌥⌫, ⌘⌫ | Delete word / delete to line start (in the terminal) |
| ⇧↩ | New line without running the command |

Double-click a terminal in the list to rename it.

## Build and run

Needs Node 22 and macOS.

```sh
npm install          # also fixes node-pty's spawn-helper permission (see scripts/postinstall.mjs)
npm start            # build and run
npm run dist         # build release/mac-arm64/Tern.app
cp -R release/mac-arm64/Tern.app /Applications/
```

The app is not code-signed. It runs on the Mac that built it; to run it on another Mac, sign it or remove the
quarantine flag there with `xattr -dr com.apple.quarantine /Applications/Tern.app`.

## Checks

```sh
npm run typecheck
npm test             # unit tests for git status parsing, paths and saved workspaces
npm run e2e          # drives the real app against a throwaway git repo and takes screenshots
TERN_APP=$PWD/release/mac-arm64/Tern.app/Contents/MacOS/Tern node e2e/smoke.mjs   # same, against the packaged app
```

## How it is built

Electron, with the same open-source parts VS Code uses: [xterm.js](https://xtermjs.org) for the terminal,
[node-pty](https://github.com/microsoft/node-pty) for shells and [Monaco](https://microsoft.github.io/monaco-editor/)
for the editor. Built with esbuild; no framework.

- `src/main` — windows, menu, shells (`pty.ts`), saved workspaces (`store.ts`, in
  `~/Library/Application Support/Tern/workspaces.json`), file and git access.
- `src/preload` — the small API the window may use.
- `src/renderer` — the interface: terminal list, file tree, git panel, editor, welcome screen.
- `src/shared` — pure logic shared by both sides, covered by unit tests.

A terminal's folder is read from the shell process with `lsof` after each command, so it works with any shell and
needs no shell setup. Git is read with `GIT_OPTIONAL_LOCKS=0`, so it never blocks a commit you are running.
