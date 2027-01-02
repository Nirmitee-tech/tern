// End-to-end check of which side the terminal is on in one project: the title bar's button and its menu, with real
// clicks. What is chosen there is that project's alone, is saved with it, and gives way to the setting again.
// (tests/editor-position.mjs checks the setting and the sizes on every side.)
// Build first: cargo build --features test-support
// Usage: node tests/terminal-side.mjs [path-to-binary]   Screenshots go to $TERN_SHOTS (default /tmp).
import { spawn } from 'node:child_process';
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-side-'));
const userData = path.join(work, 'ud');
fs.mkdirSync(userData);
const stateFile = path.join(userData, 'state.json');
const folder = (name) => {
  const dir = path.join(work, name);
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, `${name}.txt`), `${name}\n`);
  return dir;
};
const [api, web, docs] = [folder('api'), folder('web'), folder('docs')];
// Each with a file open, so there is an editor to be beside. The third is in no group.
fs.writeFileSync(stateFile, JSON.stringify({
  version: 1,
  openWindows: ['w'],
  workspaces: [{
    id: 'w', name: 'sides', folder: api,
    terminals: [{ id: 't1', cwd: api, group: 'g1' }, { id: 't2', cwd: web, group: 'g2' }, { id: 't3', cwd: docs }],
    groups: [{ id: 'g1', name: 'api', folder: api }, { id: 'g2', name: 'web', folder: web }],
    activeTerminalId: 't1', openFiles: [],
    projects: { g1: { openFiles: [path.join(api, 'api.txt')] }, g2: { openFiles: [path.join(web, 'web.txt')] }, '': { openFiles: [path.join(docs, 'docs.txt')] } },
    layout: { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 },
  }],
}));

// Where things are in the window (1400 × 880): the button before Remote Access, and its menu's rows under it.
const BUTTON = { x: 1222, y: 20 };
const ROW = { left: 0, right: 1, top: 2, bottom: 3, same: 4 };
const MENU = { x: 1150, first: 50, each: 22.5, line: 6.5 };

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function connect() {
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    try {
      const c = await new Promise((res, rej) => { const s = net.connect(path.join(userData, 'tern.sock'), () => res(s)); s.once('error', rej); });
      let buf = '';
      const w = [];
      c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
      return { send: (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); }), close: () => c.end() };
    } catch {}
  }
  throw new Error('no control socket');
}

const launch = () => spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: userData, TERN_TEST: '1' }, stdio: 'ignore' });
let child = launch();
try {
  let { send, close } = await connect();
  const state = async () => (await send({ cmd: 'state' })).workspaces?.[0];
  const waitFor = async (pred, ms = 5000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (s && pred(s)) return s;
      await sleep(100);
    }
    return s;
  };
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, `terminal-side-${name}.png`) });
  const shownTerminal = (s) => s.terminals.find((t) => t.active);
  // Which side of the window the shown project's terminal is drawn on. The list on the left takes the first 220.
  const side = (s) => {
    const [x, y] = shownTerminal(s).grid;
    return x > 600 ? 'right' : y > 300 ? 'bottom' : s.editorPosition.shown === 'below' ? 'top' : 'left';
  };
  const brief = (s) => `${side(s)}, ${JSON.stringify(s.editorPosition)}`;
  const project = async (n) => {
    await send({ cmd: 'key', key: String(n), mods: 'cmd' });
    return waitFor((s) => shownTerminal(s)?.id === `t${n}` && s.tabs.length === 1);
  };
  const choose = async (row, done) => {
    await send({ cmd: 'mouse', kind: 'click', ...BUTTON });
    await sleep(250);
    if (row === 'right') await shot('1-menu');
    const n = ROW[row];
    await send({ cmd: 'mouse', kind: 'click', x: MENU.x, y: MENU.first + n * MENU.each + (row === 'same' ? MENU.line : 0) });
    return waitFor(done, 3000);
  };
  const savedFor = (group) => JSON.parse(fs.readFileSync(stateFile, 'utf8')).workspaces[0].projects?.[group]?.editorPosition;

  let s = await waitFor((s) => s.tabs.length === 1 && shownTerminal(s));
  check(side(s) === 'left' && s.editorPosition.own === null, `a project follows the setting at first (${brief(s)})`);

  for (const [row, at] of [['right', 'left'], ['top', 'below'], ['bottom', 'above'], ['left', 'beside']]) {
    s = await choose(row, (s) => s.editorPosition.own === at);
    s = await state();
    check(s.editorPosition.own === at && side(s) === row, `the title bar's menu puts the terminal on the ${row} (${brief(s)})`);
    await shot(`2-${row}`);
  }
  s = await choose('right', (s) => s.editorPosition.own === 'left');
  const settings = (await send({ cmd: 'settings', op: 'check' })).file;
  check(settings.editor.position === 'beside', `the setting stays as it was (${settings.editor.position})`);

  s = await project(2);
  check(side(s) === 'left' && s.editorPosition.own === null, `and so does the other project (${brief(s)})`);
  await send({ cmd: 'settings', op: 'editor_position', value: 'below' });
  s = await waitFor((s) => s.editorPosition.shown === 'below');
  check(side(s) === 'top', `which follows the setting when that changes (${brief(s)})`);
  s = await project(1);
  check(side(s) === 'right' && s.editorPosition.own === 'left', `while the first keeps its own side (${brief(s)})`);

  // Terminals in no group that are made one are the same project under another name.
  await project(3);
  await choose('bottom', (s) => s.editorPosition.own === 'above');
  await send({ cmd: 'tab', index: 2, op: 'group_project' });
  s = await waitFor((s) => shownTerminal(s)?.group);
  check(shownTerminal(s).group && side(s) === 'bottom' && s.editorPosition.own === 'above', `terminals made a group keep their side (${shownTerminal(s).group}: ${brief(s)})`);
  s = await project(1);

  // Its files closed: the side is remembered for the next one, here over a restart too.
  await send({ cmd: 'mouse', kind: 'click', x: 400, y: 400 });
  await send({ cmd: 'action', name: 'close_tab' });
  await waitFor((s) => s.tabs.length === 0);
  await send({ cmd: 'quit' });
  close();
  await new Promise((r) => child.once('exit', r));
  check(savedFor('g1') === 'left' && savedFor('g2') === undefined, `the side is saved with its project only (${savedFor('g1')}, ${savedFor('g2')})`);
  child = launch();
  ({ send, close } = await connect());
  s = await waitFor((s) => shownTerminal(s)?.id === 't1');
  await send({ cmd: 'open', path: path.join(api, 'api.txt') });
  s = await waitFor((s) => s.tabs.length === 1);
  check(side(s) === 'right' && s.editorPosition.own === 'left', `and is back after a restart, for the next file opened (${brief(s)})`);

  s = await choose('same', (s) => s.editorPosition.own === null);
  check(s.editorPosition.own === null && side(s) === 'top', `Same as Settings gives it back to the setting (${brief(s)})`);
  await send({ cmd: 'settings_page', op: 'open' });
  await send({ cmd: 'settings_page', op: 'section', value: 'editor' });
  await sleep(200);
  await shot('3-settings');
  close();
} catch (e) {
  failures.push(String(e?.stack ?? e));
  console.error(e);
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'All checks passed');
process.exit(failures.length ? 1 : 0);
