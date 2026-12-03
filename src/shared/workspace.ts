import { basename } from './paths.ts';
import type { AppState, TerminalState, Workspace, WorkspaceLayout } from './types.ts';

export const DEFAULT_LAYOUT: WorkspaceLayout = {
  panel: null,
  panelWidth: 280,
  railWidth: 220,
  editorFraction: 0.5,
};

export function newId(): string {
  return Math.random().toString(36).slice(2, 10) + Date.now().toString(36).slice(-4);
}

export function createWorkspace(folder: string, now = Date.now()): Workspace {
  const terminal: TerminalState = { id: newId(), cwd: folder };
  return {
    id: newId(),
    name: basename(folder) || folder,
    folder,
    terminals: [terminal],
    activeTerminalId: terminal.id,
    openFiles: [],
    activeFile: null,
    layout: { ...DEFAULT_LAYOUT },
    createdAt: now,
    lastOpenedAt: now,
  };
}

const clamp = (n: unknown, min: number, max: number, fallback: number) =>
  typeof n === 'number' && Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;

/** Repair a workspace read from disk so a bad field cannot break the app. */
export function normalizeWorkspace(raw: unknown): Workspace | null {
  if (!raw || typeof raw !== 'object') return null;
  const w = raw as Partial<Workspace>;
  if (typeof w.id !== 'string' || !w.id) return null;
  const terminals = Array.isArray(w.terminals)
    ? w.terminals
        .filter((t): t is TerminalState => !!t && typeof t.id === 'string' && typeof t.cwd === 'string')
        .map((t) => ({ id: t.id, cwd: t.cwd, ...(typeof t.title === 'string' && t.title ? { title: t.title } : {}) }))
    : [];
  const openFiles = Array.isArray(w.openFiles) ? w.openFiles.filter((f): f is string => typeof f === 'string') : [];
  const layout = (w.layout ?? {}) as Partial<WorkspaceLayout>;
  const folder = typeof w.folder === 'string' && w.folder ? w.folder : (terminals[0]?.cwd ?? '');
  const panel = layout.panel === 'files' || layout.panel === 'git' ? layout.panel : null;
  return {
    id: w.id,
    name: typeof w.name === 'string' && w.name.trim() ? w.name : basename(folder) || 'Workspace',
    folder,
    terminals,
    activeTerminalId:
      typeof w.activeTerminalId === 'string' && terminals.some((t) => t.id === w.activeTerminalId)
        ? w.activeTerminalId
        : (terminals[0]?.id ?? null),
    openFiles,
    activeFile: typeof w.activeFile === 'string' && openFiles.includes(w.activeFile) ? w.activeFile : (openFiles[0] ?? null),
    layout: {
      panel,
      panelWidth: clamp(layout.panelWidth, 180, 700, DEFAULT_LAYOUT.panelWidth),
      railWidth: clamp(layout.railWidth, 150, 480, DEFAULT_LAYOUT.railWidth),
      editorFraction: clamp(layout.editorFraction, 0.15, 0.85, DEFAULT_LAYOUT.editorFraction),
    },
    bounds:
      w.bounds && [w.bounds.x, w.bounds.y, w.bounds.width, w.bounds.height].every((n) => typeof n === 'number')
        ? w.bounds
        : undefined,
    createdAt: typeof w.createdAt === 'number' ? w.createdAt : Date.now(),
    lastOpenedAt: typeof w.lastOpenedAt === 'number' ? w.lastOpenedAt : Date.now(),
  };
}

export function normalizeState(raw: unknown): AppState {
  const s = (raw && typeof raw === 'object' ? raw : {}) as Partial<AppState>;
  const workspaces = Array.isArray(s.workspaces)
    ? s.workspaces.map(normalizeWorkspace).filter((w): w is Workspace => w !== null)
    : [];
  const ids = new Set(workspaces.map((w) => w.id));
  const openWindows = Array.isArray(s.openWindows)
    ? s.openWindows.filter((id): id is string => typeof id === 'string' && ids.has(id))
    : [];
  return { version: 1, workspaces, openWindows };
}

export function sortRecent(workspaces: Workspace[]): Workspace[] {
  return [...workspaces].sort((a, b) => b.lastOpenedAt - a.lastOpenedAt);
}

/** "just now", "5 minutes ago", "yesterday", "3 days ago", or a date. */
export function timeAgo(then: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - then) / 1000));
  if (s < 60) return 'just now';
  const m = Math.round(s / 60);
  if (m < 60) return m === 1 ? '1 minute ago' : `${m} minutes ago`;
  const h = Math.round(m / 60);
  if (h < 24) return h === 1 ? '1 hour ago' : `${h} hours ago`;
  const d = Math.round(h / 24);
  if (d === 1) return 'yesterday';
  if (d < 30) return `${d} days ago`;
  return new Date(then).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}
