// End-to-end check: launches the built app against a throwaway git repo and data folder.
// Usage: npm run e2e  (screenshots go to $TERN_SHOTS or ./e2e/shots)
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import electronPath from 'electron';
import { _electron as electron } from 'playwright-core';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-e2e-'));
const shots = process.env.TERN_SHOTS ?? path.join(root, 'e2e', 'shots');
fs.mkdirSync(shots, { recursive: true });

const repo = path.join(work, 'demo-app');
const other = path.join(work, 'notes');
const userData = path.join(work, 'user-data');
fs.mkdirSync(path.join(repo, 'src'), { recursive: true });
fs.mkdirSync(other, { recursive: true });
fs.mkdirSync(userData, { recursive: true });
fs.writeFileSync(path.join(repo, 'README.md'), '# Demo app\n\nA small project for testing Tern.\n');
fs.writeFileSync(path.join(repo, 'src', 'server.ts'), "export function start(port: number) {\n  console.log('listening', port);\n}\n");
fs.writeFileSync(path.join(repo, 'package.json'), '{\n  "name": "demo-app"\n}\n');
fs.writeFileSync(path.join(other, 'todo.md'), '- buy milk\n');
const git = (...args) => execFileSync('git', ['-C', repo, ...args], { stdio: 'pipe' });
git('init', '-q', '-b', 'main');
git('-c', 'user.email=t@t', '-c', 'user.name=t', 'add', '.');
git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'init');
fs.writeFileSync(path.join(repo, 'src', 'server.ts'), "export function start(port = 3000) {\n  console.log('listening on', port);\n}\n");
fs.writeFileSync(path.join(repo, 'src', 'routes.ts'), 'export const routes = [];\n');

const now = Date.now();
const state = {
  version: 1,
  workspaces: [
    {
      id: 'ws-demo',
      name: 'demo-app',
      terminals: [
        { id: 't1', cwd: repo },
        { id: 't2', cwd: other, title: 'notes' },
        { id: 't3', cwd: path.join(work, 'deleted-folder') },
      ],
      activeTerminalId: 't1',
      openFiles: [],
      activeFile: null,
      layout: { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 },
      createdAt: now,
      lastOpenedAt: now,
    },
    {
      id: 'ws-old',
      name: 'blog',
      terminals: [{ id: 'b1', cwd: other }],
      activeTerminalId: 'b1',
      openFiles: [],
      activeFile: null,
      layout: { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 },
      createdAt: now - 86400e3 * 3,
      lastOpenedAt: now - 86400e3 * 3,
    },
  ],
  openWindows: ['ws-demo'],
};
fs.writeFileSync(path.join(userData, 'workspaces.json'), JSON.stringify(state));

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};

async function launch() {
  // TERN_APP runs the packaged app instead, e.g. release/mac-arm64/Tern.app/Contents/MacOS/Tern
  const app = await electron.launch({
    executablePath: process.env.TERN_APP ?? electronPath,
    args: process.env.TERN_APP ? [] : [root],
    cwd: root,
    env: { ...process.env, TERN_USER_DATA: userData },
  });
  const page = await app.firstWindow();
  page.on('console', (m) => {
    if (m.type() === 'error') console.log('  [renderer error]', m.text());
  });
  page.on('pageerror', (e) => console.log('  [page error]', e.message));
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setContentSize(1440, 880));
  await page.waitForSelector('body[data-ready="1"]', { timeout: 20000 });
  return { app, page };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// Monaco draws spaces as non-breaking spaces.
const editorText = async (page) => (await page.locator('.monaco-editor .view-lines').first().innerText()).replace(/\u00a0/g, ' ');

async function typeInTerminal(page, text) {
  await page.click('.term-host.active .xterm-screen');
  await page.keyboard.type(text, { delay: 5 });
  await page.keyboard.press('Enter');
}

try {
  let { app, page } = await launch();
  await page.waitForSelector('.term-item', { timeout: 10000 });
  check((await page.locator('.term-item').count()) === 3, 'restores three saved terminals');
  await sleep(2500);
  const railText = await page.locator('.rail').innerText();
  check(railText.includes('demo-app') && railText.includes('notes'), 'rail shows terminal names');
  check(railText.includes('main'), 'rail shows the git branch');
  await page.screenshot({ path: path.join(shots, '1-workspace.png') });

  // Terminal follows `cd`.
  await typeInTerminal(page, 'cd src && touch made-by-terminal.ts');
  await page.waitForFunction(() => document.querySelector('.term-item.active .term-path')?.textContent?.endsWith('/src'), null, { timeout: 8000 }).catch(() => {});
  check((await page.locator('.term-item.active .term-path').innerText()).endsWith('/src'), 'rail path follows cd');

  // Files panel.
  await page.click('.tb-btn:has-text("Files")');
  await page.waitForSelector('.tree-row', { timeout: 5000 });
  check((await page.locator('.panel-title').first().innerText()) === 'demo-app', 'file browser shows the repository root');
  await page.click('.tree-row[data-dir]:has-text("src")');
  await page.waitForSelector('.tree-row:has-text("made-by-terminal.ts")', { timeout: 5000 }).catch(() => {});
  check((await page.locator('.tree-row:has-text("made-by-terminal.ts")').count()) === 1, 'file browser shows a file the terminal created');
  await page.click('.tree-row:has-text("server.ts")');
  await page.waitForSelector('.monaco-editor .view-lines', { timeout: 10000 });
  await sleep(600);
  check((await editorText(page)).includes('listening on'), 'editor shows file contents');
  await page.screenshot({ path: path.join(shots, '2-files-editor.png') });

  // Edit and save.
  await page.click('.monaco-editor .view-lines');
  await page.keyboard.press('Meta+ArrowDown');
  await page.keyboard.type('// saved from tern\n');
  check((await page.locator('.tab.active.dirty').count()) === 1, 'tab shows unsaved changes');
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].webContents.send('menu', 'saveFile'));
  await sleep(700);
  check(fs.readFileSync(path.join(repo, 'src', 'server.ts'), 'utf8').includes('// saved from tern'), 'Cmd+S saves the file');
  check((await page.locator('.tab.active.dirty').count()) === 0, 'tab is clean after saving');

  // A change made outside the editor appears in the open tab.
  fs.writeFileSync(path.join(repo, 'README.md'), '# Demo app\n\nChanged by another program.\n');
  await page.click('.tree-row:has-text("README.md")');
  await sleep(2600);
  check((await editorText(page)).includes('Changed by another program'), 'open file picks up outside changes');

  // Git panel and diff.
  await page.click('.tb-btn:has-text("Git")');
  await page.waitForSelector('.git-row', { timeout: 5000 });
  await sleep(800);
  const gitText = await page.locator('.git-body').innerText();
  check(gitText.includes('Changes') && gitText.includes('server.ts'), 'git panel lists changed files');
  check(gitText.includes('New files') && gitText.includes('routes.ts'), 'git panel lists new files');
  const badge = await page.locator('.tb-btn .badge').innerText();
  check(Number(badge) >= 3, `git button shows a change count (${badge})`);
  await page.click('.git-section:has-text("Changes") .git-row:has-text("server.ts")');
  await page.waitForSelector('.monaco-diff-editor', { timeout: 10000 });
  await sleep(1200);
  check((await page.locator('.tab.active.diff').count()) === 1, 'clicking a changed file opens its diff');
  await page.screenshot({ path: path.join(shots, '3-git-diff.png') });

  // `tern <file>` opens a file from the terminal.
  await typeInTerminal(page, 'tern ../package.json');
  await page.waitForSelector('.tab.active:has-text("package.json")', { timeout: 5000 }).catch(() => {});
  check((await page.locator('.tab.active:has-text("package.json")').count()) === 1, 'tern command opens a file in the editor');

  // Missing folder falls back to home, and a new terminal opens.
  const before = await page.locator('.term-item').count();
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].webContents.send('menu', 'newTerminal'));
  await sleep(800);
  check((await page.locator('.term-item').count()) === before + 1, 'Cmd+T opens a new terminal');

  // Workspace menu lists other recent workspaces.
  await page.click('.ws-name');
  await page.waitForSelector('.menu', { timeout: 3000 });
  check((await page.locator('.menu').innerText()).includes('blog'), 'workspace menu lists recent workspaces');
  await page.screenshot({ path: path.join(shots, '4-workspace-menu.png') });
  await page.keyboard.press('Escape');

  await sleep(800);
  await app.close();

  const saved = JSON.parse(fs.readFileSync(path.join(userData, 'workspaces.json'), 'utf8'));
  const ws = saved.workspaces.find((w) => w.id === 'ws-demo');
  check(ws.terminals.length === 4, `saved state keeps all terminals (${ws.terminals.length})`);
  check(ws.terminals[0].cwd === path.join(repo, 'src'), 'saved state has the folder the terminal moved to');
  check(ws.terminals.find((t) => t.id === 't2')?.title === 'notes', 'saved state keeps the terminal name');
  check(ws.terminals.find((t) => t.id === 't3')?.cwd === path.join(work, 'deleted-folder'), 'saved state keeps a missing folder instead of replacing it with home');
  check(ws.folder === path.join(repo, 'src'), 'saved state records the workspace folder');
  check(ws.openFiles.some((f) => f.endsWith('server.ts')) && ws.openFiles.some((f) => f.endsWith('package.json')), 'saved state keeps open files');
  check(ws.layout.panel === 'git', 'saved state keeps the open panel');
  check(saved.openWindows.includes('ws-demo'), 'saved state remembers the open window');

  // Relaunch: everything comes back.
  ({ app, page } = await launch());
  await page.waitForSelector('.term-item', { timeout: 10000 });
  await sleep(1500);
  check((await page.locator('.term-item').count()) === 4, 'relaunch restores terminals');
  check((await page.locator('.term-item').first().locator('.term-path').innerText()).endsWith('/src'), 'relaunch opens the terminal in its saved folder');
  check((await page.locator('.tab').count()) >= 2, 'relaunch reopens files');
  await page.screenshot({ path: path.join(shots, '5-relaunch.png') });

  // Welcome window.
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].webContents.send('menu', 'toggleGit'));
  const welcome = await Promise.all([
    app.waitForEvent('window'),
    app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].webContents.executeJavaScript('window.tern.newWindow()')),
  ]).then(([w]) => w);
  await welcome.waitForSelector('body[data-ready="1"]', { timeout: 10000 });
  const wText = await welcome.locator('.recent-list').innerText();
  check(wText.includes('demo-app') && wText.includes('Open in another window') && wText.includes('blog'), 'welcome lists recent workspaces');
  await welcome.screenshot({ path: path.join(shots, '6-welcome.png') });
  await app.close();
} catch (err) {
  console.error(err);
  failures.push(String(err));
} finally {
  if (!process.env.TERN_KEEP) fs.rmSync(work, { recursive: true, force: true });
}

console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
console.log(`Screenshots: ${shots}`);
process.exit(failures.length ? 1 : 0);
