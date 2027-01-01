// End-to-end check of where the editor goes: right or left of the terminal, or across the window above or below it.
// (tests/terminal-side.mjs checks a project that has a place of its own for it.)
// Build first: cargo build --features test-support
// Usage: node tests/editor-position.mjs [path-to-binary]   Screenshots go to $TERN_SHOTS (default /tmp).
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-ed-'));
const repo = path.join(work, 'demo-app');
const userData = path.join(work, 'ud');
fs.mkdirSync(repo, { recursive: true });
fs.mkdirSync(userData, { recursive: true });
const readme = path.join(repo, 'README.md');
fs.writeFileSync(readme, '# Demo app\n\nA small project for testing Tern.\n');
execFileSync('git', ['-C', repo, 'init', '-q', '-b', 'main']);

const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(
  path.join(userData, 'state.json'),
  JSON.stringify({
    version: 1,
    openWindows: ['w'],
    workspaces: [{ id: 'w', name: 'demo-app', folder: repo, terminals: [{ id: 't1', cwd: repo }], activeTerminalId: 't1', openFiles: [], layout }],
  }),
);

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function connect() {
  const sock = path.join(userData, 'tern.sock');
  for (let i = 0; i < 100; i++) {
    if (fs.existsSync(sock)) {
      try {
        const c = await new Promise((resolve, reject) => {
          const s = net.connect(sock, () => resolve(s));
          s.once('error', reject);
        });
        let buf = '';
        const waiters = [];
        c.on('data', (d) => {
          buf += d;
          let i;
          while ((i = buf.indexOf('\n')) >= 0) {
            const line = buf.slice(0, i);
            buf = buf.slice(i + 1);
            waiters.shift()?.(JSON.parse(line));
          }
        });
        const send = (obj) => new Promise((r) => { waiters.push(r); c.write(JSON.stringify(obj) + '\n'); });
        return { send, close: () => c.end() };
      } catch {}
    }
    await sleep(100);
  }
  throw new Error('control socket did not appear');
}

const launch = () => spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: userData, TERN_TEST: '1' }, stdio: 'ignore' });
let child = launch();
try {
  let { send, close } = await connect();
  const state = async () => (await send({ cmd: 'state' })).workspaces?.[0];
  const waitFor = async (pred, ms = 8000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (s && pred(s)) return s;
      await sleep(150);
    }
    return s;
  };
  const screen = (s) => s.terminals.find((t) => t.id === 't1')?.screen ?? '';
  // The terminal's rows and columns, as the shell in it sees them.
  const terminalSize = async () => {
    // A terminal takes its new size as the window draws, which macOS leaves out while another window covers it. Reading
    // the state draws it.
    await state();
    await send({ cmd: 'type', text: 'clear; stty size\r' });
    await sleep(400);
    const found = (s) => screen(s).match(/^(\d+) (\d+)$/m);
    const m = found(await waitFor(found));
    return m ? { rows: Number(m[1]), cols: Number(m[2]) } : null;
  };
  const shot = async (name) => {
    const r = await send({ cmd: 'screenshot', path: path.join(shots, name) });
    if (r.error) console.log(`  (screenshot failed: ${r.error})`);
    return r;
  };
  const place = async (at) => {
    const r = await send({ cmd: 'settings', op: 'editor_position', value: at });
    await sleep(300);
    return r.file.editor.position;
  };

  await waitFor((s) => /[%$] *$/m.test(screen(s)));
  const alone = await terminalSize();
  check(alone && alone.rows > 20 && alone.cols > 80, `the terminal alone fills the window (${JSON.stringify(alone)})`);
  check((await send({ cmd: 'settings', op: 'editor_position', value: 'nowhere' })).file.editor.position === 'beside', 'the editor is beside the terminal unless told otherwise, and an unknown place changes nothing');

  await send({ cmd: 'open', path: readme });
  await waitFor((s) => s.tabs.includes('README.md'));
  const beside = await terminalSize();
  check(beside && beside.rows === alone.rows && beside.cols < alone.cols * 0.7, `beside it, the editor takes columns from the terminal (${JSON.stringify(beside)})`);
  await shot('editor-position-1-beside.png');

  // Left of the terminal: the same sizes, with the terminal moved over, and the divider pulls the other way.
  const left = async () => (await state()).terminals[0].grid[0];
  const leftBeside = await left();
  check((await place('left')) === 'left', 'the editor can go left of the terminal');
  const swapped = await terminalSize();
  const leftSwapped = await left();
  check(swapped && swapped.rows === beside.rows && Math.abs(swapped.cols - beside.cols) <= 1, `left of it, the terminal is the same size as with the editor right of it (${JSON.stringify(swapped)})`);
  check(leftSwapped > leftBeside + 400, `and is on the right (from ${Math.round(leftBeside)} to ${Math.round(leftSwapped)})`);
  await shot('editor-position-1b-left.png');
  // The list and its divider take 225, and the editor half of what is left.
  const middle = 225 + (1400 - 225) / 2 + 2.5;
  await send({ cmd: 'mouse', kind: 'drag', x: middle, y: 500, to_x: middle + 120, to_y: 500 });
  const narrower = await terminalSize();
  check(narrower && narrower.cols < swapped.cols - 5, `dragging the divider right makes the editor wider (${JSON.stringify(narrower)})`);
  await send({ cmd: 'mouse', kind: 'drag', x: middle + 120, y: 500, to_x: middle, to_y: 500 });
  const back = await terminalSize();
  check(back && Math.abs(back.cols - swapped.cols) <= 2, `and back (${JSON.stringify(back)})`);

  check((await place('below')) === 'below', 'the editor can go below the terminal');
  const below = await terminalSize();
  check(below && below.cols === alone.cols && below.rows < alone.rows * 0.7, `below it, the editor takes rows and the terminal keeps the window's width (${JSON.stringify(below)})`);
  const below1 = await shot('editor-position-2-below.png');

  check((await place('above')) === 'above', 'and above it');
  const above = await terminalSize();
  check(above && above.cols === alone.cols && Math.abs(above.rows - below.rows) <= 1, `above it, the terminal is the same size as with the editor below (${JSON.stringify(above)})`);
  await shot('editor-position-3-above.png');

  // The divider between them drags up and down. The window's height comes from a screenshot (2x pixels): with the
  // editor above taking half the space under the title bar, the divider is just past the middle of that space.
  const png = fs.readFileSync(path.join(shots, 'editor-position-3-above.png'));
  const height = png.readUInt32BE(20) / 2;
  const divider = 40 + (height - 40) / 2 + 2;
  await send({ cmd: 'mouse', kind: 'drag', x: 900, y: divider, to_x: 900, to_y: divider + 120 });
  const taller = await terminalSize();
  check(taller && taller.rows < above.rows - 3 && taller.cols === alone.cols, `dragging the divider down makes the editor taller (${JSON.stringify(taller)})`);
  await sleep(300);
  const saved = JSON.parse(fs.readFileSync(path.join(userData, 'state.json'), 'utf8')).workspaces[0].layout;
  check(saved.editorHeight > 0.55 && Math.abs(saved.editorFraction - 0.5) < 0.02, `the editor's height is saved with the workspace, apart from its width (${saved.editorHeight}, ${saved.editorFraction})`);

  // Closing the last file gives the terminal the whole window again.
  await send({ cmd: 'mouse', x: 900, y: 150 }); // into the editor's text, above
  await send({ cmd: 'action', name: 'close_tab' });
  await waitFor((s) => s.tabs.length === 0);
  const closed = await terminalSize();
  check(closed && closed.rows === alone.rows && closed.cols === alone.cols, `with no file open, the terminal fills the window again (${JSON.stringify(closed)})`);

  await send({ cmd: 'settings_page', op: 'open' });
  await send({ cmd: 'settings_page', op: 'section', value: 'editor' });
  await shot('editor-position-4-setting.png');
  await send({ cmd: 'settings_page', op: 'close' });
  check((await place('beside')) === 'beside', 'and the editor goes back beside the terminal');
  check(!below1.error, 'screenshots are taken');

  // From the command palette, with Enter.
  await send({ cmd: 'palette', op: 'open' });
  await send({ cmd: 'palette', op: 'query', value: 'editor above' });
  const listed = (await state()).palette?.items ?? [];
  check(JSON.stringify(listed) === '["Show the terminal at the bottom"]', `the command palette lists it (${JSON.stringify(listed).slice(0, 120)})`);
  await send({ cmd: 'key', key: 'enter' });
  await sleep(300);
  check(JSON.parse(fs.readFileSync(path.join(userData, 'settings.json'), 'utf8')).editor.position === 'above', 'and runs it');

  // In the lowest window there is, with the editor dragged as tall as it goes, every row of the terminal is in it.
  await send({ cmd: 'quit' });
  close();
  await new Promise((r) => child.once('exit', r));
  const stateFile = path.join(userData, 'state.json');
  const low = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
  Object.assign(low.workspaces[0], { openFiles: [readme], activeFile: readme, projects: {}, bounds: { x: 80, y: 80, width: 900, height: 400 } });
  low.workspaces[0].layout.editorHeight = 0.85;
  low.openWindows = ['w'];
  fs.writeFileSync(stateFile, JSON.stringify(low));
  child = launch();
  ({ send, close } = await connect());
  await waitFor((s) => s.tabs.includes('README.md') && /[%$] *$/m.test(screen(s)));
  const squeezed = await terminalSize();
  await shot('editor-position-5-low.png');
  const lowHeight = fs.readFileSync(path.join(shots, 'editor-position-5-low.png')).readUInt32BE(20) / 2;
  const [, top, , rowHeight] = (await state()).terminals[0].grid;
  check(squeezed?.rows >= 3 && top + squeezed.rows * rowHeight <= lowHeight, `in a low window the terminal keeps its rows in sight (${squeezed?.rows} rows of ${rowHeight} from ${top}, in ${lowHeight})`);
  close();
} catch (e) {
  failures.push(String(e?.stack ?? e));
  console.log(e);
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'All checks passed');
process.exit(failures.length ? 1 : 0);
