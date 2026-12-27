// Checks what Tern does its own way on Windows, through its control pipe (TERN_TEST=1): the shells and what their
// prompts say, the program in front and an agent's status, paths, the shortcuts, starting Tern again, and that it
// comes back as it was. The parts all systems share have tests of their own.
// Build first: cargo build --features test-support   Usage: node tests/windows.mjs [binary]
// TERN_SHELLS picks the shells (powershell,cmd,bash; those that are installed). Screenshots go to $TERN_SHOTS.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { cleanUp } from './fixtures/cleanup.mjs';
import { socketIn, windows } from './fixtures/socket.mjs';

if (!windows) {
  console.log('This test is for Windows.');
  process.exit(0);
}

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = path.resolve(process.argv[2] ?? path.join(root, 'target/debug/tern.exe'));
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
// The long form: a short one (RUNNER~1) is another spelling of the same folder.
const work = fs.mkdtempSync(path.join(fs.realpathSync.native(os.tmpdir()), 'tern-windows-'));
const failures = [];
const check = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) failures.push(what); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const same = (a, b) => a?.toLowerCase() === b?.toLowerCase();

const demo = path.join(work, 'demo app');
fs.mkdirSync(path.join(demo, 'src', 'deep'), { recursive: true });
fs.writeFileSync(path.join(demo, 'README.md'), '# Demo\n');
fs.writeFileSync(path.join(demo, 'src', 'deep', 'one.rs'), 'fn main() {}\n');
const git = (...a) => execFileSync('git', ['-C', demo, '-c', 'user.email=t@example.com', '-c', 'user.name=t', ...a]);
git('init', '-q', '-b', 'main');
git('add', '.');
git('commit', '-qm', 'start');
fs.appendFileSync(path.join(demo, 'src', 'deep', 'one.rs'), '// changed\n');

const system = process.env.SystemRoot ?? 'C:\\Windows';
const SHELLS = {
  powershell: path.join(system, 'System32\\WindowsPowerShell\\v1.0\\powershell.exe'),
  cmd: path.join(system, 'System32\\cmd.exe'),
  bash: path.join(process.env.ProgramFiles ?? 'C:\\Program Files', 'Git\\bin\\bash.exe'),
};
const wanted = (process.env.TERN_SHELLS ?? 'powershell,cmd,bash').split(',').filter((name) => fs.existsSync(SHELLS[name]));

const setup = (name) => {
  const ud = path.join(work, name);
  fs.mkdirSync(ud);
  const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
  fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [
    { id: 'w', name, folder: demo, terminals: [{ id: 'a', cwd: demo }], activeTerminalId: 'a', openFiles: [], layout }] }));
  fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ checkForUpdates: false }));
  return ud;
};
const envOf = (ud, shell) => ({ ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: SHELLS[shell] });
const dial = (name) => new Promise((res, rej) => { const s = net.connect(name, () => res(s)); s.once('error', rej); });
async function until(get, ms = 15000) {
  for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(100)) {
    try { const got = await get(); if (got) return got; } catch {}
  }
  return null;
}

async function launch(ud, shell) {
  const child = spawn(bin, [], { env: envOf(ud, shell), stdio: ['ignore', 'ignore', 'inherit'] });
  const exited = new Promise((r) => child.once('exit', r));
  const c = await until(() => dial(socketIn(ud)), 30000);
  if (!c) { child.kill(); throw new Error('no control pipe'); }
  let buf = ''; const w = [];
  c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
  c.on('error', () => {});
  const send = (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); });
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 15000) => { await until(async () => pred(await state()), ms); return state(); };
  const quit = async () => { await sleep(700); send({ cmd: 'quit' }); await Promise.race([exited, sleep(5000)]); child.kill(); };
  return { send, state, waitFor, quit, exited, type: (text) => send({ cmd: 'type', text }), key: (key, mods, char) => send({ cmd: 'key', key, mods, char }) };
}

/** What each shell has to do for its terminal to know the folder, the program and the agent in it. */
async function shellWorks(shell) {
  const t = await launch(setup(shell), shell);
  const term = (s) => s.terminals[0];
  try {
    let s = await t.waitFor((s) => term(s).branch === 'main' && !term(s).process && /[>$]\s*$/.test(term(s).screen.trimEnd()));
    check(same(term(s).cwd, demo) && term(s).branch === 'main', `${shell}: starts in its folder, on its branch (${term(s).cwd}, ${term(s).branch})`);
    check(!term(s).process, `${shell}: at its prompt nothing runs (${term(s).process})`);
    check(!term(s).screen.includes('9;9'), `${shell}: what the prompt says to Tern isn't shown`);

    await t.type('cd src\r');
    s = await t.waitFor((s) => same(term(s).cwd, path.join(demo, 'src')));
    check(same(term(s).cwd, path.join(demo, 'src')), `${shell}: the folder follows cd (${term(s).cwd})`);

    // An agent asks whether the terminal shows its status, then says it.
    const pipe = `\\\\.\\pipe\\tern-agent-${process.pid}-${shell}`;
    const answers = path.join(work, `answers-${shell}`);
    // Bash takes a backslash as it is only between single quotes, cmd knows no others than double ones.
    const quote = shell === 'bash' ? "'" : '"';
    // Git's bash has an alias that starts node in winpty, which keeps its status to itself.
    await t.type(`${shell === 'bash' ? 'command ' : ''}node ${[path.join(root, 'tests', 'fixtures', 'agent.mjs'), pipe, answers].map((arg) => quote + arg + quote).join(' ')}\r`);
    const agent = await until(() => dial(pipe));
    check(!!agent, `${shell}: a program starts`);
    if (agent) {
      await new Promise((r) => agent.once('data', r));
      const says = (bytes) => new Promise((r) => { agent.once('data', r); agent.write(bytes); });
      s = await t.waitFor((s) => term(s).process === 'node');
      check(term(s).process === 'node', `${shell}: and is the one in front (${term(s).process})`);
      await says('\x1b]7501;?\x07\x1b[c');
      const answered = await until(() => /\x1b\[\?[\d;]*c/.test(fs.readFileSync(answers, 'latin1')) && fs.readFileSync(answers, 'latin1'), 5000);
      check(!!answered?.includes('7501;?'), `${shell}: an agent hears that its status is shown (${JSON.stringify(answered)})`);
      await says('\x1b]7501;state=working:app=claude-code\x07');
      s = await t.waitFor((s) => term(s).status === 'Working', 5000);
      check(term(s).status === 'Working', `${shell}: and its status is (${term(s).status})`);
      agent.on('error', () => {});
      agent.write('quit');
      s = await t.waitFor((s) => !term(s).process);
      check(!term(s).process, `${shell}: when it ends the prompt is back (${term(s).process})`);
    }
    await t.send({ cmd: 'screenshot', path: path.join(shots, `windows-${shell}.png`) });
  } finally {
    await t.quit();
  }
}

/** Paths, shortcuts and starting again, in one shell. */
async function appWorks(shell) {
  const ud = setup('app');
  let t = await launch(ud, shell);
  try {
    await t.waitFor((s) => s.terminals[0].branch === 'main');

    // Git names files with /, Windows with \.
    await t.key('g', 'ctrl-shift');
    let s = await t.waitFor((s) => s.panel === 'git' && s.git.length > 0);
    check(s.git.some((name) => name.includes('one.rs')), `Ctrl+Shift+G lists the changed file (${s.git})`);
    await t.send({ cmd: 'git_open', path: 'src/deep/one.rs' });
    s = await t.waitFor((s) => s.activePatch);
    check(!!s.activePatch?.includes('// changed'), 'and its changes open');
    await t.send({ cmd: 'open', path: `${demo}/src/deep/one.rs` });
    await t.send({ cmd: 'open', path: path.join(demo, 'src', 'deep', 'one.rs') });
    s = await t.waitFor((s) => s.activeText?.startsWith('fn main'));
    check(s.tabs.length === 2, `a file has one tab, however its path is written (${s.tabs})`);

    await t.key('p', 'ctrl-shift');
    s = await t.waitFor((s) => s.palette);
    check(s.palette?.mode === 'commands' && s.palette.items.length > 15, `Ctrl+Shift+P opens the palette (${s.palette?.items.length} commands)`);
    check(!s.palette?.items.some((name) => /remote access|hide/i.test(name)), 'without what Windows has no version of');
    await t.key('escape');
    await t.waitFor((s) => !s.palette);
    await t.key('p', 'alt-shift');
    await t.waitFor((s) => s.palette?.mode === 'open');
    await t.send({ cmd: 'palette', op: 'query', value: 'one.rs' });
    s = await t.waitFor((s) => s.palette?.items.some((name) => name.includes('one.rs')));
    check(s.palette?.items.some((name) => name.includes('src/deep/one.rs')), `Alt+Shift+P finds a file (${s.palette?.items})`);
    await t.key('escape');
    await t.waitFor((s) => !s.palette);
    await t.send({ cmd: 'action', name: 'focus_terminal' });
    await t.key('t', 'ctrl-shift');
    s = await t.waitFor((s) => s.terminals.length === 2);
    check(s.terminals.length === 2, 'Ctrl+Shift+T opens a terminal');

    // On a German keyboard { is AltGr+7, which Windows gives as Ctrl+Alt+7: a shortcut only when it types nothing.
    const shown = (s) => s.terminals.find((t) => t.active);
    await t.waitFor((s) => /[>$]\s*$/.test(shown(s).screen.trimEnd()));
    await t.key('1', 'ctrl-alt', '{');
    s = await t.waitFor((s) => shown(s).screen.trimEnd().endsWith('{'), 5000);
    check(shown(s).screen.trimEnd().endsWith('{') && s.terminals[1].active, 'AltGr types a character rather than switching tabs');
    await t.key('1', 'ctrl-alt');
    s = await t.waitFor((s) => s.terminals[0].active, 5000);
    check(s.terminals[0].active, 'and Ctrl+Alt+1 shows the first tab');
    await t.send({ cmd: 'screenshot', path: path.join(shots, 'windows-app.png') });

    // Started again with a file: the Tern that runs opens it, and the new one is done.
    const again = spawnSync(bin, [path.join('demo app', 'README.md')], { cwd: work, env: envOf(ud, shell), timeout: 15000 });
    s = await t.waitFor((s) => s.activeText?.startsWith('# Demo'));
    check(again.status === 0 && s.activeText?.startsWith('# Demo'), `started again, it hands its file over (${again.status}, ${s.tabs})`);
    spawnSync(bin, ['new notes.txt'], { cwd: demo, env: envOf(ud, shell), timeout: 15000 });
    s = await t.waitFor((s) => s.tabs.includes('new notes.txt'));
    check(s.tabs.includes('new notes.txt') && !fs.existsSync(path.join(demo, 'new notes.txt')), `a file that isn't there yet opens empty (${s.tabs})`);
    await t.key('w', 'ctrl-shift');
    await t.waitFor((s) => !s.tabs.includes('new notes.txt'));
    const version = spawnSync(bin, ['--version'], { env: envOf(ud, shell), encoding: 'utf8', timeout: 15000 }).stdout.trim();
    const own = /^version = "(.*)"/m.exec(fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8'))[1];
    check(version === own, `--version says ${own} (${version})`);

    await t.quit();
    t = await launch(ud, shell);
    // A diff is not kept, only files are.
    s = await t.waitFor((s) => s.terminals.length === 2 && s.tabs.length === 2);
    check(s.terminals.length === 2 && String(s.tabs) === 'one.rs,README.md', `it comes back with its terminals and files (${s.terminals.length}, ${s.tabs})`);

    // Closing the last window is how people leave Tern on Windows, and it comes back as after Quit.
    await sleep(700);
    t.key('f4', 'alt');
    check(await Promise.race([t.exited.then(() => true), sleep(10000).then(() => false)]), 'Alt+F4 in the last window ends Tern');
    t = await launch(ud, shell);
    s = await t.waitFor((s) => s?.terminals.length === 2);
    check(s?.terminals.length === 2, `and what it showed is there again (${s?.terminals.length})`);
  } finally {
    await t.quit();
  }
}

try {
  if (!wanted.length) throw new Error('none of the shells is installed');
  // Each shell has a Tern of its own, so they needn't wait for each other.
  await Promise.all([...wanted.map(shellWorks), appWorks(wanted[0])]);
} catch (e) {
  check(false, e.stack);
} finally {
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed` : '\nAll passed');
process.exit(failures.length ? 1 : 0);
