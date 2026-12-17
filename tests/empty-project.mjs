// Checks a project with no terminal through the control socket (TERN_TEST=1): closing a project's last terminal
// (or its shell exiting) keeps the project in the list, on screen, with its open files and its panel, while a project
// emptied by moving its terminals away goes as before.
// Build first: cargo build --features test-support   Usage: node tests/empty-project.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-empty-'));
const failures = [];
const check = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) failures.push(what); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const repo = (name, files) => {
  const dir = path.join(work, name);
  fs.mkdirSync(dir, { recursive: true });
  for (const f of files) fs.writeFileSync(path.join(dir, f), `# ${f}\n`);
  execFileSync('git', ['-C', dir, 'init', '-q', '-b', 'main']);
  return dir;
};
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };

async function launch(ud) {
  const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
  let send;
  for (let i = 0; i < 100 && !send; i++) {
    await sleep(100);
    try {
      const c = await new Promise((res, rej) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', rej); });
      let buf = ''; const w = [];
      c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
      send = (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); });
    } catch {}
  }
  if (!send) throw new Error('no control socket');
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 6000) => { const t0 = Date.now(); let s; while (Date.now() - t0 < ms) { s = await state(); if (s && pred(s)) return s; await sleep(100); } return s; };
  const quit = async () => { await sleep(700); await send({ cmd: 'quit' }); await sleep(600); child.kill(); try { fs.rmSync(path.join(ud, 'tern.sock')); } catch {} };
  return { send, state, waitFor, quit };
}
const setup = (name, ws, settings = {}) => {
  const ud = path.join(work, name);
  fs.mkdirSync(ud, { recursive: true });
  fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name, layout, openFiles: [], ...ws }] }));
  fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ ...settings, checkForUpdates: false }));
  return ud;
};
const proj = (s) => s.projects.map((p) => `${p.name}:${p.count}${p.active ? '*' : ''}`).join(' ');

try {
  const A = repo('A', ['a.md']);
  const B = repo('B', ['b.md']);
  const C = repo('C', ['c.md']);

  // Closing a project's last terminal keeps the project, its file and its panel.
  {
    const ud = setup('keeps', { folder: A, activeTerminalId: 'a',
      terminals: [{ id: 'a', cwd: A, group: 'gA' }, { id: 'b', cwd: B, group: 'gB' }, { id: 'b2', cwd: B, group: 'gB' }],
      groups: [{ id: 'gA', name: 'A', color: 'blue' }, { id: 'gB', name: 'B' }] });
    const t = await launch(ud);
    await t.waitFor((s) => s.terminals.length === 3);
    await t.send({ cmd: 'open', path: path.join(A, 'a.md') });
    await t.send({ cmd: 'action', name: 'toggle_files' });
    await t.waitFor((s) => s.tabs.includes('a.md') && s.panel === 'files');
    await t.send({ cmd: 'action', name: 'close_terminal' });
    let s = await t.waitFor((s) => s.terminals.length === 2);
    await sleep(300);
    s = await t.state();
    check(proj(s) === 'A:0* B:2', `the project stays in the list and on screen (${proj(s)})`);
    check(!s.terminals.some((x) => x.active), 'no other project\'s terminal takes the screen');
    check(s.emptyScreen === 'No terminal open in A.', `the screen says which project has no terminal (${s.emptyScreen})`);
    await t.send({ cmd: 'mouse', kind: 'move', x: 600, y: 400 });
    await t.send({ cmd: 'screenshot', path: path.join(shots, 'empty-project-1.png') });
    // ⌘W has nothing of this project left to close, and other projects still run: the window stays.
    await t.send({ cmd: 'action', name: 'close_tab' });
    await t.waitFor((s) => s.tabs.length === 0);
    await t.send({ cmd: 'action', name: 'close_tab' });
    await sleep(400);
    check((await t.send({ cmd: 'windows' })).open === 1 && (await t.state())?.terminals.length === 2, '⌘W on an empty project leaves the window and the other terminals alone');
    await t.send({ cmd: 'open', path: path.join(A, 'a.md') });
    s = await t.waitFor((s) => s.tabs.includes('a.md'));
    check(JSON.stringify(s.tabs) === '["a.md"]' && s.panel === 'files', `its file and panel stay (${JSON.stringify(s.tabs)} ${s.panel})`);
    check(s.groups.find((g) => g.id === 'gA')?.folder === A, 'it keeps its folder');
    // Another project and back: the empty one is a row like any other.
    await t.send({ cmd: 'project', op: 'select', index: 1 });
    s = await t.waitFor((s) => s.projects[1].active);
    check(proj(s) === 'A:0 B:2*' && s.terminals.some((x) => x.active) && s.tabs.length === 0, `B shows its own tabs and files (${proj(s)})`);
    await t.send({ cmd: 'project', op: 'select', index: 0 });
    s = await t.waitFor((s) => s.projects[0].active);
    check(proj(s) === 'A:0* B:2' && s.tabBar.length === 0 && JSON.stringify(s.tabs) === '["a.md"]', `A comes back empty, with its file (${proj(s)} ${JSON.stringify(s.tabs)})`);
    check(s.files.includes('a.md'), `its file browser shows its folder (${JSON.stringify(s.files)})`);
    // ⌘T by a real key: the screen with no terminal still hears the keyboard.
    await t.send({ cmd: 'key', key: 't', mods: 'cmd' });
    s = await t.waitFor((s) => s.terminals.length === 3);
    const fresh = s.terminals.find((x) => x.active);
    check(fresh?.group === 'gA' && fresh?.cwd === A, `⌘T opens a terminal in the empty project's folder (${fresh?.group} ${fresh?.cwd})`);
    check(proj(s) === 'A:1* B:2', `and the project stays first in the list (${proj(s)})`);
    check(s.emptyScreen === null, 'with a terminal open the screen is the terminal');
    await t.send({ cmd: 'action', name: 'close_terminal' });
    await t.waitFor((s) => s.terminals.length === 2);
    // New terminal in its own menu, while another project is on screen: it opens in the empty project's folder.
    await t.send({ cmd: 'project', op: 'select', index: 1 });
    await t.waitFor((s) => s.projects[1].active);
    await t.send({ cmd: 'project', op: 'new_terminal', index: 0 });
    s = await t.waitFor((s) => s.terminals.length === 3 && s.terminals.some((x) => x.active && x.group === 'gA'));
    const menu = s.terminals.find((x) => x.active);
    check(menu?.cwd === A && proj(s) === 'A:1* B:2', `New terminal on an empty project opens in its folder, and it stays first (${menu?.cwd}, ${proj(s)})`);
    await t.send({ cmd: 'action', name: 'close_terminal' });
    await t.waitFor((s) => s.terminals.length === 2);
    // "Open a terminal here" in its file browser: the terminal is the project's.
    await t.send({ cmd: 'explorer', op: 'terminal', dir: A });
    s = await t.waitFor((s) => s.terminals.length === 3 && s.terminals.some((x) => x.active));
    check(proj(s) === 'A:1* B:2', `a terminal opened from its files joins it (${proj(s)})`);
    await t.send({ cmd: 'action', name: 'close_terminal' });
    await t.waitFor((s) => s.terminals.length === 2);
    // The keyboard comes back to the window when the Settings page closes over an empty project.
    await t.send({ cmd: 'settings_page', op: 'open' });
    await t.send({ cmd: 'settings_page', op: 'close' });
    await t.send({ cmd: 'key', key: 't', mods: 'cmd' });
    s = await t.waitFor((s) => s.terminals.length === 3);
    check(proj(s) === 'A:1* B:2', `⌘T still works after Settings was open (${proj(s)})`);
    await t.send({ cmd: 'action', name: 'close_terminal' });
    await t.waitFor((s) => s.terminals.length === 2);
    // Its folder opened from outside shows it rather than adding it again.
    await t.send({ cmd: 'project', op: 'select', index: 1 });
    await t.waitFor((s) => s.projects[1].active);
    await t.send({ cmd: 'open_urls', urls: [`file://${A}/`] });
    s = await t.waitFor((s) => s.projects[0].active);
    await sleep(300);
    s = await t.state();
    check(proj(s) === 'A:0* B:2', `its folder dropped on the Dock icon shows it (${proj(s)})`);
    // The collapsed list keeps a square for it, and ⌘1 shows it.
    await t.send({ cmd: 'action', name: 'toggle_sidebar' });
    await t.send({ cmd: 'project', op: 'select', index: 1 });
    await t.send({ cmd: 'mouse', kind: 'move', x: 600, y: 400 });
    s = await t.waitFor((s) => s.railCollapsed && s.rail.length === 2);
    check(s.rail.length === 2, `the collapsed list has a square for each project (${s.rail.length})`);
    await t.send({ cmd: 'key', key: '1', mods: 'cmd' });
    s = await t.waitFor((s) => s.projects[0].active);
    check(proj(s) === 'A:0* B:2', `⌘1 shows the empty project (${proj(s)})`);
    await t.send({ cmd: 'action', name: 'toggle_sidebar' });
    // Moving a project's only terminal away still takes the project with it: only closing keeps it.
    await t.send({ cmd: 'tab', index: 1, op: 'new_group' });
    s = await t.waitFor((s) => s.projects.length === 3);
    const lone = s.terminals[1].group;
    await t.send({ cmd: 'tab', index: 1, op: 'move', value: 'gB' });
    s = await t.waitFor((s) => !s.groups.some((g) => g.id === lone));
    check(proj(s).startsWith('A:0') && s.projects.length === 2, `a project emptied by moving its terminal goes (${proj(s)})`);
    await t.quit();
  }

  // The terminals in no group are a project too, and so is one whose shell exits.
  {
    const ud = setup('loose', { folder: C, activeTerminalId: 'x', terminals: [{ id: 'x', cwd: C }], groups: [] });
    const t = await launch(ud);
    await t.waitFor((s) => s.terminals.length === 1 && s.terminals[0].screen.trim().length > 0);
    await t.send({ cmd: 'type', text: 'exit\n' });
    const s = await t.waitFor((s) => s.terminals.length === 0);
    check(proj(s) === 'C:0*', `the project stays when its shell exits (${proj(s)})`);
    check(s.groups.length === 1 && s.groups[0].color === null && s.groups[0].folder === C, `as a project of its own, with no colour (${JSON.stringify(s.groups)})`);
    await t.quit();
  }
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  // zsh may still be writing its history: without retries the run can end in ENOTEMPTY after every check passed.
  if (!process.env.TERN_KEEP) fs.rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
