// Checks collapsing and expanding the list on the left through the control socket (TERN_TEST=1): ⌃⌘S hides it and
// the terminal takes the room, shortcuts still switch terminals while it is hidden, it comes back the same way,
// and a collapsed list stays collapsed after a restart.
// Build first: cargo build --features test-support   Usage: node tests/sidebar.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-sidebar-'));
const ud = path.join(work, 'ud');
const zdot = path.join(work, 'zdot');
for (const d of [ud, zdot, path.join(work, 'a'), path.join(work, 'b')]) fs.mkdirSync(d, { recursive: true });
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
const terms = [{ id: 't1', cwd: path.join(work, 'a') }, { id: 't2', cwd: path.join(work, 'b') }];
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'sidebar', folder: work, terminals: terms, activeTerminalId: 't1', openFiles: [], layout }] }));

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
      const c = await new Promise((res, rej) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', rej); });
      let buf = '';
      const w = [];
      c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
      return { send: (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); }), close: () => c.end() };
    } catch {}
  }
  throw new Error('no control socket');
}
const launch = () => spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: '/bin/zsh', ZDOTDIR: zdot }, stdio: 'ignore' });

let child = launch();
try {
  let { send, close } = await connect();
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 6000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (pred(s)) return s;
      await sleep(100);
    }
    return s;
  };
  const key = (k, mods) => send({ cmd: 'key', key: k, mods });
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, name) });
  const active = (s) => s.terminals.find((t) => t.active)?.id;
  // Where the active terminal's text starts, from the left of the window.
  const left = (s) => s.terminals.find((t) => t.active)?.grid?.[0];

  let s = await waitFor((s) => s.terminals.length === 2 && s.rail.length === 2);
  check(!s.railHidden && s.rail.length === 2, `the list shows both terminals (${s.rail.length} rows)`);
  await shot('sidebar-1-shown.png');
  const before = left(s);

  await key('s', 'ctrl-cmd');
  s = await waitFor((s) => s.railHidden);
  await shot('sidebar-2-hidden.png');
  s = await state();
  check(s.railHidden && s.rail.length === 0, `⌃⌘S collapses the list (${s.rail.length} rows drawn)`);
  s = await waitFor((s) => left(s) < 40, 4000);
  check(before > 200 && left(s) < 40, `the terminal moves into the room the list left: its text starts at x=${Math.round(left(s))}, not ${Math.round(before)}`);

  await key('2', 'cmd');
  s = await waitFor((s) => active(s) === 't2');
  check(active(s) === 't2', `⌘2 still switches with the list collapsed (${active(s)})`);

  await key('s', 'ctrl-cmd');
  s = await waitFor((s) => !s.railHidden && s.rail.length === 2);
  check(!s.railHidden && s.rail.length === 2, 'pressed again, it comes back');

  // Collapsed, then quit: it opens collapsed.
  await send({ cmd: 'action', name: 'toggle_sidebar' });
  await waitFor((s) => s.railHidden);
  await send({ cmd: 'quit' });
  close();
  await new Promise((r) => child.once('exit', r));
  const saved = JSON.parse(fs.readFileSync(path.join(ud, 'state.json'), 'utf8')).workspaces[0];
  check(saved.layout.railHidden === true, 'the collapsed list is saved with the workspace');
  child = launch();
  ({ send, close } = await connect());
  s = await waitFor((s) => s.terminals.length === 2);
  check(s.railHidden === true, 'and opens collapsed after a restart');
  await send({ cmd: 'quit' });
  close();
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  child.kill();
  if (!process.env.TERN_KEEP) fs.rmSync(work, { recursive: true, force: true });
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
