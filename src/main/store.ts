import fs from 'node:fs';
import path from 'node:path';
import type { AppState, Workspace } from '../shared/types.ts';
import { normalizeState, normalizeWorkspace, sortRecent } from '../shared/workspace.ts';

const MAX_WORKSPACES = 50;

/** Keeps workspaces in one JSON file. Writes are batched and atomic (write a temp file, then rename). */
export class Store {
  private state: AppState;
  private timer: NodeJS.Timeout | null = null;
  private listeners = new Set<() => void>();

  constructor(private readonly file: string) {
    this.state = this.load();
  }

  private load(): AppState {
    try {
      return normalizeState(JSON.parse(fs.readFileSync(this.file, 'utf8')));
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== 'ENOENT') {
        // Keep a copy of a file we could not read instead of overwriting it.
        try {
          fs.copyFileSync(this.file, this.file + '.broken-' + Date.now());
        } catch {
          /* nothing to keep */
        }
      }
      return normalizeState(null);
    }
  }

  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private changed() {
    this.scheduleWrite();
    for (const fn of this.listeners) fn();
  }

  list(): Workspace[] {
    return sortRecent(this.state.workspaces);
  }

  get(id: string): Workspace | undefined {
    return this.state.workspaces.find((w) => w.id === id);
  }

  /** Insert or replace a workspace. Returns the stored copy, or null when the input is invalid. */
  put(raw: unknown): Workspace | null {
    const ws = normalizeWorkspace(raw);
    if (!ws) return null;
    const i = this.state.workspaces.findIndex((w) => w.id === ws.id);
    if (i === -1) this.state.workspaces.push(ws);
    else this.state.workspaces[i] = ws;
    this.trim();
    this.changed();
    return ws;
  }

  update(id: string, patch: Partial<Workspace>): Workspace | null {
    const ws = this.get(id);
    if (!ws) return null;
    return this.put({ ...ws, ...patch });
  }

  remove(id: string) {
    this.state.workspaces = this.state.workspaces.filter((w) => w.id !== id);
    this.state.openWindows = this.state.openWindows.filter((w) => w !== id);
    this.changed();
  }

  getOpenWindows(): string[] {
    return [...this.state.openWindows];
  }

  setOpenWindows(ids: string[]) {
    this.state.openWindows = ids.filter((id) => this.get(id));
    this.changed();
  }

  private trim() {
    if (this.state.workspaces.length <= MAX_WORKSPACES) return;
    const keep = new Set(sortRecent(this.state.workspaces).slice(0, MAX_WORKSPACES).map((w) => w.id));
    this.state.workspaces = this.state.workspaces.filter((w) => keep.has(w.id));
  }

  private scheduleWrite() {
    if (this.timer) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      this.flush();
    }, 250);
  }

  flush() {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    try {
      fs.mkdirSync(path.dirname(this.file), { recursive: true });
      const tmp = this.file + '.tmp';
      fs.writeFileSync(tmp, JSON.stringify(this.state, null, 2));
      fs.renameSync(tmp, this.file);
    } catch (err) {
      console.error('Could not save workspaces:', err);
    }
  }
}
