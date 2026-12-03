// Checks what a mouse wheel does in a terminal through the control socket (TERN_TEST=1):
// programs that ask for mouse reports (Claude Code with "tui": "fullscreen", vim with mouse=a, htop) get wheel
// reports; other full-screen programs (less, man) get arrow keys; a plain shell scrolls Tern's own scrollback.
// Build first: cargo build --features test-support   Usage: node tests/mouse.mjs [binary]
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const echo = path.join(root, 'tests/fixtures/mouse-echo.py');
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-mouse-'));
const ud = path.join(work, 'ud');
fs.mkdirSync(ud);
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'mouse', folder: work, terminals: [{ id: 't1', cwd: work }], activeTerminalId: 't1', openFiles: [], layout }] }));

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
  const screen = async () => (await send({ cmd: 'state' })).workspaces[0].terminals[0].screen;
  const waitScreen = async (pred, ms = 8000) => {
    const t0 = Date.now();
    let s = '';
    while (Date.now() - t0 < ms) {
      s = await screen();
      if (pred(s)) return s;
      await sleep(100);
    }
    return s;
  };
  // Lines the stand-in program printed for its input, oldest first.
  const inputs = (s) => s.split('\n').filter((l) => l.startsWith('IN ')).map((l) => l.slice(3));
  const wheel = (x, y, lines) => send({ cmd: 'mouse', kind: 'scroll', x, y, lines });
  const run = async (modes) => {
    await send({ cmd: 'type', text: `clear; python3 '${echo}' ${modes}\n` });
    return waitScreen((s) => s.includes('READY'));
  };
  const quit = async () => {
    await send({ cmd: 'type', text: 'q' });
    await waitScreen((s) => !s.includes('READY'));
  };

  await waitScreen((s) => s.trim().length > 0); // the shell prompt

  // Claude Code's full-screen mode: alternate screen plus SGR mouse reports.
  await run('alt sgr');
  await wheel(500, 300, 3);
  await wheel(700, 300, -2);
  // Several reports can arrive in one read, so split them apart.
  const reports = (s) => [...inputs(s).join('').matchAll(/ESC\[<(\d+);(\d+);(\d+)M/g)];
  let got = inputs(await waitScreen((s) => reports(s).length >= 5, 3000));
  const sgr = [...got.join('').matchAll(/ESC\[<(\d+);(\d+);(\d+)M/g)];
  check(sgr.length === 5 && got.join('').replace(/ESC\[<\d+;\d+;\d+M/g, '') === '', `wheel sends one SGR mouse report per line and nothing else (${JSON.stringify(got)})`);
  check(sgr.slice(0, 3).every((m) => m?.[1] === '64') && sgr.slice(3).every((m) => m?.[1] === '65'), 'wheel up is button 64, wheel down is button 65');
  check(sgr[0] && sgr[3] && +sgr[3][2] > +sgr[0][2] && sgr[0][3] === sgr[3][3], 'reports carry the cell under the pointer');
  check(!got.some((l) => l.includes('ESCO')), 'no arrow keys are sent to a program that asked for mouse reports');
  await quit();

  // The original mouse encoding, for programs that ask for reports without SGR.
  await run('alt x10');
  await wheel(500, 300, 1);
  got = inputs(await waitScreen((s) => inputs(s).length >= 1, 3000));
  check(got.length === 1 && got[0].startsWith('ESC[M`'), `original encoding: ESC [ M, then 32+64 for wheel up (${JSON.stringify(got)})`);
  await quit();

  // less and man: the alternate screen without mouse reports still turns the wheel into arrow keys.
  await run('alt');
  await wheel(500, 300, 2);
  got = inputs(await waitScreen((s) => inputs(s).join('').split('ESCOA').length - 1 >= 2, 3000)).join('');
  check(got === 'ESCOAESCOA', `alternate screen without mouse reports gets two ↑ keys (${JSON.stringify(got)})`);
  await quit();

  // A plain shell: the wheel scrolls Tern's scrollback and sends nothing to the shell.
  await send({ cmd: 'type', text: 'clear; seq 1 300\n' });
  let s = await waitScreen((t) => /^300$/m.test(t));
  await wheel(500, 300, 5);
  s = await waitScreen((t) => !/^300$/m.test(t), 2000);
  check(!/^300$/m.test(s) && /^29[0-9]$/m.test(s), 'in a plain shell the wheel scrolls back through earlier output');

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
