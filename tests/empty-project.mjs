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
    check(JSON.stringify(s.tabs) === '["a.md"]' && s.panel === 'files', `its file and panel stay (${JSON.stringify(s.tabs)} ${s.panel})`);
    check(s.groups.find((g) => g.id === 'gA')?.folder === A, 'it keeps its folder');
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
