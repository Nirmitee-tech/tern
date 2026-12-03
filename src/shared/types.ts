// Types shared by the main process, the preload bridge and the renderer.

export type PanelKind = 'files' | 'git';

export interface TerminalState {
  id: string;
  /** Folder the terminal is in. Updated live as you `cd`, and restored on reopen. */
  cwd: string;
  /** Name you gave the terminal. When empty, the folder name is shown. */
  title?: string;
}

export interface WorkspaceLayout {
  panel: PanelKind | null;
  panelWidth: number;
  railWidth: number;
  /** Width of the editor as a fraction of the space shared with the terminal. */
  editorFraction: number;
}

export interface WindowBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Workspace {
  id: string;
  name: string;
  /** The workspace's folder: where its first terminal is, kept even when every terminal is closed. */
  folder: string;
  terminals: TerminalState[];
  activeTerminalId: string | null;
  openFiles: string[];
  activeFile: string | null;
  layout: WorkspaceLayout;
  bounds?: WindowBounds;
  createdAt: number;
  lastOpenedAt: number;
}

export interface AppState {
  version: 1;
  workspaces: Workspace[];
  /** Workspaces that had a window open when the app last quit. */
  openWindows: string[];
}

export interface DirEntry {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
}

export type FileContent =
  | { kind: 'text'; content: string; mtimeMs: number; size: number }
  | { kind: 'image'; dataUrl: string; size: number; mtimeMs: number }
  | { kind: 'binary'; size: number; mtimeMs: number }
  | { kind: 'tooLarge'; size: number; mtimeMs: number }
  | { kind: 'notUtf8'; size: number; mtimeMs: number }
  | { kind: 'missing' };

export type WriteResult =
  | { ok: true; mtimeMs: number }
  | { ok: false; reason: 'changedOnDisk'; mtimeMs: number }
  | { ok: false; reason: 'error'; message: string };

/** One letter of `git status` for a side (index or working tree). '.' means unchanged. */
export type GitCode = '.' | 'M' | 'T' | 'A' | 'D' | 'R' | 'C' | 'U' | '?';

export interface GitFile {
  /** Path relative to the repository root, with forward slashes. */
  path: string;
  /** Previous path, for renames and copies. */
  origPath?: string;
  index: GitCode;
  worktree: GitCode;
  kind: 'tracked' | 'untracked' | 'conflict';
}

export interface GitStatus {
  root: string;
  branch: string | null;
  detached: boolean;
  commit: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: GitFile[];
}

export interface PtyInfo {
  id: string;
  cwd: string;
  /** Running program, when it is not the shell itself. */
  process: string | null;
  /** Top folder of the git repository containing `cwd`. */
  root: string | null;
  branch: string | null;
}

export interface PtyCreateResult {
  id: string;
  cwd: string;
  /** Set when the requested folder no longer exists and the terminal started elsewhere. */
  missingCwd?: string;
  shell: string;
}

export type MenuCommand =
  | 'newTerminal'
  | 'newTerminalInFolder'
  | 'closeTab'
  | 'saveFile'
  | 'toggleFiles'
  | 'toggleGit'
  | 'nextTerminal'
  | 'prevTerminal'
  | 'selectTerminal'
  | 'clearTerminal'
  | 'selectAll'
  | 'fontBigger'
  | 'fontSmaller'
  | 'fontReset'
  | 'renameWorkspace'
  | 'focusTerminal';
