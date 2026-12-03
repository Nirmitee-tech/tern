import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';
import type {
  DirEntry,
  FileContent,
  GitStatus,
  MenuCommand,
  PtyCreateResult,
  PtyInfo,
  Workspace,
  WriteResult,
} from '../shared/types.ts';

function listen<A extends unknown[]>(channel: string, cb: (...args: A) => void): () => void {
  const handler = (_e: IpcRendererEvent, ...args: unknown[]) => cb(...(args as A));
  ipcRenderer.on(channel, handler);
  return () => ipcRenderer.removeListener(channel, handler);
}

const api = {
  init: (): Promise<{ workspace: Workspace | null; home: string; version: string }> => ipcRenderer.invoke('init'),
  newWindow: () => ipcRenderer.send('window:new'),
  onMenu: (cb: (cmd: MenuCommand, arg?: unknown) => void) => listen('menu', cb),

  workspace: {
    list: (): Promise<(Workspace & { isOpen: boolean })[]> => ipcRenderer.invoke('ws:list'),
    save: (ws: Workspace) => ipcRenderer.send('ws:save', ws),
    open: (id: string): Promise<void> => ipcRenderer.invoke('ws:open', id),
    openFolder: (): Promise<void> => ipcRenderer.invoke('ws:openFolder'),
    remove: (id: string): Promise<boolean> => ipcRenderer.invoke('ws:remove', id),
    rename: (id: string, name: string): Promise<Workspace | null> => ipcRenderer.invoke('ws:rename', id, name),
  },

  pty: {
    create: (opts: { cwd: string; cols: number; rows: number }): Promise<PtyCreateResult> =>
      ipcRenderer.invoke('pty:create', opts),
    write: (id: string, data: string) => ipcRenderer.send('pty:write', id, data),
    resize: (id: string, cols: number, rows: number) => ipcRenderer.send('pty:resize', id, cols, rows),
    kill: (id: string) => ipcRenderer.send('pty:kill', id),
    info: (id: string): Promise<PtyInfo | null> => ipcRenderer.invoke('pty:info', id),
    onData: (cb: (id: string, data: string) => void) => listen('pty:data', cb),
    onExit: (cb: (id: string, code: number) => void) => listen('pty:exit', cb),
    onInfo: (cb: (info: PtyInfo) => void) => listen('pty:info', cb),
  },

  fs: {
    readDir: (dir: string): Promise<DirEntry[]> => ipcRenderer.invoke('fs:readDir', dir),
    readFile: (file: string): Promise<FileContent> => ipcRenderer.invoke('fs:readFile', file),
    writeFile: (file: string, content: string, expected: number | 'absent' | null, force = false): Promise<WriteResult> =>
      ipcRenderer.invoke('fs:writeFile', file, content, expected, force),
    stat: (files: string[]): Promise<Record<string, number | null>> => ipcRenderer.invoke('fs:stat', files),
    exists: (paths: string[]): Promise<Record<string, 'file' | 'dir' | null>> => ipcRenderer.invoke('fs:exists', paths),
  },

  git: {
    status: (cwd: string): Promise<GitStatus | null> => ipcRenderer.invoke('git:status', cwd),
    show: (root: string, rev: 'HEAD' | '', rel: string): Promise<string | null> =>
      ipcRenderer.invoke('git:show', root, rev, rel),
  },

  dialog: {
    pickFolder: (title: string, defaultPath?: string): Promise<string | null> =>
      ipcRenderer.invoke('dialog:pickFolder', title, defaultPath),
    confirm: (opts: { message: string; detail?: string; buttons: string[] }): Promise<number> =>
      ipcRenderer.invoke('dialog:confirm', opts),
  },

  shell: {
    reveal: (p: string) => ipcRenderer.send('shell:reveal', p),
    openPath: (p: string): Promise<string> => ipcRenderer.invoke('shell:openPath', p),
    openExternal: (url: string) => ipcRenderer.send('shell:openExternal', url),
  },
};

export type TernApi = typeof api;

contextBridge.exposeInMainWorld('tern', api);
