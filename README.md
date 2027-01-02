<p align="center">
  <img src="assets/icon.png" width="96" alt="Tern icon">
</p>

<h1 align="center">Tern: a lightweight terminal for AI coding agents</h1>

<p align="center">
  <b>Replace your IDE with your terminal.</b><br>
  Run Claude Code, Codex or aider in a terminal for each project, with the parts of an IDE you still use beside
  it: files, search, an editor, git changes, history and branches. One native macOS app: three projects take
  about 190 MB, where VS Code, Cursor and Antigravity take 2.2 to 3.6 GB. It is lighter than macOS Terminal and
  Warp too.
</p>

<p align="center">
  <a href="https://nirmitee-tech.github.io/tern/">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="#what-you-get">Features</a> ·
  <a href="#tern-vs-vs-code-cursor-and-antigravity">Compared with VS Code, Cursor and Antigravity</a> ·
  <a href="#compared-with-other-terminals">Compared with Terminal and Warp</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

![Tern with two grouped terminals for one project, a file search with highlighted matches, a running server and an open file](docs/images/files-and-search.png)

## Why Tern

AI coding agents changed where the work happens. With Claude Code, Codex or aider writing the code, most of the
day is spent in a terminal: starting the agent, answering it, and reading the files and git changes it leaves.
That is true even inside Cursor, Antigravity or VS Code.

Those editors still bring everything else: extensions, language servers, debuggers, an AI side panel and a
browser engine for every window. Most of it comes preinstalled and goes unused, and it costs memory and CPU for
every project you open. Developers work on several projects at once, so it adds up. With three projects open,
each with Claude Code in a terminal, the editors took 2.2 to 3.6 GB of memory; Tern took 189 MB.

Tern is a terminal with only the IDE parts that still matter when an agent writes the code: every terminal in
its own project folder, a file browser and search, an editor for small changes, and git changes, history and
branches, with commit and push. The file browser and git stay on the project while the shell moves around with
`cd`. The whole app is one native process drawn on the GPU, with no bundled browser. The IDE can stay closed.

With the same work open (three projects, each in its own window with Claude Code running in a terminal),
measured on an M4 Pro:

| | Memory | CPU when idle | Processes |
| --- | --- | --- | --- |
| **Tern** | **189 MB** | **0%** | **1** |
| VS Code | 2,214 MB | 5.5% | 18 |
| Cursor | 2,955 MB | 6.1% | 28 |
| Antigravity | 3,568 MB | 6.4% | 22 |

Next to other terminals, with three terminals in one window, each running Claude Code:

| | Memory | CPU when idle | 1,000,000 lines printed | 50 lines a second |
| --- | --- | --- | --- | --- |
| **Tern** | **111 MB** | **0%** | **3.0 s** | **0.6% CPU** |
| Terminal (macOS) | 167 MB | 0.1% | 14.7 s | 10.2% CPU |
| Warp | 623 MB | 1.6% | not measured | not measured |

Warp was measured as it was already in use, with four Claude Code tabs open for 11 hours, so its figure includes
their history. How both comparisons were measured, and how to run them yourself, is under
[Memory and CPU](#memory-and-cpu).

## What you get

### Terminals

- **Projects, and their terminals as tabs.** The list on the left shows your projects, each with its folder, git
  branch and running programs; the shown project's terminals are tabs above the terminal. A terminal's folder
  follows `cd`; its project, and the branch shown, stay the ones it was opened in. ⌘N adds a folder as a project,
  ⌘T adds a tab to the project you're in, in the project's folder, ⌘1 … ⌘9 pick a project and ⌥⌘1 … ⌥⌘9 its tabs.
  Right-click a project (or its **⋯**) to rename or colour it, copy its folder's path, add a terminal to it, file it
  under a section, or close its terminals. A project stays in the list when its last terminal closes, with its files
  and panel as they were and **New terminal** where the terminal was; **Close project** in the same menu takes it out.
  **Settings** (⌘, or the gear under the list) hides the lines you don't need, down to names only.
- **Projects on the left or on top.** Choose **On top** (**Settings → Projects**, or **View → Show projects**) and
  the projects become the window's first row, sharing its width equally: one takes all of it, two take half each.
  When there are too many to read, the row scrolls. The project's buttons are in the row under them, with new project,
  Focus Mode and Settings; the workspace's name is hidden, and its menu is in **File**. Everything works there as in
  the list: sections, renaming, colours, the menus and dragging.
- **Collapse the list to squares** with the button at the left of the title bar, ⌃⌘S or **View → Sidebar**. Each
  project becomes a square with its initials in its colour, and the terminals take the room. Click a square to switch to it; the shown one is filled, and a
  number says how many terminals a project has. The same keys expand it again. Each workspace remembers it.
- **Drag to sort and group.** Drag projects up and down the list, and tabs along the tab bar. Sections are named
  headings that hold projects and workspaces ("Move to section → New section…" in the menu of either): drop one on a
  section to file it there, or next to another to put it in that one's section, and drag a section to move it with
  all it holds. A tab dropped on another project moves the terminal there, and past the end of the list it becomes a
  project of its own. With the projects on top, drag them across their row the same way.
- **Workspaces: several repositories as one.** Open a VS Code workspace file (`app.code-workspace`) with ⌘O, ⌘N, a
  drop on the window or the Dock icon, Finder's **Open With** or `tern app.code-workspace`, and its folders are one
  entry of the list, with a name, a colour and a menu like a project's: every terminal of its folders as a tab, every
  folder as a row of the file tree, and every repository as a block of the Git panel, with its own branch, pull and
  push, commit box and changes. A block's clock shows that repository on its own, at its history, and the Git badge
  counts every repository's changes. Tern follows the file when it changes and never writes it: its menu opens it as
  text, and **Close workspace** takes the workspace out of the list. A `.code-workspace` file in the Files panel has
  **Open as workspace** in its menu. Folders have the names the file gives them, and ⌘P finds files in all of them.
- **Pick a workspace's repository in the title bar.** The button before the branch names the repository you are in and
  lists the others, each with its branch; pick one and the branch button is that repository's. No terminal moves and no
  branch changes. It follows you again when you go to a terminal in another repository.
- **A workspace's new terminals start where its file says.** With `terminal.integrated.cwd` in the file's settings, ⌘T
  and **+** open there, also when that is the folder above the workspace's own; such a terminal belongs to the
  workspace, not to one of its folders. Without it, Tern asks which folder to start in: ↑ ↓ and Enter, or type a few
  letters. `terminal.integrated.splitCwd` is followed too. Every other setting in the file, its tasks and its
  extensions are left to VS Code.
- **Focus Mode: only the tasks you are on.** ⌥⌘F (or the button beside the gear, or **View → Focus Mode**) swaps the
  project list for a list of tasks, empty to begin with. **Add task** asks for a title, a line or two on where it
  stands, a project (or **Open folder…** for one that isn't open) and which of its terminals the task needs. Click a
  task and its project is on screen with only those terminals as tabs; Files, Git and the editor show the whole
  project as always. ⌘E goes back to the task you were on before, the way ⌘Tab does between apps, at the tab you left.
  Click the description to change it, double-click the title, or use the task's **⋯** to pick other terminals. The
  terminals you don't see keep running, and leaving Focus Mode brings every project and terminal back. The next session
  starts empty and offers to bring the last tasks back.
- **Project colours.** Give a project (or group, or workspace) a colour and it becomes the window's accent while that project is
  shown: the cursor, the marker on the active row and tab, the Files and Git buttons, the editor's caret and buttons.
  A project with no colour uses the theme's amber. Each window follows its own project, and each project's row in the
  list keeps its own colour.
- **Each project keeps its own files and panels.** Open files, whether Files or Git is open, the file search and the
  commit message belong to the project: switching projects swaps them, and they come back with the project.
- **Several terminals in one tab.** **Split terminal** (⌘D, or the button at the end of the tab bar) adds a terminal to
  the tab you're in, in the same folder. All of the tab's terminals show at once, and a list on the right has one row for
  each: click a row or its terminal, or press ⌥⌘ and an arrow, to go to it. Drag a row up to the tab bar (or press ⇧⌘↩) to
  give that terminal a tab of its own, drag a tab into the list to add it, and drag the line between two terminals, or the
  list's left edge, to resize them. The tab takes the name of its first terminal until you double-click it to name it. ⌘W closes the terminal
  you're in, and the tab's × all of them, after asking. Tabs come back as they were after a restart, and in Focus Mode a
  task shows only its own terminals in them.
- **Tab menus and colours.** Every tab has a menu (a right-click) to rename it, copy its path, colour it (the tab is
  tinted), make its folder's terminals a project, move it to another project or close it.
- **Workspaces that save themselves.** Terminals, folders, names, groups, sections, their order, open files and layout come back when you
  reopen Tern; older workspaces are a click away in **File → Open recent**.
- **Tab completion and path suggestions.** Tab completes as your shell does. While you type an argument at the
  prompt, a list under it shows the files and folders that match, read from that folder; after `cd`, `pushd` and
  `rmdir` it lists only folders. ↑/↓ highlight an entry, Enter or Tab types it (a folder's own entries are listed
  next), Escape closes the list. After `cd` the first folder is highlighted as you type: `cd doc`, Enter, Enter takes
  you into `documents`. After other commands no entry is highlighted until you press ↓, and Enter runs the command
  as before, so `cargo test` still runs beside a `tests` folder. Programs you run (vim, Claude Code, ssh) get every
  key untouched.
- **Paths and links you can click.** Hold ⌘ over any output, Claude Code's and Codex's included, and the link under
  the pointer is underlined. ⌘-click `src/app.ts:12:5` to open the file at that line, a folder to show it in Files,
  or a web link to open it in the browser. Paths are looked for in the terminal's folder, then in the project's;
  under ssh only web links open. `tern <file>` opens a file from the shell.
- **Selecting text.** Drag a selection past the top or bottom of the terminal and it keeps scrolling while you hold
  it there; turning the wheel mid-drag grows it too. Double-click selects a word, triple-click a line.

### Files

- **Project tree** (⌘B) for the active terminal's project. Hover a folder for a button that opens a terminal there.
- **Icons** for folders and for each type of file, by its extension or its name (`package.json`, `Dockerfile`), in the
  tree, in search results and in ⌘P.
- **Search** across file names and the text inside files. It skips what git ignores, binary files and files over
  1 MB, and searched a folder of 21,000 files in under a second in testing.
- **New file and new folder**, from the panel header or by right-clicking a folder. The header's buttons create in
  the folder you selected last (or next to the selected file); click the empty part of the list to create in the
  project's folder again. `src/routes/tags.ts` creates the folders too.
- **Preview tab.** A click on a file or a search result shows it in one tab, its name in italic, that the next file
  takes over. Double-click the file or its tab, or edit it, and it stays.
- **Copy path** and **Show in Finder**: right-click a file or folder.
- **Drag a file onto a terminal** to type its path, escaped for the shell. Files dragged in from Finder work too.
  Dropped from Finder on the title bar, the tab bar or the editor, a file opens in the editor instead, and a folder
  becomes a project. The place that would take it lights up.
- **Drop files and folders on Tern's Dock icon** to open them the same way, also when Tern isn't running. So do
  `open -a Tern <file>` and, for folders and text files, Finder's **Open With**.

### Editor

- Syntax highlighting for common languages, search, and save (⌘S).
- **Click a word** and its other uses in the file are highlighted: whole words with the same capitals. Select part of a
  line and the same text is highlighted wherever it is in the file.
- **Find** (⌘F) highlights every match in the file and frames the one it is at; Enter goes to the next.
- **Fold** an object, a function or any other block with the arrow beside its first line; what closes it stays in
  sight. The arrows show while the pointer is over the line numbers. ⌥⌘[ folds the block the cursor is in and ⌥⌘]
  unfolds it; **Fold all** and **Unfold all** are in the command palette. Find and Go to definition open what they
  lead into.
- **The lines you are inside stay at the top** while you scroll: the objects around a value, or the class, the method
  and the loop around a line of code. Click one to go to it. They take a third of the editor at most.
- **A minimap**, off until you turn it on in **Settings → Text editor**: the whole file as an outline beside its text,
  a plain bar for each line, with marks where the highlighted words or Find's matches are. Click or drag in it to
  scroll.
- **The terminal on any side of it**: left, right, top or bottom, from **Settings → Text editor**, **View → Show the
  terminal** or the command palette, for every project. The button before **Remote Access** in the title bar shows the
  side, and its menu chooses another for the project you are in; **Same as Settings** undoes that. Drag the line
  between them to resize.
- **Right-click a file's tab** to show the file in Finder or in Files, copy its path (full, or relative to the project)
  or close it. Drag the tab onto a terminal to type its path.
- **A new text file** to paste into and read (**Text** in the title bar, ⌥⌘N, or **File → New text file**). It is
  untitled until you save it: ⌘S asks where, and closing it with text in it asks whether to save it first.
- Files changed on disk by another program (an agent, a formatter, a build) reload by themselves. If you have unsaved
  edits, Tern asks first.
- **Format document** (from the command palette or **File → Format document**) runs the formatter for the file's
  type on its text: rustfmt, prettier, ruff or black, gofmt, shfmt, taplo or clang-format. Tern uses the project's own
  copy (`node_modules/.bin/prettier`) or one on your shell's PATH, and says how to install it when it is missing. JSON
  and XML need nothing installed: Tern indents JSON itself when there is no prettier, and XML goes through macOS's
  xmllint. In a new file, or one of a type Tern doesn't know, it asks what to format the text as, with the likely
  format picked. Select part of a file to format only that, as whatever it is. ⌘Z takes it back, and the result stays
  unsaved until ⌘S.
- **Go to definition**: hold ⌘ over a name or an import path and it is underlined when Tern can follow it; ⌘-click
  goes there. F12 does the same from the cursor, and so does **Go to definition** in the command palette. A call or
  an imported name leads to where it is declared, in the same file or another; an import path opens its file, in the
  tab it already has. It works in JavaScript, TypeScript, Rust, Python and Go, on the text as it is on screen, saved
  or not. Tern reads the code's syntax and follows imports itself rather than running a language server, so nothing
  is indexed and nothing runs until you ask. In exchange it knows names, not types: for `user.save()` it finds a
  `save` in the project, the nearest one first, and says when there are more. A name that nothing in the file brings
  in is looked for through the project when you click, not while the pointer only moves.
- **Markdown preview**: with a `.md` file open, run **Markdown: Open preview** from the command palette, or click the
  eye above the file, to read it formatted; the same place takes you back to the source. It follows your unsaved edits
  and changes on disk. Links open files in Tern and web pages in your browser. Pictures on the web are not downloaded:
  they show as links.

### Command palette and quick open

- **⇧⌘P** opens the command palette: type part of a command's name, move with ↑ ↓ and press Enter. It lists what
  the menus do, with their shortcuts, Format document and Go to definition.
- **⌘P** finds a file in the project by name, or a terminal by its name or folder; terminals are listed first and
  marked. Enter opens the file or shows the terminal. Escape or a click outside closes either.

### Git

![The Git panel's history: a branch graph with tags and branch labels, one commit opened to show its changed file, its diff, and the branch list](docs/images/git-history.png)

- **Changes** (⇧⌘G): every changed file in one list or folder tree, with side-by-side diffs. Hover a file to
  stage it (+), unstage it (−) or revert it (asks first). In the tree, hover a folder to stage or revert everything
  in it; reverting asks first and names any new files it would delete. Write a message and click **Commit** (⌘↵) or
  **Commit & Push**. When nothing is staged, the button reads **Commit all** and commits every change. When commits
  are waiting and nothing is left to commit, a **Push** button sends them.
- **Pull and push** beside the branch at the top of the panel: **↓ 2** pulls the two commits waiting on the remote,
  **↑ 1** pushes the one made here. The numbers are checked against the remote when you press **Refresh** and when
  you switch branches, in Tern or in a terminal; Tern never fetches on its own while idle. A branch with no remote
  branch yet gets only **↑**, which publishes it. A long branch name is cut short, with the whole name in its
  tooltip. A pull or push that fails says why in a sentence, with what git printed one click away: a push the remote
  rejects because it has commits you don't offers **Pull now**, and a sign-in or a network that failed is called
  that, never a conflict. Nothing is ever forced.
- **Conflicts**: when a merge, rebase, cherry-pick or pull stops, the panel says what is under way, marks the files
  in conflict with **!** and offers **View conflicts**. A file's conflicts open in a tab with both versions labelled
  (**Current change** and **Incoming change**, with a line on which branch or commit each one is, since a rebase
  swaps them). **Accept Current**, **Accept Incoming** or **Accept Both** for each, with **Undo**, then **Save**
  writes your choices to the file, a few at a time if you like. A file one side deleted, or one that isn't text,
  says what happened and offers the ways out (**Keep file**, **Delete file**, **Use current file**, **Use incoming
  file**). Looking changes nothing: a file is staged only by **Mark as resolved** or its **+**, which asks first if
  conflict markers are left, and **Stage all** and **Commit all** leave conflicted files alone. With nothing left
  to resolve, **Finish merge** (or **Continue rebase**) goes on; **Abort** asks, then puts the branch back.
- **Live**: changes an agent, a build or a git command in a terminal makes show up within a second in the list,
  in open diffs and in the file browser, with no refresh. Paths .gitignore leaves out (such as `target/` or
  `node_modules/`) are skipped, so a build costs nothing.
- **History**: the commits of every branch with a graph, branch and tag labels, and their age. Click a commit for
  the files it changed, as a list or a folder tree like Changes, and a file for what that commit changed in it.
- **Branch switcher** at the top right: find a branch and switch to it. A remote branch becomes a local branch that
  tracks it. If git refuses, for example because your changes would be overwritten, you see git's reason.
- **Branches in worktrees**: point at a branch in that list and its button opens it in a new worktree, to work on it
  while the repository stays on its own branch. The worktree is made beside the repository
  (`backend-worktrees/my-branch`) and opens as a project with a terminal. It starts with what is committed, so without
  files git ignores such as `.env` or `node_modules/`. A branch that has a worktree opens that one. `git worktree
  remove` deletes it when you are done.

![The Git panel's changes as a folder tree, with an unstaged change open as a side-by-side diff](docs/images/git-changes.png)

### Made for AI agents in the terminal

- **The mouse works in Claude Code's and Codex's full-screen modes**: Tern sends the wheel, clicks, drags and pointer
  motion to programs that ask for them, as other terminals do. Click in the prompt to put the cursor there, drag to
  select in the agent's own view (it scrolls when you drag past the edge), and scroll its conversation with the
  wheel. Hold Shift to select with Tern instead.
- **Claude Code and Codex as a chat**: while one runs in a terminal, **Terminal | Chat** at the end of the tab bar (⌘I)
  shows the same conversation as a chat, and back. Your messages are on the right; replies have their headings, lists and
  tables, and code with a button to copy it. While the agent works, a line under the last message says so, with what it
  is doing and for how long. Each answer ends with the files it changed, also those changed by a command or by another
  agent it started, with the line and how many lines; click one for its diff. Type `/` for the agent's commands (with
  Claude Code, your own and your plugins' too): `/model` and `/resume` go on with a list to pick from, and a button in
  the message box shows the model and changes it. It is the agent in that terminal, not another one: what you write is
  typed into it, and when it asks for permission or shows a menu of its own, that part of the terminal opens in the chat
  to answer there. A message is only sent when the agent's own prompt is there to take it, so it never answers a question
  by mistake. Replies appear a paragraph or a step at a time, as the agent saves them, not word by word.
- **Hand files to an agent by dragging them**: drop a screenshot on Claude Code to attach it.
- **Background agents cost almost nothing**: terminals you aren't looking at keep running but aren't drawn.
- **See what each project is running** at a glance in the list and on its tabs.
- **See which agents are working, and which wait for you**: a dot on each terminal's tab and one per terminal on its
  project, also for projects you aren't looking at. Blue is working, orange is waiting for an answer or approval; a
  green ring is finished and a red one failed, until you look at that terminal, even if the program has ended. Claude
  Code (2.1.295 or later) and Codex say this themselves, and so can any program or script, with the
  [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status). One that says nothing
  shows nothing.

### Remote access

- **Open this Mac from your phone**: **Remote Access** at the top right slides in a panel with a QR code to scan.
  [Tether](https://tether.ahabyte.com/about) does the work, a separate program that gives your phone this Mac's
  projects, files and git, and new terminals. If you don't have it, **Install Tether** installs it with Homebrew.
- **Two ways to connect**: a **Quick link** needs no Tether account (Cloudflare gives your Mac a random address, a
  new one each time it starts), and a **Tether account** gives it an address that stays the same. Either way a login
  protects it: for a quick link you create one on your phone the first time, with the code the panel shows.
- **On until you stop it**, also after you quit Tern. A green dot on the button says so, because your Mac can then be
  reached from the internet. **Stop** asks first: it ends what runs in your phone's terminals.
- The terminals open in Tern stay in Tern; your phone gets its own. While your Mac sleeps, the link doesn't answer.

### Themes and settings

- **A Settings page** (⌘, or the gear under the project list) that takes the place of the terminals, with its
  sections listed on the left: theme, terminal font and text size, the editor's minimap, where the projects go and what
  the list shows, and the keys and mouse buttons for every action. Esc or **Back to terminals** returns.
- **Thirteen themes**, from **Settings → Appearance** or **View → Theme**: Dark, Light, Midnight (true black), High
  contrast dark and light, One Dark, Dracula, Monokai, Nord, Gruvbox Dark, Solarized Dark and Light, and GitHub Light.
  Each colours the window, the terminal and the code in the editor. **Match system** follows macOS between a dark and
  a light theme you choose.
- **One settings file** for the theme, the terminal font, where the projects go and any colour you want to
  change. See [Settings](#settings).
- **Updates in the app.** Tern looks for a new release a few seconds after it starts and every hour. When there is
  one, a card at the bottom of the window offers it (and the settings button gets a dot): **Update** downloads it,
  checks it and puts it in place of the app; **Restart** then opens the new version, with your terminals back in their
  folders.
  **Tern → Check for Updates…** and **Settings → Updates** check at once.
- **The version you run, and what is new in it**: **Settings → About Tern** lists that version's features, improvements
  and fixes, also offline.
- **Report an issue**, there and in the command palette and the **Help** menu, opens Tern's issue
  templates on GitHub in your default browser. Tern adds nothing to it: **Copy** in **Settings → About Tern** copies
  your Tern and macOS versions, to paste in if you want to.

## Install

Tern runs on macOS 13 or later, on Macs with Apple silicon and on Intel Macs: one app for both. Pick any of these
ways; they all install the same app, and Tern then updates itself (see [Themes and settings](#themes-and-settings)).

### Homebrew

```sh
brew tap nirmitee-tech/tern https://github.com/Nirmitee-tech/tern
brew install --cask nirmitee-tech/tern/tern
```

Use the full name `nirmitee-tech/tern/tern`: Homebrew's own `tern` is an unrelated package. `brew uninstall --cask
nirmitee-tech/tern/tern` removes Tern; add `--zap` to remove its settings and saved workspaces too.

### Download the app

**[Download Tern.dmg](https://github.com/Nirmitee-tech/tern/releases/latest/download/Tern.dmg)**, open it and drag
Tern onto Applications.

Tern is signed only ad hoc, not with an Apple Developer ID, so the first time you open a copy downloaded in a
browser, macOS says it can't check it. Open **System Settings → Privacy & Security**, scroll down and click **Open
Anyway** (on macOS 13 and 14, right-clicking Tern.app and choosing **Open** works too). Homebrew and the install
script below don't need this step.

### One line in Terminal

```sh
curl -fsSL https://raw.githubusercontent.com/Nirmitee-tech/tern/main/scripts/install.sh | sh
```

It downloads the latest release, checks it against its checksum, puts Tern.app in /Applications and opens it. Run
it again at any time to reinstall the latest version.

### Windows

Coming soon, with Chocolatey:

```powershell
choco install tern
```

Tern doesn't build for Windows yet, so this doesn't work today. The port is tracked in
[issue #5](https://github.com/Nirmitee-tech/tern/issues/5).

### Build from source

The first build compiles the UI framework and takes a few minutes.

```sh
xcode-select --install                            # Apple's command line tools, if you don't have them
brew install rustup && rustup default stable      # Rust, if you don't have it

git clone https://github.com/Nirmitee-tech/tern.git
cd tern
./scripts/bundle.sh --install                     # builds Tern.app and copies it to /Applications
```

Open Tern from Applications or Spotlight. A build you make yourself is signed for your Mac only, so macOS opens it
without warnings.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| ⌘T | New tab in the project you're in, in the project's folder; in a workspace, where its file says, or in the folder you pick |
| ⇧⌘T | New terminal in a folder you choose |
| ⌘N | Add a folder as a project, or a VS Code workspace file as a workspace |
| ⌘1 … ⌘9 | Show the project at that place in the project list |
| ⌥⌘1 … ⌥⌘9, ⇧⌘[ / ⇧⌘] | Switch between the project's tabs |
| ⌘D | Split: add a terminal to the tab you're in |
| ⌥⌘← ⌥⌘→ ⌥⌘↑ ⌥⌘↓ | Move between the terminals in a tab |
| ⇧⌘↩ | Move the terminal you're in to a tab of its own |
| ⇧⌘P | Command palette |
| ⌘P | Go to a file or a terminal by name |
| ⌘J | Focus the terminal |
| ⌘K | Clear the terminal |
| ⌘I | Show the Claude Code or Codex in this terminal as a chat, or the terminal again |
| Enter or Tab, ↑ ↓, Escape | In the path suggestion list: type the highlighted entry (Tab: the first, when none is), move, close |
| ⌥⌘F | Focus Mode: turn it on, or leave it |
| ⌘E | In Focus Mode: back to the task shown before this one |
| ⌃⌘S | Collapse the project list on the left to squares, or expand it |
| ⌘B | Files |
| ⇧⌘G | Git |
| ⌘O | Open a folder, or a VS Code workspace file, in a new window |
| ⇧⌘N | New Tern window |
| ⌘S | Save the open file |
| ⌘F | Find in the open file |
| F12, ⌘-click | In the editor: go to the definition of the name at the cursor, or the one clicked |
| ⌥⌘[ / ⌥⌘] | In the editor: fold / unfold the block at the cursor |
| ⌥⌘N | New text file, untitled until saved |
| ⌘W / ⇧⌘W | Close the tab / the window |
| ⌘= / ⌘- / ⌘0 | Text size bigger / smaller / reset |
| ⌘, | Settings |
| ⌘↵ | Commit (in the Git panel's message box) |

These are the keys Tern comes with. Change them, or use a mouse button, in **Settings → Input bindings**: find the
action, select what it has (or **+** to add another), then press the keys or the button. A binding can work anywhere or
only in one part of the window, such as a middle click that closes a tab in the editor's tab bar. Left, right, middle
and the two side buttons (Mouse 4 and 5) can be used, alone or with ⌘, ⌃, ⌥ or ⇧.

## Settings

Settings live in one JSON file, `~/Library/Application Support/Tern/settings.json`. Change them on the Settings
page (⌘,), or open the file from the page's **Settings file** section to edit it in Tern's editor. Changes apply when
you save, with no restart. Changing a setting on the page or from a menu rewrites the file with every option at its
current value, so the file always shows what you can set.

```json
{
  "theme": "dark",
  "systemThemes": { "dark": "dark", "light": "light" },
  "fontFamily": "auto",
  "fontSize": 13,
  "terminalList": {
    "projects": "left",
    "showFolder": true,
    "showBranch": true,
    "showProgram": true,
    "colorStrength": 0.16
  },
  "editor": {
    "minimap": false,
    "position": "beside"
  },
  "colors": {
    "dark": { "accent": "#e9a84c" },
    "light": {}
  },
  "bindings": {
    "nextProject": ["mouse5"],
    "closeTab": ["cmd-w", "middle-click in editorTabs"]
  },
  "openLinksIn": "chrome",
  "checkForUpdates": true
}
```

| Setting | Values |
| --- | --- |
| `theme` | `"dark"`, `"light"`, `"midnight"`, `"high-contrast-dark"`, `"high-contrast-light"`, `"one-dark"`, `"dracula"`, `"monokai"`, `"nord"`, `"gruvbox-dark"`, `"solarized-dark"`, `"github-light"`, `"solarized-light"` or `"system"` (follows macOS) |
| `systemThemes` | The themes `"system"` uses: `dark` while macOS is dark, `light` while it is light |
| `fontFamily` | A font installed on your Mac, or `"auto"` (JetBrains Mono, else SF Mono, else Menlo) |
| `fontSize` | The terminal's text size, 6–40. ⌘= and ⌘- change it until you quit; ⌘0 returns to this |
| `terminalList` | `projects`: `"left"` (a list on the left) or `"top"` (a bar under the title bar). Also which lines each project shows under its name, and how strongly a terminal's colour tints its tab (0–1). |
| `editor` | `minimap`: `true` for an outline of the open file beside its text. `position`: where open files go, `"beside"` the terminal (right of it), `"left"` of it, or across the window `"above"` or `"below"` it. A project with a side chosen in the title bar keeps that |
| `colors` | Colours to change in a theme, under the theme's name as in `theme`, as `"name": "#rrggbb"` |
| `bindings` | Keys and mouse buttons changed in **Settings → Input bindings**, by action; an action that isn't here has its defaults, and `[]` gives it none. A key is `cmd-p`, `shift-cmd-g` or `f7`, a button `click`, `right-click`, `middle-click`, `mouse4` or `mouse5`, with the same `ctrl-`, `alt-`, `shift-` and `cmd-` before it. After it, `in terminal`, `in editor`, or for a button also `in terminalTabs`, `in editorTabs` or `in projectList`, keeps it to that part of the window |
| `openLinksIn` | What opens a web link ⌘-clicked in a terminal: `"chrome"` (Google Chrome, or the default browser if Chrome isn't installed) or `"system"` (the default browser) |
| `checkForUpdates` | `true` to look for a new release when Tern starts and every hour (updating always waits for you), `false` to check only when asked |

Colour names: `background`, `sidebar`, `selected`, `hover`, `surface`, `border`, `borderStrong`, `borderHover`,
`text`, `textSoft`, `textStrong`, `muted`, `faint`, `accent`, `accentHover`, `accentActive`, `onAccent`,
`selection`, `searchMatch`, `overlay`, `editorActiveLine`, `editorLineNumber`, `editorActiveLineNumber`, `red`,
`orange`, `yellow`, `green`, `cyan`, `blue`, `violet`, `pink`, `gray`, and the terminal's 16 colours `terminalBlack`,
`terminalRed`, `terminalGreen`, `terminalYellow`, `terminalBlue`, `terminalMagenta`, `terminalCyan`,
`terminalWhite`, and the same with `Bright` (`terminalBrightRed`, …).

If the file has a mistake, Tern tells you what it is. A file that isn't valid JSON is ignored until it's fixed, and
the settings already in use stay.

## Memory and CPU

Memory is the physical footprint of every process of the app, the number Activity Monitor shows, not counting the
shells and programs running inside it. CPU is the share of one core.

### Tern vs VS Code, Cursor and Antigravity

`node tests/compare-ide.mjs <three folders>` opens three projects in each app, each in its own window with Claude
Code running in a terminal (a task started on folder open in the editors), lets everything settle for a minute,
then samples for 30 seconds. Measured on 6 December 2026 on an M4 Pro with 24 GB, the projects being shallow clones
of Express, Flask and Tern:

| Three projects, Claude Code in each | Memory | CPU when idle | Processes |
| --- | --- | --- | --- |
| **Tern 0.3.2** | **189 MB** | **0%** | **1** |
| VS Code 1.149 | 2,214 MB | 5.5% | 18 |
| Cursor 3.33 | 2,955 MB | 6.1% | 28 |
| Antigravity 2.8 | 3,568 MB | 6.4% | 22 |

- Each editor started with a fresh profile: no extensions, signed out, telemetry and update checks off. These are
  the least memory they use; with your extensions and their AI features signed in, they use more.
- An editor's figure counts every process inside its app and every helper it starts from elsewhere: Cursor runs
  four extension hosts per window, Antigravity runs its agent (`agy`, about 350 MB) per window. The three Claude
  Code sessions and their shells (about 720 MB in every app) are left out, as are MCP servers from your own
  settings that Cursor and Antigravity start (`~/.cursor/mcp.json`, Antigravity's `mcp_config.json`).
- Tern ran its three projects in three windows, as the editors did; in one window with three projects it uses
  less.
- The editors' CPU when idle moved between 0.4% and 9.7% across four runs as they indexed and settled; Tern's
  stayed at 0 to 0.1%. Memory moved by under 10%.

### Compared with other terminals

`node tests/compare.mjs <three folders>` runs the same work in each app: three terminals, each running Claude Code,
in a 1512×949 window; then 1,000,000 lines printed at once and 50 lines a second in the first terminal. Measured on
3 December 2026 on an M4 Pro, one run:

| | Tern | Terminal (macOS) | Warp |
| --- | --- | --- | --- |
| Three Claude Code sessions, idle | **111 MB, 0%** | 167 MB, 0.1% | 623 MB, 1.6% |
| 1,000,000 lines at once | **3.0 s** (108% while running), 131 MB after | 14.7 s (22%), 180 MB after | — |
| 50 lines a second | **0.6%**, 114 MB | 10.2%, 257 MB | — |
| Settled after the output tests | **118 MB** | 229 MB | — |

Warp was measured as it was already in use, not restarted: four Claude Code tabs open for 11 hours, so its figure
includes their history, and its CPU comes from the one 5-second slice in which those sessions were idle (3.9% while
they worked). Terminal's three sessions are three stacked windows of the same size, because a script can't open
its tabs without Accessibility permission.

### Compared with Tern's first version

Tern started as an Electron app. With one window and three terminals (`node tests/measure.mjs`):

| Situation | Electron (first version) | Electron (optimised) | Tern today |
| --- | --- | --- | --- |
| Processes | 4 | 4 | **1** |
| Idle, three terminals | 484 MB, 2.1% | 147 MB, 1.0% | **85 MB, 0–0.5%** |
| Files, two files and a diff open (settled) | 476 MB, 5.0% | 237 MB, 1.9% | **82–117 MB, 0%** |
| A hidden terminal printing 50 lines a second | 11.2% | 4.7% | **0.4–0.8%** |
| 300,000 lines printed at once | 613 MB after | 242 MB after | **118–123 MB after, 15–16%** |
| App size | 266 MB | 266 MB | **23 MB** |

### Why it's small

- One process, drawn on the GPU by [GPUI](https://www.gpui.rs) (the framework behind the Zed editor), with
  components from [GPUI Kit](https://github.com/longbridge/gpui-kit). No bundled browser.
- The terminal engine is [alacritty_terminal](https://crates.io/crates/alacritty_terminal). Hidden terminals keep
  their output but aren't drawn.
- A terminal's folder and running program are read with macOS system calls (`proc_pidinfo`, `tcgetpgrp`) instead
  of polling `lsof`. The git branch is looked up only after a command finishes.
- The Git panel watches the repository with FSEvents instead of polling. Changes in ignored folders are dropped on
  the watcher's thread, and a burst of changes is read once, at most about once a second.
- Cursors don't blink: a blinking editor cursor kept about 100 MB of graphics memory.
- File search runs on the same parallel, gitignore-aware walker as ripgrep.

Every change is measured before and after; [docs/history.md](docs/history.md) records what was tried and why.

## Roadmap

- **Windows**, installed with Chocolatey ([issue #5](https://github.com/Nirmitee-tech/tern/issues/5)), then
  **Linux**. GPUI and the terminal engine already run there. The macOS-only parts are listed in
  [CONTRIBUTING.md](CONTRIBUTING.md#windows-and-linux), and the Chocolatey package is ready in
  `packaging/chocolatey`. Help is very welcome.
- **Notarized downloads** (an Apple Developer ID), so the disk image opens without the Open Anyway step.
- Ideas that keep the IDE closed without making Tern heavy: open an issue.

## Contributing

Bug reports, ideas and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to build Tern,
how the code is laid out, how to run the tests, and the rules every change follows: it starts from an issue, it is
made on a branch named after that issue, and it keeps Tern small and fast with five projects open at once. Working
with an AI agent? [AGENTS.md](AGENTS.md) gives it the same rules.

## License

[MIT](LICENSE). Tern is built on [GPUI](https://github.com/zed-industries/zed) and
[GPUI Kit](https://github.com/longbridge/gpui-kit) (Apache-2.0), [alacritty_terminal](https://github.com/alacritty/alacritty)
(Apache-2.0), the [ignore](https://github.com/BurntSushi/ripgrep/tree/master/crates/ignore) and memchr crates
(MIT or Unlicense), [Lucide](https://lucide.dev) icons (ISC) and, for file types,
[Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme) icons
([MIT](assets/file-icons/LICENSE)).
