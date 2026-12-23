// Checks what stands out in an open file, through the control socket (TERN_TEST=1), with a real pointer and real keys:
// a click on a word marks its other uses, as whole words with the same capitals, and a click off it unmarks them; a
// double-click does the same, and part of a line selected is marked wherever it is; the marks follow an edit; Find
// (⌘F) marks all its matches in their place, Enter moves the one it is at, and Escape brings the word's back. The
// minimap is off until Settings turns it on, then has a row for every line of a short file and fits a long one, marks
// the same places, and scrolls the file by a click, a drag and the wheel without taking the keyboard. As issue #103 has it.
// Build first: cargo build --features test-support   Usage: node tests/marks.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-marks-'));
const proj = path.join(work, 'proj');
const ud = path.join(work, 'ud');
const zdot = path.join(work, 'zdot');
// A name used near the top and far down a file of 3,000 lines, with nothing of the kind between.
const long = Array.from({ length: 3000 }, (_, i) => (i === 4 || i === 2500 ? `  needle(${i});` : i % 7 === 0 ? '' : `${'  '.repeat(i % 5)}call(${i});`)).join('\n');
const files = {
  'src/cart.ts': `import { item } from './shop'

export function total(items: number[]) {
  let item = 0
  for (const each of items) {
    item += each
  }
  const Item = item
  return item + Item
}

total([1, 2])
`,
  'src/long.ts': long,
};
for (const [name, text] of Object.entries(files)) {
  fs.mkdirSync(path.dirname(path.join(proj, name)), { recursive: true });
  fs.writeFileSync(path.join(proj, name), text);
}
for (const d of [ud, zdot]) fs.mkdirSync(d, { recursive: true });
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.6 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'marks', folder: proj, terminals: [{ id: 't1', cwd: proj }], activeTerminalId: 't1', openFiles: [], layout }] }));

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

const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: '/bin/zsh', ZDOTDIR: zdot }, stdio: 'ignore' });
try {
  const { send, close } = await connect();
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 5000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (pred(s)) return s;
      await sleep(60);
    }
    return s;
  };
  const key = (k, mods, char) => send({ cmd: 'key', key: k, mods, char });
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, name) });
  const mouse = (at) => send({ cmd: 'mouse', ...at });
  let name = '';
  const open = async (file, line) => {
    name = file;
    await send({ cmd: 'open', path: path.join(proj, file), line });
    return waitFor((s) => s.activeText === files[file]);
  };
  // Where every `needle` that `pred` takes is in the file, as the marks are given.
  const at = (needle, pred = () => true) => [...files[name].matchAll(new RegExp(needle, 'g'))].map((m) => [m.index, m.index + m[0].length]).filter(pred);
  const same = (marks, kind, places) => marks?.kind === kind && JSON.stringify(marks.places) === JSON.stringify(places);
  // The middle of `len` characters at `line` and `column` (from 1), in the window.
  const spot = async (line, column, len) => {
    const b = await send({ cmd: 'editor_bounds', line, column, len });
    if (b.error) throw new Error(`${name}:${line}:${column}: ${b.error}`);
    return { x: b.x + b.w / 2, y: b.y + b.h / 2 };
  };
  const click = async (line, column, len, more = {}) => mouse({ ...(await spot(line, column, len)), ...more });

  await waitFor((s) => s.terminals.length === 1 && s.terminals[0].screen.trim().length > 0, 8000);
  let s = await open('src/cart.ts');
  check(s.marks?.count === 0 && s.minimap === null, `a file opens with nothing marked and no minimap (${JSON.stringify(s.marks)})`);

  // ---------- the word at the cursor ----------
  const uses = at('\\bitem\\b');
  await click(4, 7, 4);
  s = await waitFor((s) => s.marks.count > 0);
  check(uses.length === 5 && same(s.marks, 'uses', uses), `a click on a word marks all its uses, not \`items\` nor \`Item\` (${JSON.stringify(s.marks.places)})`);
  check(s.marks.drawn === 5 && s.marks.framed === null, 'and the editor is given them to draw');
  await shot('marks-1-uses.png');
  await click(3, 17, 5);
  s = await waitFor((s) => same(s.marks, 'uses', at('\\btotal\\b')));
  check(same(s.marks, 'uses', at('\\btotal\\b')) && s.marks.count === 2, `a click on another word marks that one's (${JSON.stringify(s.marks.places)})`);
  await click(5, 14, 4);
  s = await waitFor((s) => same(s.marks, 'uses', at('\\beach\\b')));
  await click(3, 10, 6);
  s = await waitFor((s) => s.marks.count === 0);
  check(s.marks.count === 0 && s.marks.drawn === 0, 'a word with no other use is not marked, and the last one\'s marks go');

  // Selected: a word by a double-click, then part of one with ⇧→.
  await click(6, 5, 4);
  await click(6, 5, 4, { count: 2 });
  s = await waitFor((s) => same(s.marks, 'uses', uses));
  check(same(s.marks, 'uses', uses), `a double-click marks the word's uses too (${s.marks.count})`);
  await key('left');
  for (let i = 0; i < 3; i++) await key('right', 'shift');
  s = await waitFor((s) => same(s.marks, 'uses', at('ite')));
  check(same(s.marks, 'uses', at('ite')) && s.marks.count === 7, `part of a word selected is marked wherever it is (${JSON.stringify(s.marks.places)})`);

  // An edit moves them along, and a word being typed is looked for as it is now.
  await click(9, 10, 4);
  await waitFor((s) => same(s.marks, 'uses', uses));
  const edited = `// item\n${files['src/cart.ts']}`;
  await send({ cmd: 'editor_set', text: edited });
  await waitFor((s) => s.activeText === edited);
  await click(1, 4, 4);
  s = await waitFor((s) => s.marks.count === 6);
  check(s.marks.count === 6 && s.marks.places[1][0] === uses[0][0] + 8, `after an edit they are where the words are now (${JSON.stringify(s.marks.places)})`);
  await send({ cmd: 'editor_set', text: files['src/cart.ts'] });

  // ---------- Find ----------
  await waitFor((s) => s.activeText === files['src/cart.ts']);
  await click(4, 7, 4);
  await click(4, 7, 4, { count: 2 });
  await waitFor((s) => same(s.marks, 'uses', uses));
  await key('f', 'cmd');
  const matches = at('item', () => true).concat(at('Item')).sort((a, b) => a[0] - b[0]);
  s = await waitFor((s) => s.marks.kind === 'find');
  check(same(s.marks, 'find', matches) && s.marks.count === 9, `Find marks every match, in any capitals, in place of the word's uses (${JSON.stringify(s.marks.places)})`);
  const first = s.marks.current;
  check(JSON.stringify(s.marks.framed) === JSON.stringify(matches[first]), `and the one it is at apart (${first}: ${JSON.stringify(s.marks.framed)})`);
  await key('enter');
  s = await waitFor((s) => s.marks.current === first + 1);
  check(s.marks.current === first + 1 && JSON.stringify(s.marks.framed) === JSON.stringify(matches[first + 1]), `Enter moves that to the next match (${s.marks.current})`);
  await shot('marks-2-find.png');
  await key('escape');
  s = await waitFor((s) => s.marks.kind === 'uses' && s.marks.count === 5);
  check(same(s.marks, 'uses', uses) && s.marks.framed === null, `with Find closed the word's uses are marked again (${s.marks.kind}, ${s.marks.count})`);

  // ---------- the minimap ----------
  const before = await send({ cmd: 'editor_bounds', line: 1, column: 1, len: 6 });
  await send({ cmd: 'settings', op: 'open' });
  await send({ cmd: 'settings_page', op: 'section', value: 'editor' });
  s = await waitFor((s) => s.settingsPage === 'editor');
  check(s.settingsPage === 'editor', 'Settings has a section for the text editor');
  await send({ cmd: 'settings_page', op: 'minimap', value: true });
  check(JSON.parse(fs.readFileSync(path.join(ud, 'settings.json'), 'utf8')).editor?.minimap === true, 'its Minimap switch is written to settings.json');
  await shot('marks-3-settings.png');
  await key('escape');
  s = await waitFor((s) => s.settingsPage === null && s.minimap?.lines > 0);
  const lines = files['src/cart.ts'].split('\n').length;
  check(s.minimap?.lines === lines && s.minimap.rows === lines && s.minimap.bars === lines, `a short file has a row for each line (${s.minimap?.rows} of ${lines})`);
  check(JSON.stringify(s.minimap.marked) === '[0,3,5,7,8]', `and its marks are on the lines with the word (${JSON.stringify(s.minimap.marked)})`);
  await shot('marks-4-minimap.png');

  s = await open('src/long.ts', 5);
  s = await waitFor((s) => s.minimap?.lines === 3000);
  check(s.minimap.lines === 3000 && s.minimap.rows < 3000 && s.minimap.rows * s.minimap.pitch <= s.minimap.h, `a long file fits: ${s.minimap.rows} rows for 3000 lines in ${s.minimap.h} px`);
  await click(5, 3, 6);
  s = await waitFor((s) => s.minimap.marked.length === 2);
  const [near, far] = s.minimap.marked;
  check(s.marks.count === 2 && near < 3 && Math.abs(far / s.minimap.rows - 2500 / 3000) < 0.01, `a use far down the file is marked where it is (rows ${near} and ${far})`);
  await shot('marks-5-long.png');

  // A click on that mark brings it on screen.
  const map = s.minimap;
  const x = map.x + map.w / 2;
  const cursor = s.activeCursor;
  await mouse({ x, y: map.y + (far + 0.5) * map.pitch });
  s = await waitFor((s) => s.minimap.shown[0] > 2000);
  check(s.minimap.shown[0] < 2500 && s.minimap.shown[1] > 2500, `a click on it scrolls there (lines ${s.minimap.shown})`);
  check(JSON.stringify(s.activeCursor) === JSON.stringify(cursor) && s.marks.count === 2, 'and leaves the cursor where it was');
  await shot('marks-6-clicked.png');
  // The part on screen can be held and dragged, past the ends too.
  const middle = (s) => map.y + (s.minimap.view[0] + s.minimap.view[1]) / 2;
  let held = s.minimap.shown[0];
  await mouse({ x, y: middle(s) });
  s = await state();
  check(s.minimap.shown[0] === held, `a press on the part on screen doesn't move it (${s.minimap.shown[0]} from ${held})`);
  await mouse({ kind: 'drag', x, y: middle(s), to_x: x - 200, to_y: map.y - 50 });
  s = await waitFor((s) => s.minimap.shown[0] === 0);
  check(s.minimap.shown[0] === 0, `dragged up past the edge, the file is at its top (line ${s.minimap.shown[0]})`);
  await mouse({ kind: 'move', x, y: map.y + map.h / 2 });
  s = await state();
  check(s.minimap.shown[0] === 0, 'and let go, it no longer follows the pointer');
  await mouse({ x, y: map.y + map.rows * map.pitch - 1 });
  s = await waitFor((s) => s.minimap.shown[1] >= 3000);
  check(s.minimap.shown[1] >= 3000 && s.minimap.view[1] <= map.h + 0.5, `a click at the bottom shows the last line (lines ${s.minimap.shown})`);
  held = s.minimap.shown[0];
  await mouse({ kind: 'scroll', x, y: map.y + 20, lines: 10 });
  s = await waitFor((s) => s.minimap.shown[0] < held);
  check(s.minimap.shown[0] < held && s.minimap.shown[0] > held - 40, `the wheel over it scrolls the text (${held} to ${s.minimap.shown[0]})`);
  // The keyboard is still in the text.
  await key('down');
  s = await waitFor((s) => s.activeCursor[0] === cursor[0] + 1);
  check(s.activeCursor[0] === cursor[0] + 1, `the keyboard stayed in the text (line ${s.activeCursor[0]})`);

  // Off again: the text has the whole width back.
  await send({ cmd: 'settings', op: 'minimap', value: 'off' });
  s = await waitFor((s) => s.minimap === null);
  await open('src/cart.ts', 1);
  const after = await send({ cmd: 'editor_bounds', line: 1, column: 1, len: 6 });
  check(s.minimap === null && after.x === before.x, 'turned off, it goes');
  close();
} catch (e) {
  check(false, e.stack ?? String(e));
} finally {
  child.kill('SIGKILL');
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed` : '\nall passed');
process.exit(failures.length ? 1 : 0);
