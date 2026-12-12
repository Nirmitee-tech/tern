// Checks ⌘V in a terminal through the control socket (TERN_TEST=1): text on the clipboard is pasted; an image
// (a screenshot) reaches a running program as Ctrl+V, the key Claude Code and Codex take an image from the
// clipboard on; and at the shell's prompt an image sends nothing. Your clipboard's text is put back afterwards.
// The shell is zsh without your own config (ZDOTDIR is a throwaway folder).
// Build first: cargo build --features test-support   Usage: node tests/paste.mjs [binary]
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-paste-'));
const ud = path.join(work, 'ud');
const zdot = path.join(work, 'zdot');
for (const d of [ud, zdot]) fs.mkdirSync(d);
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'paste', folder: work, terminals: [{ id: 't1', cwd: work }], activeTerminalId: 't1', openFiles: [], layout }] }));

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const savedClipboard = execFileSync('pbpaste', { encoding: 'utf8' });
const copyText = (text) => execFileSync('pbcopy', { input: text });
const copyImage = (png) => execFileSync('osascript', ['-e', `set the clipboard to (read (POSIX file "${png}") as «class PNGf»)`]);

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
  const line = (t) => t.screen.split('\n').filter((l) => l.trim()).at(-1) ?? '';
  const pasteKey = () => send({ cmd: 'key', key: 'v', mods: 'cmd' });

  await waitFor((t) => t.screen.trim().length > 0, 8000);
  await send({ cmd: 'action', name: 'focus_terminal' });
  await sleep(300);

  // Text is pasted at the prompt as before.
  copyText('echo pasted-text');
  await pasteKey();
  let t = await waitFor((t) => line(t).includes('pasted-text'));
  check(line(t).includes('echo pasted-text'), `⌘V pastes text (${JSON.stringify(line(t))})`);
  await send({ cmd: 'type', text: '\x15' }); // Ctrl+U
  await sleep(300);

  // An image at the prompt sends nothing. Had it sent Ctrl+V, zsh would insert the next Return literally (^M)
  // and the command after it would not run.
  copyImage(path.join(root, 'assets/icon.png'));
  await pasteKey();
  await sleep(300);
  await send({ cmd: 'type', text: '\r' });
  await sleep(200);
  await send({ cmd: 'type', text: 'echo after-image\r' });
  t = await waitFor((t) => /^after-image$/m.test(t.screen));
  check(/^after-image$/m.test(t.screen) && !t.screen.includes('^M'), 'an image at the shell prompt sends nothing');

  // A program reading raw bytes (as Claude Code does) receives Ctrl+V (0x16) for an image. macOS's sh is bash.
  await send({ cmd: 'type', text: "sh -c 'stty raw -echo; head -c 1 | od -An -tx1 | tr -d \" \" | sed s/^/got:/; stty sane'\r" });
  t = await waitFor((t) => t.process && t.process !== 'zsh');
  check(['sh', 'bash'].includes(t.process), `the program is running (${t.process})`);
  await sleep(300);
  await pasteKey();
  t = await waitFor((t) => /got:\w+/.test(t.screen));
  const got = t.screen.match(/got:(\w+)/)?.[1];
  check(got === '16', `⌘V with an image sends Ctrl+V to a running program (got ${got})`);

  await send({ cmd: 'quit' });
  close();
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  child.kill();
  copyText(savedClipboard);
  if (!process.env.TERN_KEEP) fs.rmSync(work, { recursive: true, force: true });
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
