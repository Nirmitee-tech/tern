import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  app,
  BrowserWindow,
  dialog,
  ipcMain,
  Menu,
  protocol,
  screen,
  shell,
  type IpcMainEvent,
  type IpcMainInvokeEvent,
  type MenuItemConstructorOptions,
  type WebContents,
} from 'electron';
import type { MenuCommand, WindowBounds, Workspace } from '../shared/types.ts';
import { createWorkspace } from '../shared/workspace.ts';
import { widenPath } from './exec.ts';
import { existsMany, readDir, readFile, statMany, writeFile } from './files.ts';
import { gitShow, gitStatus } from './git.ts';
import { configurePty, createPty, killAll, killAllFor, killPty, ptyInfo, resizePty, writePty } from './pty.ts';
import { Store } from './store.ts';

protocol.registerSchemesAsPrivileged([
  { scheme: 'app', privileges: { standard: true, secure: true, supportFetchAPI: true, codeCache: true } },
]);

// Tests point the app at a throwaway data folder.
if (process.env.TERN_USER_DATA) app.setPath('userData', process.env.TERN_USER_DATA);

if (!app.requestSingleInstanceLock()) {
  app.quit();
  process.exit(0);
}

widenPath();

const DIST = path.join(__dirname, '..');
const RENDERER = path.join(DIST, 'renderer');
const PRELOAD = path.join(DIST, 'preload', 'preload.js');
const ENTRY = 'app://tern/index.html';
const BG = '#171b24';
const isDev = !app.isPackaged;

const store = new Store(path.join(app.getPath('userData'), 'workspaces.json'));

interface Win {
  win: BrowserWindow;
  wc: WebContents;
  workspaceId: string | null;
}
const wins = new Map<number, Win>();

// ---------- windows ----------

function onScreen(b: WindowBounds): boolean {
  return screen.getAllDisplays().some((d) => {
    const a = d.workArea;
    return b.x < a.x + a.width - 80 && b.x + b.width > a.x + 80 && b.y >= a.y - 20 && b.y < a.y + a.height - 80;
  });
}

function createWindow(workspaceId: string | null): BrowserWindow {
  const ws = workspaceId ? store.get(workspaceId) : undefined;
  const bounds = ws?.bounds && onScreen(ws.bounds) ? ws.bounds : undefined;
  const win = new BrowserWindow({
    width: bounds?.width ?? (ws ? 1400 : 980),
    height: bounds?.height ?? (ws ? 880 : 680),
    x: bounds?.x,
    y: bounds?.y,
    minWidth: 640,
    minHeight: 400,
    title: ws?.name ?? 'Tern',
    titleBarStyle: 'hiddenInset',
    trafficLightPosition: { x: 14, y: 13 },
    backgroundColor: BG,
    show: false,
    webPreferences: {
      preload: PRELOAD,
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      spellcheck: false,
    },
  });
  const wc = win.webContents;
  const entry: Win = { win, wc, workspaceId: null };
  wins.set(wc.id, entry);
  if (workspaceId) bind(entry, workspaceId);

  win.once('ready-to-show', () => win.show());

  let boundsTimer: NodeJS.Timeout | null = null;
  const saveBounds = () => {
    if (boundsTimer) clearTimeout(boundsTimer);
    boundsTimer = setTimeout(() => {
      if (entry.workspaceId && !win.isDestroyed() && !win.isFullScreen()) {
        store.update(entry.workspaceId, { bounds: win.getNormalBounds() });
      }
    }, 400);
  };
  win.on('resize', saveBounds);
  win.on('move', saveBounds);
  win.on('closed', () => {
    killAllFor(wc);
    wins.delete(wc.id);
  });

  wc.on('will-navigate', (e, url) => {
    if (url !== ENTRY) e.preventDefault();
  });
  wc.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//.test(url)) void shell.openExternal(url);
    return { action: 'deny' };
  });

  void win.loadURL(ENTRY);
  return win;
}

function bind(entry: Win, workspaceId: string) {
  entry.workspaceId = workspaceId;
  const ws = store.update(workspaceId, { lastOpenedAt: Date.now() });
  if (ws && !entry.win.isDestroyed()) entry.win.setTitle(ws.name);
}

function windowFor(id: string): Win | undefined {
  for (const w of wins.values()) if (w.workspaceId === id) return w;
  return undefined;
}

/**
 * Open a workspace: focus its window if it is open, use `from` if that window shows the
 * welcome screen, otherwise open a new window.
 */
function openWorkspace(id: string, from?: WebContents) {
  if (!store.get(id)) return;
  const existing = windowFor(id);
  if (existing) {
    if (existing.win.isMinimized()) existing.win.restore();
    existing.win.focus();
    return;
  }
  const target = from ? wins.get(from.id) : undefined;
  if (target && target.workspaceId === null) {
    bind(target, id);
    target.wc.reload();
    return;
  }
  createWindow(id);
}

async function pickFolder(win: BrowserWindow | null, title: string, defaultPath?: string): Promise<string | null> {
  const opts: Electron.OpenDialogOptions = {
    title,
    defaultPath: defaultPath ?? os.homedir(),
    properties: ['openDirectory', 'createDirectory'],
    buttonLabel: 'Open',
  };
  const r = win ? await dialog.showOpenDialog(win, opts) : await dialog.showOpenDialog(opts);
  return r.canceled || !r.filePaths[0] ? null : r.filePaths[0];
}

async function openFolderAsWorkspace(from?: WebContents) {
  const win = from ? BrowserWindow.fromWebContents(from) : BrowserWindow.getFocusedWindow();
  const folder = await pickFolder(win, 'Open a folder');
  if (!folder) return;
  const ws = store.put(createWorkspace(folder));
  if (ws) openWorkspace(ws.id, from);
}

// ---------- menu ----------

function sendMenu(cmd: MenuCommand, arg?: unknown) {
  return () => BrowserWindow.getFocusedWindow()?.webContents.send('menu', cmd, arg);
}

function buildMenu() {
  const recent: MenuItemConstructorOptions[] = store
    .list()
    .slice(0, 12)
    .map((w) => ({
      label: w.name,
      click: () => openWorkspace(w.id, BrowserWindow.getFocusedWindow()?.webContents),
    }));
  const terminalKeys: MenuItemConstructorOptions[] = Array.from({ length: 9 }, (_, i) => ({
    label: `Terminal ${i + 1}`,
    accelerator: `CmdOrCtrl+${i + 1}`,
    visible: false,
    acceleratorWorksWhenHidden: true,
    click: sendMenu('selectTerminal', i),
  }));
  const template: MenuItemConstructorOptions[] = [
    { role: 'appMenu' },
    {
      label: 'File',
      submenu: [
        { label: 'New terminal', accelerator: 'CmdOrCtrl+T', click: sendMenu('newTerminal') },
        { label: 'New terminal in folder…', accelerator: 'CmdOrCtrl+Shift+T', click: sendMenu('newTerminalInFolder') },
        { type: 'separator' },
        { label: 'New window', accelerator: 'CmdOrCtrl+Shift+N', click: () => createWindow(null) },
        {
          label: 'Open folder…',
          accelerator: 'CmdOrCtrl+O',
          click: () => void openFolderAsWorkspace(BrowserWindow.getFocusedWindow()?.webContents),
        },
        {
          label: 'Open recent',
          submenu: recent.length ? recent : [{ label: 'No recent workspaces', enabled: false }],
        },
        { type: 'separator' },
        { label: 'Save file', accelerator: 'CmdOrCtrl+S', click: sendMenu('saveFile') },
        { label: 'Rename workspace…', click: sendMenu('renameWorkspace') },
        { type: 'separator' },
        { label: 'Close tab', accelerator: 'CmdOrCtrl+W', click: sendMenu('closeTab') },
        { label: 'Close window', accelerator: 'CmdOrCtrl+Shift+W', role: 'close' },
      ],
    },
    {
      label: 'Edit',
      submenu: [
        { role: 'undo' },
        { role: 'redo' },
        { type: 'separator' },
        { role: 'cut' },
        { role: 'copy' },
        { role: 'paste' },
        { label: 'Select all', accelerator: 'CmdOrCtrl+A', click: sendMenu('selectAll') },
      ],
    },
    {
      label: 'View',
      submenu: [
        { label: 'Files', accelerator: 'CmdOrCtrl+B', click: sendMenu('toggleFiles') },
        { label: 'Git status', accelerator: 'CmdOrCtrl+Shift+G', click: sendMenu('toggleGit') },
        { type: 'separator' },
        { label: 'Focus terminal', accelerator: 'CmdOrCtrl+J', click: sendMenu('focusTerminal') },
        { label: 'Clear terminal', accelerator: 'CmdOrCtrl+K', click: sendMenu('clearTerminal') },
        { label: 'Next terminal', accelerator: 'CmdOrCtrl+Shift+]', click: sendMenu('nextTerminal') },
        { label: 'Previous terminal', accelerator: 'CmdOrCtrl+Shift+[', click: sendMenu('prevTerminal') },
        ...terminalKeys,
        { type: 'separator' },
        { label: 'Bigger text', accelerator: 'CmdOrCtrl+=', click: sendMenu('fontBigger') },
        { label: 'Smaller text', accelerator: 'CmdOrCtrl+-', click: sendMenu('fontSmaller') },
        { label: 'Default text size', accelerator: 'CmdOrCtrl+0', click: sendMenu('fontReset') },
        { type: 'separator' },
        { role: 'togglefullscreen' },
        ...(isDev ? ([{ role: 'reload' }, { role: 'toggleDevTools' }] as MenuItemConstructorOptions[]) : []),
      ],
    },
    { role: 'windowMenu' },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

let menuTimer: NodeJS.Timeout | null = null;
store.onChange(() => {
  if (menuTimer) return;
  menuTimer = setTimeout(() => {
    menuTimer = null;
    if (app.isReady()) buildMenu();
  }, 300);
});

// ---------- IPC ----------

function senderWin(e: IpcMainInvokeEvent | IpcMainEvent): Win | undefined {
  return wins.get(e.sender.id);
}

const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown, d = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : d);
const isAbs = (p: unknown): p is string => typeof p === 'string' && path.isAbsolute(p);

function registerIpc() {
  ipcMain.handle('init', (e) => {
    // A reload leaves the old page's shells running; end them.
    killAllFor(e.sender);
    const w = senderWin(e);
    const ws = w?.workspaceId ? (store.get(w.workspaceId) ?? null) : null;
    return { workspace: ws, home: os.homedir(), version: app.getVersion() };
  });

  ipcMain.handle('ws:list', () =>
    store.list().map((w) => ({ ...w, isOpen: !!windowFor(w.id) })),
  );
  ipcMain.on('ws:save', (e, raw: Workspace) => {
    const w = senderWin(e);
    const id = typeof raw?.id === 'string' ? raw.id : '';
    // A window's last save can arrive just after it closed; accept it when no other window has the workspace.
    const allowed = w ? w.workspaceId === id : !!id && !windowFor(id);
    if (!allowed) return;
    const prev = store.get(id);
    if (!prev) return;
    const saved = store.put({ ...raw, bounds: prev.bounds, lastOpenedAt: prev.lastOpenedAt });
    if (saved && w && !w.win.isDestroyed() && w.win.getTitle() !== saved.name) w.win.setTitle(saved.name);
  });
  ipcMain.handle('ws:open', (e, id: unknown) => openWorkspace(str(id), e.sender));
  ipcMain.handle('ws:openFolder', (e) => openFolderAsWorkspace(e.sender));
  ipcMain.handle('ws:remove', (_e, id: unknown) => {
    const wid = str(id);
    if (windowFor(wid)) return false;
    store.remove(wid);
    return true;
  });
  ipcMain.handle('ws:rename', (_e, id: unknown, name: unknown) => {
    const n = str(name).trim();
    if (!n) return null;
    const ws = store.update(str(id), { name: n });
    const w = ws && windowFor(ws.id);
    if (w && ws) w.win.setTitle(ws.name);
    return ws;
  });
  ipcMain.on('window:new', () => createWindow(null));

  ipcMain.handle('pty:create', (e, opts: { cwd?: unknown; cols?: unknown; rows?: unknown }) =>
    createPty(e.sender, {
      cwd: isAbs(opts?.cwd) ? opts.cwd : os.homedir(),
      cols: num(opts?.cols, 80),
      rows: num(opts?.rows, 24),
    }),
  );
  ipcMain.on('pty:write', (e, id: unknown, data: unknown) => writePty(e.sender, str(id), str(data)));
  ipcMain.on('pty:resize', (e, id: unknown, cols: unknown, rows: unknown) =>
    resizePty(e.sender, str(id), num(cols, 80), num(rows, 24)),
  );
  ipcMain.on('pty:kill', (e, id: unknown) => killPty(e.sender, str(id)));
  ipcMain.handle('pty:info', (e, id: unknown) => ptyInfo(e.sender, str(id)));

  ipcMain.handle('fs:readDir', (_e, dir: unknown) => (isAbs(dir) ? readDir(dir) : []));
  ipcMain.handle('fs:readFile', (_e, file: unknown) => (isAbs(file) ? readFile(file) : { kind: 'missing' }));
  ipcMain.handle('fs:writeFile', (_e, file: unknown, content: unknown, mtime: unknown, force: unknown) => {
    if (!isAbs(file) || typeof content !== 'string') return { ok: false, reason: 'error', message: 'Invalid file.' };
    const expected = typeof mtime === 'number' ? mtime : mtime === 'absent' ? 'absent' : null;
    return writeFile(file, content, expected, force === true);
  });
  ipcMain.handle('fs:stat', (_e, files: unknown) =>
    statMany(Array.isArray(files) ? files.filter(isAbs) : []),
  );
  ipcMain.handle('fs:exists', (_e, paths: unknown) =>
    existsMany(Array.isArray(paths) ? paths.filter(isAbs) : []),
  );

  ipcMain.handle('git:status', (_e, cwd: unknown) => (isAbs(cwd) ? gitStatus(cwd) : null));
  ipcMain.handle('git:show', (_e, root: unknown, rev: unknown, rel: unknown) =>
    isAbs(root) ? gitShow(root, str(rev), str(rel)) : null,
  );

  ipcMain.handle('dialog:pickFolder', (e, title: unknown, defaultPath: unknown) =>
    pickFolder(BrowserWindow.fromWebContents(e.sender), str(title) || 'Choose a folder', isAbs(defaultPath) ? defaultPath : undefined),
  );
  ipcMain.handle('dialog:confirm', async (e, opts: { message?: unknown; detail?: unknown; buttons?: unknown }) => {
    const win = BrowserWindow.fromWebContents(e.sender);
    const buttons = Array.isArray(opts?.buttons) && opts.buttons.length ? opts.buttons.map(String) : ['OK', 'Cancel'];
    const o: Electron.MessageBoxOptions = {
      type: 'question',
      buttons,
      defaultId: 0,
      cancelId: buttons.length - 1,
      message: str(opts?.message),
      detail: str(opts?.detail) || undefined,
    };
    const r = win ? await dialog.showMessageBox(win, o) : await dialog.showMessageBox(o);
    return r.response;
  });

  ipcMain.on('shell:reveal', (_e, p: unknown) => {
    if (isAbs(p)) shell.showItemInFolder(p);
  });
  ipcMain.handle('shell:openPath', (_e, p: unknown) => (isAbs(p) ? shell.openPath(p) : 'Invalid path.'));
  ipcMain.on('shell:openExternal', (_e, url: unknown) => {
    const u = str(url);
    if (/^(https?|mailto):/i.test(u)) void shell.openExternal(u);
  });
}

// ---------- app protocol ----------

const MIME: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json',
  '.map': 'application/json',
  '.ttf': 'font/ttf',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
};

function registerProtocol() {
  protocol.handle('app', async (req) => {
    const url = new URL(req.url);
    if (url.host !== 'tern') return new Response('Not found', { status: 404 });
    const file = path.normalize(path.join(RENDERER, decodeURIComponent(url.pathname)));
    if (!file.startsWith(RENDERER + path.sep)) return new Response('Not found', { status: 404 });
    try {
      const data = await fs.promises.readFile(file);
      return new Response(new Uint8Array(data), {
        headers: { 'content-type': MIME[path.extname(file).toLowerCase()] ?? 'application/octet-stream' },
      });
    } catch {
      return new Response('Not found', { status: 404 });
    }
  });
}

// ---------- lifecycle ----------

app.on('second-instance', () => {
  const focused = BrowserWindow.getAllWindows()[0];
  if (focused) {
    if (focused.isMinimized()) focused.restore();
    focused.focus();
  } else createWindow(null);
});

app.on('before-quit', () => {
  // Remember which workspaces were open. Quitting can still be cancelled (unsaved files), so
  // shells are only ended in will-quit.
  const open = [...wins.values()].map((w) => w.workspaceId).filter((id): id is string => !!id);
  store.setOpenWindows(open);
  store.flush();
});

app.on('will-quit', () => {
  store.flush();
  killAll();
});

app.on('window-all-closed', () => {
  // On macOS the app stays open with no windows, like other Mac apps.
  if (process.platform !== 'darwin') app.quit();
});

app.on('activate', () => {
  if (BrowserWindow.getAllWindows().length === 0) createWindow(null);
});

void app.whenReady().then(() => {
  const cliDir = app.isPackaged ? path.join(process.resourcesPath, 'bin') : path.join(app.getAppPath(), 'bin');
  configurePty({ cliDir: fs.existsSync(cliDir) ? cliDir : null, version: app.getVersion() });
  registerProtocol();
  registerIpc();
  buildMenu();
  const open = process.env.TERN_FRESH ? [] : store.getOpenWindows();
  if (open.length) for (const id of open) createWindow(id);
  else createWindow(null);
});
