// Checks the projects on top, through the control socket (TERN_TEST=1) with real clicks: they are the window's first
// row, beside its close, minimize and zoom buttons, and share it equally whether there are one, two or three; a
// section's name keeps its own width; a row with more than it can hold scrolls. The title bar is under them, with the
// project's buttons and then new project, Focus Mode and Settings, and the workspace's name only while it is renamed.
// The row stays over the Settings page, where a click on a project leaves it; a second click renames a project rather
// than zooming the window; a file dropped on the row opens; and on the left nothing of this shows.
// Build first: cargo build --features test-support   Usage: node tests/projects-on-top.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-top-'));

// The title bar's height, which the projects' row above it has too, and the room for the window's buttons.
const ROW = 40;
const WINDOW_BUTTONS = 80;
const WIDTH = 1200;

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const children = [];

/** A window `width` wide with a project in each of `names`, on top unless `settings` say otherwise. */
async function launch(name, names, { width = WIDTH, settings = {}, sections = [], inSection = () => undefined, branch = 'main' } = {}) {
  const base = path.join(work, name);
  const ud = path.join(base, 'ud');
  fs.mkdirSync(ud, { recursive: true });
  const dir = (n) => path.join(base, n);
  for (const n of names) {
    fs.mkdirSync(dir(n));
    execFileSync('git', ['-C', dir(n), 'init', '-q', '-b', branch]);
  }
  fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ terminalList: { projects: 'top' }, checkForUpdates: false, ...settings }));
  const terminals = names.map((n) => ({ id: `t-${n}`, cwd: dir(n), group: `g-${n}` }));
  const groups = names.map((n) => ({ id: `g-${n}`, name: n, section: inSection(n) }));
  const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
  const ws = { id: 'w', name: 'my workspace', folder: base, terminals, groups, sections, activeTerminalId: terminals[0].id, openFiles: [], layout, bounds: { x: 60, y: 60, width, height: 760 } };
  fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [ws] }));

  const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
  children.push(child);
  let conn;
  for (let i = 0; i < 100 && !conn; i++) {
    await sleep(100);
    conn = await new Promise((res) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', () => res(null)); });
  }
  if (!conn) throw new Error(`no control socket (${name})`);
  let buf = '';
  const waiting = [];
  conn.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); waiting.shift()(JSON.parse(l)); } });
  const send = (o) => new Promise((r) => { waiting.push(r); conn.write(JSON.stringify(o) + '\n'); });
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 6000) => { const t0 = Date.now(); let s; while (Date.now() - t0 < ms) { s = await state(); if (s && pred(s)) return s; await sleep(80); } return s; };
  const shot = (n) => send({ cmd: 'screenshot', path: path.join(shots, `top-${n}.png`) });
  const click = (x, y, more = {}) => send({ cmd: 'mouse', kind: 'click', x, y, ...more });
  const on = (r, more) => click(r.x + r.w / 2, r.y + r.h / 2, more);
  const key = (k, mods) => send({ cmd: 'key', key: k, mods });
  const quit = async () => { await send({ cmd: 'quit' }); conn.end(); };
  // Drawn, so that the rows are where the state says they are.
  const ready = async (n) => { await waitFor((s) => s.terminals.length === names.length); await shot(name); return waitFor((s) => s.rail.length === n && s.rail.every((r) => r.w > 0)); };
  return { send, state, waitFor, shot, click, on, key, quit, ready, dir };
}

const projects = (s) => s.rail.filter((r) => r.kind === 'project');
const at = (rows) => rows.map((r) => `${r.name}@${Math.round(r.x)}+${Math.round(r.w)}`).join(' ');
const equal = (rows) => rows.every((r) => Math.abs(r.w - rows[0].w) < 1.5);
/** They start after the window's buttons and end at its right edge, give or take the row's padding. */
const fills = (rows, width = WIDTH) => {
  const [first, last] = [rows[0], rows[rows.length - 1]];
  return first.x >= WINDOW_BUTTONS && first.x < WINDOW_BUTTONS + 12 && last.x + last.w <= width && last.x + last.w > width - 20;
};
const inFirstRow = (rows) => rows.every((r) => r.y >= 0 && r.y + r.h <= ROW);

// ---------- three, two and one of them, and what is under them ----------
async function shares() {
  const t = await launch('three', ['terminal', 'terminal_app', 'tern_website']);
  let s = await t.ready(3);
  check(inFirstRow(s.rail) && equal(s.rail) && fills(s.rail), `three projects are the window's first row, a third each (${at(s.rail)})`);
  check(s.tabRects[0]?.y >= 2 * ROW, `the tabs are under the title bar, which is under them (y=${Math.round(s.tabRects[0]?.y)})`);

  await t.on(s.rail[1]);
  s = await t.waitFor((s) => s.projects[1].active);
  check(s.projects[1].active, 'a click on one shows it');
  // At the ends of a share, not only on its name.
  await t.click(s.rail[2].x + 14, s.rail[2].y + 14);
  s = await t.waitFor((s) => s.projects[2].active);
  check(s.projects[2].active, 'so does a click near the edge of its share');

  // In the title bar's place a second click zooms the window; on a project it renames it.
  const before = at(s.rail);
  await t.on(s.rail[1]);
  await t.on(s.rail[1], { count: 2 });
  s = await t.waitFor((s) => s.renaming === 'group');
  await t.shot('three-renaming');
  s = await t.state();
  check(s.renaming === 'group' && at(s.rail) === before, `a second click renames it and leaves the window as it was (${s.renaming}, ${at(s.rail)})`);
  await t.key('enter');
  s = await t.waitFor((s) => s.renaming === '');

  // Dragged, a project changes places; the window doesn't move.
  const [from, to] = [s.rail[2], s.rail[0]];
  await t.send({ cmd: 'mouse', kind: 'drag', x: from.x + from.w / 2, y: 20, to_x: to.x + to.w * 0.2, to_y: 20 });
  await t.shot('three-dragged');
  s = await t.waitFor((s) => s.rail[0].name === 'tern_website');
  check(s.rail.map((r) => r.name).join() === 'tern_website,terminal,terminal_app' && equal(s.rail), `one dragged across changes places (${at(s.rail)})`);

  // The row takes files from Finder, as the title bar does.
  const file = path.join(t.dir('terminal'), 'notes.md');
  fs.writeFileSync(file, '# notes\n');
  await t.send({ cmd: 'mouse', kind: 'file_drop', x: 600, y: 20, paths: [file] });
  s = await t.waitFor((s) => s.tabs.includes('notes.md'));
  check(s.tabs.includes('notes.md'), `a file dropped on the row opens in the editor (${JSON.stringify(s.tabs)})`);

  // Settings is the last button of the title bar. The projects stay over the page, and a click on one leaves it.
  await t.click(WIDTH - 21, ROW + 20);
  s = await t.waitFor((s) => s.settingsPage);
  check(!!s.settingsPage, 'the settings button is at the end of the title bar');
  await t.shot('three-settings');
  s = await t.state();
  check(s.rail.length === 3 && inFirstRow(s.rail) && fills(s.rail), `the projects stay in their row over the Settings page (${at(s.rail)})`);
  await t.on(s.rail[1]);
  s = await t.waitFor((s) => !s.settingsPage && s.projects[1].active);
  check(!s.settingsPage && s.projects[1].active, 'and a click on one leaves it and shows the project');
  // Focus Mode is before it, and new project before that.
  await t.click(WIDTH - 51, ROW + 20);
  s = await t.waitFor((s) => s.focusMode.on);
  check(s.focusMode.on, 'the Focus Mode button is before the settings button');
  await t.shot('three-focus-empty');
  await t.click(WIDTH - 51, ROW + 20);
  s = await t.waitFor((s) => !s.focusMode.on && s.rail.length === 3);

  // The workspace's name is not shown, so its rename field has to be.
  await t.send({ cmd: 'action', name: 'rename_workspace' });
  s = await t.waitFor((s) => s.renaming === 'workspace');
  await t.shot('three-rename-workspace');
  check(s.renaming === 'workspace', 'Rename workspace… asks for the name');
  // The field holds the name selected: a click in it, at the left of the title bar, keeps the rename going.
  await t.click(60, ROW + 20);
  await sleep(200);
  check((await t.state()).renaming === 'workspace', 'in a field at the left of the title bar');
  await t.key('enter');
  await t.waitFor((s) => s.renaming === '');

  // Two, then one.
  await t.send({ cmd: 'project', op: 'close', index: 2 });
  await t.send({ cmd: 'prompt', answer: 'Close' });
  s = await t.waitFor((s) => s.rail.length === 2);
  await t.shot('two');
  s = await t.state();
  check(s.rail.length === 2 && equal(s.rail) && fills(s.rail), `two take half each (${at(s.rail)})`);
  await t.send({ cmd: 'project', op: 'close', index: 1 });
  await t.send({ cmd: 'prompt', answer: 'Close' });
  s = await t.waitFor((s) => s.rail.length === 1);
  await t.shot('one');
  s = await t.state();
  check(s.rail.length === 1 && fills(s.rail), `one takes the whole row (${at(s.rail)})`);

  // On the left the title bar is the first row again.
  await t.send({ cmd: 'settings', op: 'projects', value: 'left' });
  await t.shot('left');
  s = await t.waitFor((s) => !s.projectsOnTop && s.tabRects[0]?.y < 2 * ROW);
  check(s.rail[0].x < 20 && s.rail[0].y >= ROW && s.tabRects[0].y < 2 * ROW, `on the left, the list and the tabs are under the title bar alone (${at(s.rail)}, tabs at y=${Math.round(s.tabRects[0].y)})`);
  await t.quit();
}

// ---------- a section ----------
async function section() {
  const t = await launch('section', ['alone', 'api', 'web'], { sections: [{ id: 's', name: 'Shop' }], inSection: (n) => (n === 'alone' ? undefined : 's') });
  let s = await t.ready(4);
  const name = s.rail.find((r) => r.kind === 'section');
  check(equal(projects(s)) && fills(s.rail) && name.w < 100, `a section's name keeps its own width and the projects share the rest (${at(s.rail)})`);
  await t.on(name);
  await t.shot('section-folded');
  s = await t.waitFor((s) => s.rail.length === 2);
  const [alone] = projects(s);
  check(s.rail.length === 2 && alone.w > WIDTH / 2, `folded, what it holds gives its room to the others (${at(s.rail)})`);
  await t.quit();
}

// ---------- more than the row holds ----------
async function many() {
  const names = Array.from({ length: 14 }, (_, i) => `project-${i + 1}`);
  const t = await launch('many', names);
  let s = await t.ready(14);
  check(equal(s.rail) && s.rail[0].w >= 159 && s.rail[13].x > WIDTH, `fourteen keep a width their names can be read at, and go on past the edge (${at(s.rail.slice(0, 2))} … ${at(s.rail.slice(-1))})`);
  await t.send({ cmd: 'mouse', kind: 'scroll', x: 600, y: 20, lines: -200 });
  await t.shot('many-scrolled');
  s = await t.waitFor((s) => s.rail[13].x + s.rail[13].w <= WIDTH);
  check(s.rail[13].x + s.rail[13].w <= WIDTH, `the row scrolls to the last (${at(s.rail.slice(-1))})`);
  await t.on(s.rail[13]);
  s = await t.waitFor((s) => s.projects[13].active);
  check(s.projects[13].active, 'and a click shows it');
  await t.quit();
}

// ---------- the narrowest window, on a branch with a long name ----------
async function narrow() {
  const width = 640;
  const t = await launch('narrow', ['terminal', 'terminal_app', 'tern_website'], { width, branch: 'feat/129-projects-fill-the-whole-top-row' });
  let s = await t.ready(3);
  check(equal(s.rail) && fills(s.rail, width), `in the narrowest window they still share the row (${at(s.rail)})`);
  await t.waitFor((s) => s.branch?.label);
  await sleep(300);
  await t.shot('narrow');
  await t.click(width - 21, ROW + 20);
  s = await t.waitFor((s) => s.settingsPage, 2000);
  check(!!s.settingsPage, 'and the settings button is in reach there, whatever the branch is called');
  await t.quit();
}

try {
  // Each has a Tern of its own.
  await Promise.all([shares(), section(), many(), narrow()]);
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  await sleep(300);
  for (const child of children) child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
