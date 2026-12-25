// End-to-end check of tabs with several terminals and what else decides which terminals are on screen: Focus Mode,
// grouping, a workspace, a tab dragged to another project or closed; and of a pane as the place the
// keyboard, a dropped file, a link and an ending shell are in. The tabs themselves are in tests/splits.mjs. The scenarios
// run at the same time, each in a Tern of its own.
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
const panes = (s) => s.splits.shown;
const all = (s) => s.splits.all;

// ---------- a task shows the panes of its own terminals ----------
async function focusMode() {
  const A = repo('a');
  const t = await launch('focus', { folder: A, activeTerminalId: 'dev', groups: [{ id: 'gA', name: 'A', color: 'blue' }],
    terminals: [{ id: 'dev', cwd: A, group: 'gA', title: 'Dev' }, { id: 'tests', cwd: A, group: 'gA', title: 'Tests' }, { id: 'logs', cwd: A, group: 'gA', title: 'Logs' }] });
  await t.action('join_tab:tests');
  await t.action('join_tab:logs');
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
  check(same(s.tabBar, ['Dev']) && same(panes(s), ['dev', 'logs']) && same(s.splits.rows.map((r) => r.name), ['Dev', 'Logs']), `focus: a task shows the panes of its own terminals only (list ${s.splits.rows.map((r) => r.name)}, panes ${panes(s)})`);
  await t.shot('1-task');

  // The divider between them, with the pane that was between them not shown.
  const [x, y] = byId(s, 'logs').grid;
  const pad = byId(s, 'dev').grid[0] - 225; // The project list is 220 wide, then its divider.
  await t.send({ cmd: 'mouse', kind: 'drag', x: x - pad - 3, y: y + 60, to_x: x - pad + 157, to_y: y + 60 });
  s = await t.state();
  check(s.splits.shares[0] > s.splits.shares[1] * 1.3, `focus: the divider between them drags (${s.splits.shares})`);

  // A pane split in the task is the task's.
  await t.pick('logs');
  await t.key('d', 'cmd');
  s = await t.waitFor((s) => s.terminals.length === 4 && prompt(active(s)));
  const extra = active(s).id;
  check(s.tabBar.length === 1 && same(panes(s), ['dev', 'logs', extra]), `focus: ⌘D opens one more in the task and its tab (tabs ${s.tabBar}, panes ${panes(s)})`);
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
  await t.action('join_tab:a2');
  await t.pick('b1');
  await t.action('join_tab:b2');
  let s = await t.state();
  check(same(panes(s), ['b1', 'b2']), `together: each project has its own split (${panes(s)})`);

  await t.pick('a1');
  s = await t.state();
  // Both moved to another project, one after the other: the first to go leaves the split.
  await t.send({ cmd: 'tab', index: s.terminals.findIndex((x) => x.id === 'a2'), op: 'move', value: 'gB' });
  s = await t.waitFor((s) => all(s).length === 1);
  check(same(all(s), [['b1', 'b2']]) && active(s)?.id === 'a1' && s.splits.onScreen.length === 1, `together: one moved to another project leaves the split (${JSON.stringify(s.splits)})`);
}

// ---------- a workspace's tabs are those of all its folders ----------
async function workspace() {
  const [A, B] = [repo('w/a'), repo('w/b')];
  const file = path.join(work, 'w', 'Both.code-workspace');
  fs.writeFileSync(file, JSON.stringify({ folders: [{ name: 'A', path: A }, { name: 'B', path: B }] }));
  const t = await launch('workspace', { folder: A, activeTerminalId: 'a1', sections: [{ id: 'sx', name: 'Both', file }],
    groups: [{ id: 'gA', name: 'A', color: 'blue', section: 'sx' }, { id: 'gB', name: 'B', color: 'green', section: 'sx' }],
    terminals: [{ id: 'a1', cwd: A, group: 'gA' }, { id: 'a2', cwd: A, group: 'gA' }, { id: 'b1', cwd: B, group: 'gB' }, { id: 'b2', cwd: B, group: 'gB' }] });
  await t.action('join_tab:a2');
  await t.pick('b1');
  await t.action('join_tab:b2');
  let s = await t.waitFor((s) => s.workspace === 'Both' && s.tabBar.length === 2);
  check(s.tabBar.length === 2 && same(panes(s), ['b1', 'b2']), `workspace: both folders' tabs are in the bar (${panes(s)}; ${s.tabBar.length} tabs)`);
  await t.pick('a1');
  await t.action('join_tab:b1');
  s = await t.state();
  check(same(panes(s), ['a1', 'a2', 'b1', 'b2']) && s.tabBar.length === 1, `workspace: a tab can hold terminals of different folders, moved with their own tab (${panes(s)})`);
  await t.shot('2-workspace');
}

// ---------- the terminals in no group, made a project ----------
async function loose() {
  const A = repo('l/a');
  const t = await launch('loose', { folder: A, activeTerminalId: 't1', terminals: [{ id: 't1', cwd: A }, { id: 't2', cwd: A }] });
  await t.action('join_tab:t2');
  let s = await t.state();
  await t.send({ cmd: 'tab', index: 0, op: 'group_project' });
  s = await t.waitFor((s) => s.groups.length === 1);
  check(s.groups.length === 1 && same(panes(s), ['t1', 't2']), `loose: terminals made a project stay split (${panes(s)})`);
}

// ---------- a whole tab: dragged to another project, and closed ----------
async function whole() {
  const [A, B] = [repo('w/a'), repo('w/b')];
  const t = await launch('whole', { folder: A, activeTerminalId: 'a1', groups: [{ id: 'gA', name: 'A', color: 'blue' }, { id: 'gB', name: 'B', color: 'green' }],
    terminals: [{ id: 'a1', cwd: A, group: 'gA' }, { id: 'a2', cwd: A, group: 'gA' }, { id: 'a3', cwd: A, group: 'gA' }, { id: 'a4', cwd: A, group: 'gA' }, { id: 'b1', cwd: B, group: 'gB' }] });
  await t.action('join_tab:a2');
  await t.action('join_tab:a3');
  await t.pick('a1');
  let s = await t.state();
  const onto = async (from, project) => {
    const to = s.rail.find((r) => r.name === project);
    await t.send({ cmd: 'mouse', kind: 'drag', x: from.x + 30, y: from.y + from.h / 2, to_x: to.x + 60, to_y: to.y + to.h / 2 });
  };
  const group = (s, id) => byId(s, id).group;
  // One from the list, to the other project in the list on the left.
  await onto(s.splits.rows[2], 'B');
  s = await t.waitFor((s) => group(s, 'a3') === 'gB');
  check(group(s, 'a3') === 'gB' && same(all(s), [['a1', 'a2']]) && panes(s).length === 2, `whole: one dragged to another project leaves the tab (${JSON.stringify(all(s))})`);
  // The tab, with both that are left.
  await onto(s.tabRects[0], 'B');
  s = await t.waitFor((s) => group(s, 'a1') === 'gB' && group(s, 'a2') === 'gB');
  check(['a1', 'a2'].every((id) => group(s, id) === 'gB') && group(s, 'a4') === 'gA' && same(all(s), [['a1', 'a2']]), `whole: a tab dragged there takes its terminals along, still together (${JSON.stringify(all(s))}, ${s.terminals.map((x) => `${x.id}:${x.group}`)})`);

  // Its × asks, and closes them all.
  await t.pick('a1');
  s = await t.state();
  const tab = s.tabRects.find((r) => r.id === 'a1');
  const close = () => t.send({ cmd: 'mouse', x: tab.x + tab.w - 14, y: tab.y + tab.h / 2 });
  const asked = async () => (await t.send({ cmd: 'state' })).prompt;
  await close();
  await sleep(200);
  const prompt = await asked();
  check(prompt?.message === 'Close this tab and its 2 terminals?', `whole: closing the tab asks first (${JSON.stringify(prompt)})`);
  await t.send({ cmd: 'prompt', answer: 'Cancel' });
  await sleep(200);
  s = await t.state();
  check(s.terminals.length === 5, `whole: and Cancel closes none (${s.terminals.length} open)`);
  await close();
  await sleep(200);
  await t.send({ cmd: 'prompt', answer: 'Close' });
  s = await t.waitFor((s) => s.terminals.length === 3 && active(s));
  check(same(s.terminals.map((x) => x.id).sort(), ['a3', 'a4', 'b1']) && group(s, active(s).id) === 'gB' && all(s).length === 0, `whole: Close closes them all, and shows the project's next tab (${s.terminals.map((x) => x.id)}, ${active(s).id})`);
}

// ---------- the pane you're in ----------
async function pane() {
  const A = repo('p/a');
  const file = path.join(A, 'notes.txt');
  fs.writeFileSync(file, 'notes\n');
  const t = await launch('pane', { folder: A, activeTerminalId: 't1', terminals: [{ id: 't1', cwd: A }] });
  await t.key('d', 'cmd');
  let s = await t.waitFor((s) => s.terminals.length === 2 && prompt(active(s)));
  const t2 = active(s).id;
  await t.key('d', 'cmd');
  s = await t.waitFor((s) => s.terminals.length === 3 && prompt(active(s)));
  const t3 = active(s).id;
  await t.pick('t1');
  s = await t.state();

  // A file dropped on another pane goes there, and so does what is typed next.
  const [x, y] = byId(s, t3).grid;
  await t.send({ cmd: 'mouse', kind: 'file_drop', x: x + 60, y: y + 60, paths: [file] });
  // The pane is narrow: the path goes on in the next row.
  const typed = (s) => byId(s, t3).screen.replace(/\s+/g, '').includes('notes.txt');
  s = await t.waitFor((s) => typed(s) && active(s)?.id === t3);
  check(typed(s) && active(s)?.id === t3, `pane: a file dropped on a pane types its path there and moves you to it (${active(s)?.id})`);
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

  // Closing one goes to the next, and from the last to the one before it.
  await t.pick(t3);
  await t.key('w', 'cmd');
  s = await t.waitFor((s) => s.terminals.length === 2 && active(s));
  check(active(s)?.id === t2 && same(panes(s), ['t1', t2]), `pane: closing the last goes to the one before it (${active(s)?.id}, ${panes(s)})`);

  // A shell that ends by itself in a pane you aren't in.
  await t.send({ cmd: 'type', text: 'sleep 1; exit\r' });
  await t.key('left', 'cmd-alt');
  s = await t.waitFor((s) => s.terminals.length === 1);
  check(active(s)?.id === 't1' && panes(s).length === 0 && all(s).length === 0, `pane: a shell that ends closes its pane, and yours stays (${active(s)?.id}, ${JSON.stringify(all(s))})`);
}

try {
  for (const r of await Promise.allSettled([focusMode(), together(), workspace(), loose(), whole(), pane()])) {
    if (r.status === 'rejected') { failures.push(String(r.reason?.stack ?? r.reason)); console.log(r.reason); }
  }
} finally {
  children.forEach((c) => c.kill());
  await cleanUp(work);
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'All checks passed');
process.exit(failures.length ? 1 : 0);
