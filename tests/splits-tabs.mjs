// End-to-end check of split panes with what else decides which terminals are on screen: Focus Mode, grouping, sections
// opened as workspaces; and of a pane as the place the keyboard, a dropped file, a link and an ending shell are in.
// The panes themselves are in tests/splits.mjs. The scenarios run side by side, each in a Tern of its own.
// Build first: cargo build --features test-support   Usage: node tests/splits-tabs.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { cleanUp } from './fixtures/cleanup.mjs';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
// Short: the control socket's path has to fit in 104 characters.
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-st-'));
const failures = [];
const check = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) failures.push(what); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const repo = (name) => {
  const dir = path.join(work, name);
  fs.mkdirSync(dir, { recursive: true });
  execFileSync('git', ['-C', dir, 'init', '-q', '-b', 'main']);
  return dir;
};
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
const children = [];

async function launch(name, ws, settings = {}) {
  const ud = path.join(work, name);
  fs.mkdirSync(ud, { recursive: true });
  const window = { id: 'w', name, layout, openFiles: [], bounds: { x: 80, y: 80, width: 1280, height: 800 }, ...ws };
  fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [window] }));
  fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ ...settings, checkForUpdates: false }));
  const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
  children.push(child);
  let conn;
  for (let i = 0; i < 100 && !conn; i++) {
    await sleep(100);
    conn = await new Promise((res) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', () => res(null)); });
  }
  if (!conn) throw new Error('no control socket');
  let buf = ''; const waiting = [];
  conn.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); waiting.shift()(JSON.parse(l)); } });
  // Fails the test when the socket refuses something, so a typo here isn't taken for a pass.
  const send = (o) => new Promise((r) => { waiting.push(r); conn.write(JSON.stringify(o) + '\n'); }).then((r) => { if (r.error) check(false, `${JSON.stringify(o)}: ${r.error}`); return r; });
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 6000) => { const t0 = Date.now(); let s; while (Date.now() - t0 < ms) { s = await state(); if (s && pred(s)) return s; await sleep(80); } return s; };
  const action = (name) => send({ cmd: 'action', name });
  const key = (key, mods = '') => send({ cmd: 'key', key, mods });
  const shot = (n) => send({ cmd: 'screenshot', path: path.join(shots, `splits-tabs-${n}.png`) });
  const s = await waitFor((s) => s.terminals.length === ws.terminals.length && s.terminals.some((t) => t.active && prompt(t)));
  const pick = async (id) => { const s = await state(); return action(`select_terminal:${s.terminals.findIndex((t) => t.id === id)}`); };
  return { send, state, waitFor, action, key, shot, pick, s };
}
const prompt = (t) => /[%$] *$/m.test(t?.screen ?? '');
const active = (s) => s.terminals.find((t) => t.active);
const byId = (s, id) => s.terminals.find((t) => t.id === id);
const walk = (n) => (n == null ? [] : n.pane ? [n.pane] : [...walk(n.split.first), ...walk(n.split.second)]);
const panes = (s) => walk(s.splits.tree);
const all = (s) => s.splits.all.map(walk);

// ---------- a task shows the panes of its own terminals ----------
async function focusMode() {
  const A = repo('a');
  const t = await launch('focus', { folder: A, activeTerminalId: 'dev', groups: [{ id: 'gA', name: 'A', color: 'blue' }],
    terminals: [{ id: 'dev', cwd: A, group: 'gA', title: 'Dev' }, { id: 'tests', cwd: A, group: 'gA', title: 'Tests' }, { id: 'logs', cwd: A, group: 'gA', title: 'Logs' }] });
  await t.action('split_with:right:tests');
  await t.action('split_with:down:logs');
  let s = await t.state();
  check(same(panes(s), ['dev', 'tests', 'logs']), `focus: three panes to start with (${panes(s)})`);

  const focus = (op, more = {}) => t.send({ cmd: 'focus', op, ...more });
  await focus('toggle');
  s = await t.state();
  check(!active(s) && panes(s).length === 0, `focus: with no task yet no pane shows (${panes(s)})`);
  await focus('add');
  await focus('title', { value: 'Ship it' });
  await focus('project', { value: 'A' });
  await focus('terminal', { value: 'Dev' });
  await focus('terminal', { value: 'Logs' });
  await focus('save');
  s = await t.waitFor((s) => s.focusMode.tasks.length === 1 && active(s));
  check(same(s.tabBar, ['Dev', 'Logs']) && same(panes(s), ['dev', 'logs']), `focus: a task shows the panes of its own terminals only (tabs ${s.tabBar}, panes ${panes(s)})`);
  await t.shot('1-task');

  // Their divider is the one that was between Dev and the other two: it is still there when the task is left.
  const [x, y] = byId(s, 'logs').grid;
  const pad = byId(s, 'dev').grid[0] - 225; // The project list is 220 wide, then its divider.
  await t.send({ cmd: 'mouse', kind: 'drag', x: x - pad - 3, y: y + 60, to_x: x - pad + 157, to_y: y + 60 });
  s = await t.state();
  check(s.splits.all[0]?.split?.ratio > 0.6, `focus: the divider between them drags (${s.splits.all[0]?.split?.ratio})`);

  // A pane split in the task is the task's.
  await t.pick('logs');
  await t.key('d', 'cmd');
  s = await t.waitFor((s) => s.terminals.length === 4 && prompt(active(s)));
  const extra = active(s).id;
  check(s.tabBar.length === 3 && same(panes(s), ['dev', 'logs', extra]), `focus: ⌘D opens one more in the task, beside the pane you're in (tabs ${s.tabBar}, panes ${panes(s)})`);
  // Closing it goes to its neighbour in the task, not to a pane the task doesn't show.
  await t.pick('dev');
  await t.action('close_terminal');
  s = await t.waitFor((s) => s.terminals.length === 3);
  s = await t.waitFor((s) => active(s));
  check(active(s)?.id === 'logs' && same(panes(s), ['logs', extra]), `focus: closing a pane moves to one the task shows (${active(s)?.id}, panes ${panes(s)})`);

  await focus('toggle');
  s = await t.waitFor((s) => !s.focusMode.on);
  check(same(panes(s), ['tests', 'logs', extra]), `focus: leaving Focus Mode brings the other panes back (${panes(s)})`);
}

// ---------- a split stays while its terminals stay together ----------
async function together() {
  const [A, B] = [repo('g/a'), repo('g/b')];
  const t = await launch('group', { folder: A, activeTerminalId: 'a1', sections: [{ id: 'sx', name: 'Both' }],
    groups: [{ id: 'gA', name: 'A', color: 'blue', section: 'sx' }, { id: 'gB', name: 'B', color: 'green', section: 'sx' }],
    terminals: [{ id: 'a1', cwd: A, group: 'gA' }, { id: 'a2', cwd: A, group: 'gA' }, { id: 'b1', cwd: B, group: 'gB' }, { id: 'b2', cwd: B, group: 'gB' }] });
  await t.action('split_with:right:a2');
  await t.pick('b1');
  await t.action('split_with:down:b2');
  let s = await t.state();
  check(same(panes(s), ['b1', 'b2']), `together: each project has its own split (${panes(s)})`);

  // The section opened as a workspace: both projects' terminals are its tabs, and their splits come along.
  await t.send({ cmd: 'settings', op: 'workspaces', value: 'on' });
  s = await t.waitFor((s) => s.workspace === 'Both');
  check(s.tabBar.length === 4 && same(panes(s), ['b1', 'b2']), `together: opened as a workspace, the pane you were in stays (${panes(s)})`);
  await t.pick('a1');
  s = await t.state();
  check(same(panes(s), ['a1', 'a2']), `together: and the other project's split came along (${panes(s)})`);
  // There, a split can hold terminals of both projects; they part when the section is only a heading again.
  await t.action('split_with:down:b1');
  s = await t.state();
  check(same(panes(s), ['a1', 'b1', 'a2']), `together: a workspace's panes can be of different projects (${panes(s)})`);
  await t.shot('2-workspace');
  await t.send({ cmd: 'settings', op: 'workspaces', value: 'off' });
  s = await t.waitFor((s) => !s.workspace);
  await t.pick('a1');
  s = await t.state();
  check(same(all(s), [['a1', 'a2']]) && same(panes(s), ['a1', 'a2']), `together: and part when it is only a heading again (${JSON.stringify(all(s))})`);

  // Both moved to another project, one after the other: the first to go leaves the split.
  await t.send({ cmd: 'tab', index: s.terminals.findIndex((x) => x.id === 'a2'), op: 'move', value: 'gB' });
  s = await t.waitFor((s) => all(s).length === 0);
  check(all(s).length === 0 && active(s)?.id === 'a1' && s.splits.onScreen?.length === 1, `together: one moved to another project leaves the split (${JSON.stringify(s.splits)})`);
}

// ---------- the terminals in no group, made a project ----------
async function loose() {
  const A = repo('l/a');
  const t = await launch('loose', { folder: A, activeTerminalId: 't1', terminals: [{ id: 't1', cwd: A }, { id: 't2', cwd: A }] });
  await t.action('split_with:right:t2');
  let s = await t.state();
  await t.send({ cmd: 'tab', index: 0, op: 'group_project' });
  s = await t.waitFor((s) => s.groups.length === 1);
  check(s.groups.length === 1 && same(panes(s), ['t1', 't2']), `loose: terminals made a project stay split (${panes(s)})`);
}

// ---------- the pane you're in ----------
async function pane() {
  const A = repo('p/a');
  const file = path.join(A, 'notes.txt');
  fs.writeFileSync(file, 'notes\n');
  const t = await launch('pane', { folder: A, activeTerminalId: 't1', terminals: [{ id: 't1', cwd: A }] });
  // The keys as macOS sends them.
  await t.key('d', 'cmd');
  let s = await t.waitFor((s) => s.terminals.length === 2 && prompt(active(s)));
  const t2 = active(s).id;
  await t.key('d', 'cmd-shift');
  s = await t.waitFor((s) => s.terminals.length === 3 && prompt(active(s)));
  const t3 = active(s).id;
  check(same(panes(s), ['t1', t2, t3]), `pane: ⌘D and ⇧⌘D split right and down (${panes(s)})`);
  await t.key('left', 'cmd-alt');
  s = await t.state();
  check(active(s)?.id === 't1', `pane: ⌥⌘← goes to the pane on the left (${active(s)?.id})`);

  // A file dropped on another pane goes there, and so does what is typed next.
  const [x, y] = byId(s, t3).grid;
  await t.send({ cmd: 'mouse', kind: 'file_drop', x: x + 60, y: y + 60, paths: [file] });
  s = await t.waitFor((s) => byId(s, t3).screen.includes('notes.txt') && active(s)?.id === t3);
  check(byId(s, t3).screen.includes('notes.txt') && active(s)?.id === t3, `pane: a file dropped on a pane types its path there and moves you to it (${active(s)?.id})`);
  await t.key('u', 'ctrl');

  // ⌘ marks the link under the pointer in a pane you aren't in.
  await t.pick(t2);
  await t.send({ cmd: 'type', text: 'clear; echo https://example.com/a\r' });
  await t.waitFor((s) => /^https:\/\/example\.com\/a/m.test(byId(s, t2).screen));
  await t.key('left', 'cmd-alt');
  s = await t.state();
  const [lx, ly] = byId(s, t2).grid;
  const row = byId(s, t2).screen.split('\n').findIndex((l) => l.startsWith('https://example.com/a'));
  await t.send({ cmd: 'mouse', kind: 'move', x: lx + 30, y: ly + 17 * row + 9 });
  await t.key('modifiers', 'cmd');
  s = await t.waitFor((s) => byId(s, t2).link, 2000);
  check(active(s)?.id === 't1' && byId(s, t2).link?.includes('example.com/a'), `pane: ⌘ marks the link under the pointer in another pane (${byId(s, t2).link}, in ${active(s)?.id})`);
  await t.key('modifiers');

  // Closing a maximized pane shows the others again.
  await t.pick(t3);
  await t.key('enter', 'cmd-shift');
  s = await t.state();
  check(s.splits.maximized && same(s.splits.onScreen ?? [t3], [t3]), `pane: ⇧⌘↩ shows the pane alone (${JSON.stringify(s.splits.onScreen)})`);
  await t.action('close_terminal');
  s = await t.waitFor((s) => s.terminals.length === 2 && active(s));
  check(!s.splits.maximized && active(s)?.id === t2 && same(panes(s), ['t1', t2]), `pane: closed while maximized, the others show again (${active(s)?.id}, ${JSON.stringify(s.splits)})`);

  // A shell that ends by itself in a pane you aren't in.
  await t.send({ cmd: 'type', text: 'sleep 1; exit\r' });
  await t.key('left', 'cmd-alt');
  s = await t.waitFor((s) => s.terminals.length === 1);
  check(active(s)?.id === 't1' && panes(s).length === 0 && all(s).length === 0, `pane: a shell that ends closes its pane, and yours stays (${active(s)?.id}, ${JSON.stringify(all(s))})`);
}

try {
  for (const r of await Promise.allSettled([focusMode(), together(), loose(), pane()])) {
    if (r.status === 'rejected') { failures.push(String(r.reason?.stack ?? r.reason)); console.log(r.reason); }
  }
} finally {
  children.forEach((c) => c.kill());
  await cleanUp(work);
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'All checks passed');
process.exit(failures.length ? 1 : 0);
