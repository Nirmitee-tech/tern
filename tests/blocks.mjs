// Checks folding in an open file, and the lines kept at its top, through the control socket (TERN_TEST=1), with a real
// pointer and real keys: an arrow beside a block folds it up to the line that closes it, and another click unfolds it;
// the keys and commands do the same; Find, going to a line and typing open what is folded. Scrolled down, the lines you
// are inside stay at the top, outermost first, until their block ends; a click on one goes to it; they never take more
// than a third of the editor, nor cover the cursor. In JSON, TypeScript and Python, in a file of 200,000 lines, and
// nothing of the kind in plain text. As issue #121 has it.
// Build first: cargo build --features test-support   Usage: node tests/blocks.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-blocks-'));
const proj = path.join(work, 'proj');
const ud = path.join(work, 'ud');
const zdot = path.join(work, 'zdot');
const many = (count, line) => Array.from({ length: count }, (_, i) => line(i));
// The reply of a payment service, as in the issue: `ac` is lines 6 to 67, inside payer, payload and data.
const reply = `{
  "data": {
    "payload": {
      "type": "PAY",
      "payer": {
        "ac": {
${many(60, (i) => `          "field${i}": "value ${i}"`).join(',\n')}
        },
        "name": "R"
      },
      "txnId": "63"
    },
    "items": [
${many(40, (i) => `      {\n        "id": ${i}\n      }`).join(',\n')}
    ]
  }
}
`;
const files = {
  'reply.json': reply,
  'src/shop.ts': `import { a } from './a'

export class Shop {
  total(
    items: number[],
  ): number {
    for (const item of items) {
${many(50, (i) => `      call(item, ${i})`).join('\n')}
    }
    return 1
  }

  other() {
${many(50, (i) => `    call(${i})`).join('\n')}
  }
}
`,
  'src/shop.py': `class Shop:
    """Sells."""

    def total(self, items):
        if items:
${many(50, (i) => `            call(${i})`).join('\n')}
        return 1

    def other(self):
${many(50, (i) => `        call(${i})`).join('\n')}
`,
  'deep.json': `${many(40, (i) => `${' '.repeat(i)}{"a${i}":`).join('\n')}\n1\n${many(40, (i) => `${' '.repeat(39 - i)}}`).join('\n')}\n`,
  'notes.txt': many(200, (i) => `${'  '.repeat(i % 4)}note ${i} {`).join('\n'),
  'big.json': `{\n  "rows": [\n${many(50000, (i) => `    {\n      "id": ${i},\n      "name": "Row ${i}"\n    }`).join(',\n')}\n  ]\n}\n`,
};
for (const [name, text] of Object.entries(files)) {
  fs.mkdirSync(path.dirname(path.join(proj, name)), { recursive: true });
  fs.writeFileSync(path.join(proj, name), text);
}
for (const d of [ud, zdot]) fs.mkdirSync(d, { recursive: true });
fs.writeFileSync(path.join(zdot, '.zshrc'), "PROMPT='$ '\n");
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.6 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'blocks', folder: proj, terminals: [{ id: 't1', cwd: proj }], activeTerminalId: 't1', openFiles: [], layout }] }));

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
  // The middle of `len` characters at `line` and `column` (from 1), in the window.
  const spot = async (line, column, len) => {
    const b = await send({ cmd: 'editor_bounds', line, column, len });
    if (b.error) throw new Error(`${name}:${line}:${column}: ${b.error}`);
    return { x: b.x + b.w / 2, y: b.y + b.h / 2 };
  };
  const click = async (line, column, len, more = {}) => mouse({ ...(await spot(line, column, len)), ...more });

  const settled = (pred) => waitFor((s) => s.blocks && pred(s.blocks, s));
  const list = (x) => JSON.stringify(x);
  const same = (a, b) => list(a) === list(b);
  // The line (from 1) drawn in each place under the pinned ones, by where its text is.
  const shown = async (line) => !(await send({ cmd: 'editor_bounds', line, column: 1, len: 1 })).error;
  const top = async (line) => (await send({ cmd: 'editor_bounds', line, column: 1, len: 1 })).y;
  // The arrow beside a line: it is there once the pointer is.
  const arrow = async (line) => {
    const b = await send({ cmd: 'editor_bounds', line, column: 1, len: 1 });
    const at = { x: b.x - 12, y: b.y + b.h / 2 };
    await mouse({ ...at, kind: 'move' });
    await mouse(at);
  };
  const wheel = async (lines) => {
    const b = (await state()).blocks;
    await mouse({ kind: 'scroll', lines, x: textAt.x + 200, y: textAt.y + 300 });
    return settled((now) => now.top !== b.top);
  };
  // Scroll so that `row` rows are above the first one shown.
  const scrollTo = async (row) => wheel((await state()).blocks.top - row);

  await waitFor((s) => s.terminals.length === 1 && s.terminals[0].screen.trim().length > 0, 8000);
  await open('reply.json');
  let s = await settled((b) => b.blocks.length > 0);
  const textAt = await send({ cmd: 'editor_bounds', line: 1, column: 1, len: 1 });
  const blocks = (n) => s.blocks.blocks.slice(0, n);
  check(same(blocks(5), [[1, 195], [2, 194], [3, 71], [5, 69], [6, 67]]) && s.blocks.blocks.length === 46, `every object and list can be folded (${list(blocks(5))}, ${s.blocks.blocks.length})`);
  check(same(s.blocks.folded, []) && same(s.blocks.pinned, []), 'and a file opens with none folded, nor a line at the top');

  // ---------- folding ----------
  await arrow(6);
  s = await settled((b) => b.folded.length === 1);
  check(same(s.blocks.folded, [[6, 67]]), `a click on the arrow folds the object (${list(s.blocks.folded)})`);
  check((await top(67)) - (await top(6)) === textAt.h && !(await shown(30)), 'the line that closes it is right under it');
  await shot('blocks-1-folded.png');
  await arrow(6);
  s = await settled((b) => b.folded.length === 0);
  check(same(s.blocks.folded, []) && (await shown(8)), 'another click unfolds it');

  await click(8, 15, 1);
  await key('[', 'alt-cmd');
  s = await settled((b) => b.folded.length === 1);
  check(same(s.blocks.folded, [[6, 67]]) && s.activeCursor?.[0] === 6, `⌥⌘[ folds the block the cursor is in, which goes to its first line (${list(s.blocks.folded)}, ${list(s.activeCursor)})`);
  await key('[', 'alt-cmd');
  s = await settled((b) => b.folded.length === 2);
  check(same(s.blocks.folded, [[5, 69], [6, 67]]), `and again, the one around it (${list(s.blocks.folded)})`);
  await key(']', 'alt-cmd');
  s = await settled((b) => b.folded.length === 1);
  check(same(s.blocks.folded, [[6, 67]]), `⌥⌘] unfolds the line the cursor is on (${list(s.blocks.folded)})`);
  await send({ cmd: 'action', name: 'unfold_all' });
  await settled((b) => b.folded.length === 0);
  await send({ cmd: 'action', name: 'fold_all' });
  s = await settled((b) => b.folded.length > 1);
  check(s.blocks.folded.length === 45 && s.blocks.folded[0][0] === 2, `Fold all folds all but the whole file (${s.blocks.folded.length} from line ${s.blocks.folded[0]?.[0]})`);
  await open('reply.json', 30);
  s = await settled((b) => b.folded.length === 41);
  check(s.blocks.folded.length === 41 && (await shown(30)), `going to a line opens what it is in, and no more (${s.blocks.folded.length} left)`);

  // `value` is in every line of `ac`.
  await click(8, 21, 5, { count: 2 });
  await key('f', 'cmd');
  await waitFor((s) => s.marks.kind === 'find' && s.marks.count === 60);
  await send({ cmd: 'action', name: 'fold_all' });
  await settled((b) => b.folded.length === 45);
  await key('enter');
  s = await settled((b) => b.folded.length === 41);
  check(s.blocks.folded.length === 41 && (await shown(9)), `Find opens what the next match is in (${s.blocks.folded.length} left)`);
  await key('escape');
  await send({ cmd: 'action', name: 'unfold_all' });
  await settled((b) => b.folded.length === 0);

  // ---------- the lines at the top ----------
  await scrollTo(0);
  s = await scrollTo(20);
  check(same(s.blocks.pinned, [2, 3, 5, 6]), `scrolled down, the lines you are inside are at the top (${list(s.blocks.pinned)})`);
  check(Math.abs(s.blocks.h - 4 * textAt.h - 8) < 1, `each in a row of its own (${s.blocks.h})`);
  await send({ cmd: 'editor_set', text: reply.replace(/"value (\d+)"/g, `"value $1 ${'and so on '.repeat(40)}"`) });
  s = await scrollTo(21);
  check(same(s.blocks.pinned, [2, 3, 5, 6]) && s.blocks.x + s.blocks.w > s.blocks.textRight, `and up to the editor's edge, over lines that go past it (${s.blocks.x + s.blocks.w}, text to ${s.blocks.textRight})`);
  await shot('blocks-2-pinned.png');
  const alone = s.blocks;
  await key('f', 'cmd');
  await sleep(200);
  // It goes to a match of what was looked for last.
  await scrollTo(0);
  s = await scrollTo(21);
  check(s.blocks.y > alone.y && s.blocks.h === alone.h, `with Find open they are under its panel (${alone.y} to ${s.blocks.y}, ${s.blocks.h} high)`);
  await key('escape');
  s = await settled((b) => b.y === alone.y);
  // `ac` ends on line 67: its line is pushed out by that one, then those of payer and payload by theirs.
  s = await scrollTo(62.5);
  check(same(s.blocks.pinned, [2, 3, 5, 6]), `the last is pushed out as its block ends (${list(s.blocks.pinned)}, ${s.blocks.h})`);
  check(Math.abs(s.blocks.h - 4 * textAt.h - 8) < 1 || s.blocks.h < 4 * textAt.h + 8, 'by the line that closes it');
  s = await scrollTo(64);
  check(same(s.blocks.pinned, [2, 3, 5]), `and is gone with it (${list(s.blocks.pinned)})`);
  s = await scrollTo(90);
  check(same(s.blocks.pinned, [2, 72]), `further down they are the list's, without its bare brackets (${list(s.blocks.pinned)})`);
  s = await scrollTo(0);
  check(same(s.blocks.pinned, []) && s.blocks.h === 0, 'back at the start there are none');

  s = await scrollTo(20);
  await mouse({ x: s.blocks.x + 150, y: s.blocks.y + 8 + textAt.h * 2.5 });
  s = await waitFor((s) => s.activeCursor?.[0] === 5);
  check(s.activeCursor?.[0] === 5 && (await shown(5)), `a click on one goes to its line (${list(s.activeCursor)})`);
  check(same(s.blocks.pinned, [2, 3]) && (await top(5)) >= s.blocks.y + s.blocks.h - 1, `which is under those around it (${list(s.blocks.pinned)})`);

  // The cursor going up is never under them.
  await open('reply.json', 50);
  await scrollTo(42);
  let hidden = 0;
  for (let i = 0; i < 20; i++) {
    await key('up');
    s = await state();
    if ((await top(s.activeCursor[0])) < s.blocks.y + s.blocks.h - 1) hidden++;
  }
  check(hidden === 0 && s.activeCursor[0] === 30, `↑ scrolls before the cursor gets under them (${hidden} of 20 covered)`);

  // A selection dragged up over them doesn't run away with the file.
  await scrollTo(30);
  s = await state();
  await mouse({ kind: 'drag', x: textAt.x + 200, y: s.blocks.y + s.blocks.h + 100, to_x: textAt.x + 200, to_y: s.blocks.y + 30 });
  const dragged = await state();
  check(Math.abs(dragged.blocks.top - s.blocks.top) < 4, `a selection dragged over them stays in place (${s.blocks.top} to ${dragged.blocks.top})`);

  // An edit above moves them along.
  await send({ cmd: 'editor_set', text: `\n\n${reply}` });
  await scrollTo(0);
  s = await scrollTo(20);
  check(same(s.blocks.pinned, [4, 5, 7, 8]) && same(s.blocks.blocks[4], [8, 69]), `they follow an edit (${list(s.blocks.pinned)}, ${list(s.blocks.blocks[4])})`);

  // ---------- other languages ----------
  await open('src/shop.ts');
  await settled((b) => b.blocks.length > 0);
  s = await scrollTo(30);
  check(same(s.blocks.pinned, [3, 4, 7]), `in TypeScript: the class, the method, the loop (${list(s.blocks.pinned)})`);
  await shot('blocks-3-typescript.png');
  s = await scrollTo(80);
  check(same(s.blocks.pinned, [3, 62]), `and in the next method, that one (${list(s.blocks.pinned)})`);
  await open('src/shop.py');
  await settled((b) => b.blocks.length > 0);
  s = await scrollTo(20);
  check(same(s.blocks.pinned, [1, 4, 5]), `in Python: the class, the method, the condition (${list(s.blocks.pinned)})`);
  s = await scrollTo(70);
  check(same(s.blocks.pinned, [1, 58]), `and in the next method, that one (${list(s.blocks.pinned)})`);

  await open('deep.json');
  await settled((b) => b.blocks.length > 0);
  s = await scrollTo(25);
  check(s.blocks.pinned.length === Math.floor(s.blocks.rows / 3) && s.blocks.h <= (s.blocks.rows * textAt.h) / 3 + 9, `40 levels deep they take a third of the editor at most (${s.blocks.pinned.length} of ${s.blocks.rows} rows)`);

  await open('notes.txt');
  await sleep(200);
  s = await scrollTo(30);
  check(same(s.blocks.blocks, []) && same(s.blocks.pinned, []), 'plain text has neither');

  // ---------- a long file ----------
  await open('big.json');
  s = await settled((b) => b.blocks.length > 0);
  check(s.blocks.blocks.length === 50002, `200,000 lines are read away from the window (${s.blocks.blocks.length} blocks)`);
  s = await scrollTo(150000);
  check(same(s.blocks.pinned, [2]), `and have their lines at the top too (${list(s.blocks.pinned)})`);

  close();
} catch (e) {
  check(false, e.stack ?? String(e));
} finally {
  child.kill('SIGKILL');
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed` : '\nall passed');
process.exit(failures.length ? 1 : 0);
