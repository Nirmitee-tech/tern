// Checks Tab and the path suggestions at the shell prompt, through the control socket (TERN_TEST=1):
// Tab reaches the shell (its own completion); typing an argument lists the folder's matching entries,
// only folders after `cd`; Tab, ↑/↓ and Escape work the list; programs in the foreground get no list.
// The shell is zsh without your own config (ZDOTDIR is a throwaway folder) unless TERN_USER_SHELL is set.
// Build first: cargo build --features test-support   Usage: node tests/complete.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-complete-'));
const ud = path.join(work, 'ud');
const zdot = path.join(work, 'zdot');
const proj = path.join(work, 'proj');
for (const d of [ud, zdot, 'src/terminal', 'scripts', 'My Folder', '.hidden', 'docs']) fs.mkdirSync(path.isAbsolute(d) ? d : path.join(proj, d), { recursive: true });
for (const f of ['server.rs', 'setup.sh', 'README.md']) fs.writeFileSync(path.join(proj, f), '');
fs.writeFileSync(path.join(proj, 'src/main.rs'), 'fn main() {}\n');
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'complete', folder: proj, terminals: [{ id: 't1', cwd: proj }], activeTerminalId: 't1', openFiles: [], layout }] }));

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

const env = { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' };
if (!process.env.TERN_USER_SHELL) Object.assign(env, { SHELL: '/bin/zsh', ZDOTDIR: zdot });
const child = spawn(bin, [], { env, stdio: 'ignore' });
try {
  const { send, close } = await connect();
  const term = async () => (await send({ cmd: 'state' })).workspaces[0].terminals[0];
  const waitFor = async (pred, ms = 5000) => {
    const t0 = Date.now();
    let t;
    while (Date.now() - t0 < ms) {
      t = await term();
      if (pred(t)) return t;
      await sleep(80);
    }
    return t;
  };
  // The last non-empty screen line: the command line being typed.
  const line = (t) => t.screen.split('\n').filter((l) => l.trim()).at(-1) ?? '';
  // Real key presses, as the keyboard sends them (the `type` command writes to the shell directly).
  const press = (key, char) => send({ cmd: 'key', key, char });
  const keys = async (text) => {
    for (const ch of text) await press(ch === ' ' ? 'space' : ch.toLowerCase(), ch);
  };
  const killLine = async () => {
    await send({ cmd: 'type', text: '\x15' }); // Ctrl+U
    await sleep(300);
  };

  await waitFor((t) => t.screen.trim().length > 0, 8000); // the prompt
  await send({ cmd: 'action', name: 'focus_terminal' });
  await sleep(300);

  // Tab goes to the shell instead of moving focus to the next control.
  await send({ cmd: 'type', text: 'cd scrip' });
  await waitFor((t) => line(t).endsWith('cd scrip'));
  await press('tab');
  let t = await waitFor((t) => line(t).includes('cd scripts'));
  check(line(t).includes('cd scripts'), `Tab reaches the shell, which completes "cd scrip" (${JSON.stringify(line(t))})`);
  await killLine();

  // After cd, only folders.
  await keys('cd s');
  t = await waitFor((t) => t.suggestions.length > 0);
  check(JSON.stringify(t.suggestions) === '["scripts","src"]', `"cd s" suggests the folders, not server.rs or setup.sh (${JSON.stringify(t.suggestions)})`);
  check(t.suggested === 0, 'the first suggestion is highlighted');
  await send({ cmd: 'screenshot', path: path.join(shots, 'tern-complete.png') });

  await press('down');
  t = await term();
  check(t.suggested === 1 && line(t).endsWith('cd s'), '↓ moves through the list and is not sent to the shell');
  await press('tab');
  t = await waitFor((t) => line(t).endsWith('cd src/') && t.suggestions.includes('terminal'));
  check(line(t).endsWith('cd src/'), `Tab types the highlighted folder and a slash (${JSON.stringify(line(t))})`);
  check(JSON.stringify(t.suggestions) === '["terminal"]', `then the folder's own folders are listed (${JSON.stringify(t.suggestions)})`);

  await press('escape');
  t = await term();
  check(t.suggestions.length === 0 && line(t).endsWith('cd src/'), 'Escape closes the list and leaves the line alone');
  await press('enter');
  t = await waitFor((t) => t.cwd.endsWith('/src'));
  check(t.cwd.endsWith('/src'), 'Enter runs the command');

  // Other commands: files too; a file ends with a space and closes the list.
  await keys('cat m');
  t = await waitFor((t) => t.suggestions.length > 0);
  check(JSON.stringify(t.suggestions) === '["main.rs"]', `"cat m" suggests files (${JSON.stringify(t.suggestions)})`);
  await press('tab');
  t = await waitFor((t) => line(t).endsWith('cat main.rs'));
  await sleep(300);
  t = await term();
  check(line(t).endsWith('cat main.rs') && t.suggestions.length === 0, `Tab completes the file and the list closes (${JSON.stringify(line(t))})`);
  await press('enter');
  await waitFor((t) => t.screen.includes('fn main() {}'));

  // Names with spaces are escaped; hidden folders show once a dot is typed.
  await keys('cd ..');
  await press('enter');
  await waitFor((t) => t.cwd === proj);
  await keys('ls My');
  t = await waitFor((t) => t.suggestions.length > 0);
  check(JSON.stringify(t.suggestions) === '["My Folder"]', `"ls My" suggests "My Folder" (${JSON.stringify(t.suggestions)})`);
  await press('tab');
  t = await waitFor((t) => line(t).endsWith('ls My\\ Folder/'));
  check(line(t).endsWith('ls My\\ Folder/'), `the space is escaped (${JSON.stringify(line(t))})`);
  await killLine();
  await keys('cd .h');
  t = await waitFor((t) => t.suggestions.length > 0);
  check(JSON.stringify(t.suggestions) === '[".hidden"]', `hidden folders once a dot is typed (${JSON.stringify(t.suggestions)})`);
  await press('escape');
  await killLine();

  // Without a list, ↑ is the shell's history again, and recalling a command shows no list.
  await press('up');
  t = await waitFor((t) => line(t).includes('cd ..'), 2000);
  await sleep(300);
  t = await term();
  check(line(t).includes('cd ..') && t.suggestions.length === 0, `↑ recalls history without opening the list (${JSON.stringify(line(t))})`);
  await killLine();

  // A program in the foreground gets its keys untouched and no list.
  await send({ cmd: 'type', text: 'cat\n' });
  await sleep(600);
  await keys('cd s');
  await sleep(500);
  t = await term();
  check(t.suggestions.length === 0, 'no list while a program (cat) is running');
  await send({ cmd: 'type', text: '\x03' });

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
