// Checks the file browser through the control socket (TERN_TEST=1): search across file names and text,
// new files and folders, and dragging files onto a terminal (from the browser and from Finder).
// Build first: cargo build --features test-support   Usage: node tests/files.mjs [binary]
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-files-'));
const proj = path.join(work, 'proj');
const ud = path.join(work, 'ud');
for (const d of [path.join(proj, 'src/util'), path.join(proj, 'node_modules/pkg'), ud]) fs.mkdirSync(d, { recursive: true });
const write = (f, text) => fs.writeFileSync(path.join(proj, f), text);
write('.gitignore', 'node_modules/\n');
write('src/app.ts', "export const greeting = 'hello';\nconsole.log(greeting);\n");
write('src/util/helpers.ts', '// greeting helpers\n');
write('node_modules/pkg/index.js', 'greeting\n');
write('README.md', '# Proj\nSay greeting.\n');
write('Screen Shot (1).png', 'png');
execFileSync('git', ['-C', proj, 'init', '-q', '-b', 'main']);
const layout = { panel: 'files', panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'files', folder: proj, terminals: [{ id: 't1', cwd: proj }], activeTerminalId: 't1', openFiles: [], layout }] }));

// Window coordinates (logical pixels) of the default 1400×880 window with this layout.
const ROW = (i) => 126 + 25 * i; // centre of row i of the file list
const LIST_X = 300;
const TERM = { x: 900, y: 400 };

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

const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
try {
  const { send, close } = await connect();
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
  const shot = async (name) => {
    await sleep(300);
    await send({ cmd: 'screenshot', path: path.join(shots, name) });
  };
  const screen = (s) => s.terminals[0].screen;

  let s = await waitFor((w) => w.files.includes('src') && screen(w).trim().length > 0);
  check(s.files.join() === 'node_modules,src,.gitignore,README.md,Screen Shot (1).png', `the tree lists the project (${s.files})`);

  // Search: text in files, skipping what git ignores.
  await send({ cmd: 'explorer', op: 'search', text: 'greeting' });
  s = await waitFor((w) => w.files[0]?.startsWith('# '));
  check(
    JSON.stringify(s.files) === JSON.stringify(['# 4 lines in 3 files', '/README.md', '  2: Say greeting.', 'src/app.ts', "  1: export const greeting = 'hello';", '  2: console.log(greeting);', 'src/util/helpers.ts', '  1: // greeting helpers']),
    `search finds every line with the text, grouped by file, without node_modules (${JSON.stringify(s.files)})`,
  );
  await shot('files-1-search.png');
  await send({ cmd: 'mouse', x: LIST_X, y: ROW(5) }); // "2: console.log(greeting);"
  s = await waitFor((w) => w.tabs.includes('app.ts'));
  check(s.tabs.includes('app.ts'), `clicking a line opens its file (${s.tabs})`);

  await send({ cmd: 'explorer', op: 'search', text: 'HELP' });
  s = await waitFor((w) => w.files[0] === '# 1 file name');
  check(JSON.stringify(s.files.slice(0, 3)) === JSON.stringify(['# 1 file name', 'src/util/helpers.ts', '# 1 line in 1 file']), `search matches file names too, ignoring case (${JSON.stringify(s.files)})`);
  await send({ cmd: 'explorer', op: 'search', text: 'nothing-matches-this' });
  s = await waitFor((w) => w.files[0] === '# No results.');
  check(s.files[0] === '# No results.', 'a search with no matches says so');
  await send({ cmd: 'explorer', op: 'search', text: '' });
  s = await waitFor((w) => w.files.includes('src'));
  check(s.files.includes('src'), 'clearing the search shows the tree again');

  // New file in the root, with a folder in its name; it opens in the editor.
  await send({ cmd: 'explorer', op: 'new_file' });
  s = await waitFor((w) => w.files[0] === '[new]');
  check(s.files[0] === '[new]', 'New file shows a name box at the top of the project');
  await shot('files-2-new-file.png');
  await send({ cmd: 'explorer', op: 'name', text: 'notes/todo.md' });
  await send({ cmd: 'key', key: 'enter' });
  s = await waitFor((w) => w.tabs.includes('todo.md') && w.files.includes('  todo.md'));
  check(fs.statSync(path.join(proj, 'notes/todo.md')).isFile(), 'the file is created, with its folder');
  check(s.tabs.includes('todo.md') && s.files.join().includes('notes,  todo.md'), `the new file opens and shows in the tree (${s.files})`);

  // A name that exists is refused and the box stays; Escape drops it.
  await send({ cmd: 'explorer', op: 'new_file' });
  await waitFor((w) => w.files[0] === '[new]');
  await send({ cmd: 'explorer', op: 'name', text: 'README.md' });
  await send({ cmd: 'key', key: 'enter' });
  await sleep(300);
  s = await state();
  check(s.files[0] === '[new]' && fs.readFileSync(path.join(proj, 'README.md'), 'utf8').startsWith('# Proj'), 'an existing name is refused and the file is left alone');
  await shot('files-3-exists.png');
  await send({ cmd: 'key', key: 'escape' });
  s = await waitFor((w) => w.files[0] !== '[new]');
  check(s.files[0] !== '[new]', 'Escape cancels a new item');

  // Right-click a folder, then New folder… from its menu.
  const srcRow = s.files.indexOf('src');
  await send({ cmd: 'mouse', x: LIST_X, y: ROW(srcRow), button: 'right' });
  await shot('files-4-menu.png');
  await send({ cmd: 'explorer', op: 'new_folder', dir: path.join(proj, 'src') });
  s = await waitFor((w) => w.files.includes('  [new]'));
  check(s.files[s.files.indexOf('src') + 1] === '  [new]', 'New folder in a folder puts the name box inside it');
  await send({ cmd: 'explorer', op: 'name', text: 'components' });
  await send({ cmd: 'key', key: 'enter' });
  s = await waitFor((w) => w.files.includes('  components'));
  check(fs.statSync(path.join(proj, 'src/components')).isDirectory() && s.files.includes('  components'), 'the folder is created inside it');

  // Right-click a file, then Copy path from its menu (a real click on the item): its full path goes on the clipboard.
  execFileSync('pbcopy', { input: '' });
  const readmeRow = s.files.indexOf('README.md');
  await send({ cmd: 'mouse', x: LIST_X, y: ROW(readmeRow), button: 'right' });
  await shot('files-5-copy-path.png');
  await send({ cmd: 'mouse', x: LIST_X + 37, y: ROW(readmeRow) + 65 }); // the third item, under a separator
  const copied = execFileSync('pbpaste', { encoding: 'utf8' });
  check(copied === path.join(proj, 'README.md'), `Copy path on a file copies its full path (${copied})`);

  // Drag a file from the tree onto the terminal: its path is typed, escaped for the shell.
  s = await state();
  const shotRow = s.files.indexOf('Screen Shot (1).png');
  await send({ cmd: 'mouse', kind: 'drag', x: LIST_X, y: ROW(shotRow), to_x: TERM.x, to_y: TERM.y });
  const escaped = `${proj}/Screen\\ Shot\\ \\(1\\).png`;
  s = await waitFor((w) => screen(w).replace(/\n/g, '').includes(escaped), 4000);
  check(screen(s).replace(/\n/g, '').includes(escaped), `dragging a file onto the terminal types its escaped path (${screen(s).split('\n')[0]})`);
  check(s.terminals[0].active, 'the terminal is still the active one');
  await send({ cmd: 'type', text: '\u0015' }); // clear the line

  // Files dropped from Finder work the same way.
  await send({ cmd: 'mouse', kind: 'file_drop', x: TERM.x, y: TERM.y, paths: [path.join(proj, 'README.md'), path.join(proj, 'src/app.ts')] });
  const both = `${proj}/README.md ${proj}/src/app.ts`;
  s = await waitFor((w) => screen(w).replace(/\n/g, '').includes(both), 4000);
  check(screen(s).replace(/\n/g, '').includes(both), 'files dropped from Finder are typed too, separated by spaces');
  await shot('files-5-dropped.png');
  await send({ cmd: 'type', text: '\u0015' });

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
