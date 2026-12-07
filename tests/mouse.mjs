// Checks what the mouse does in a terminal through the control socket (TERN_TEST=1): programs that ask for mouse
// reports (Claude Code with "tui": "fullscreen", Codex, opencode, vim with mouse=a, htop) get wheel reports and
// clicks, drags, releases and motion, while Shift-drag still selects in Tern; other full-screen programs (less, man)
// get arrow keys for the wheel; a plain shell scrolls Tern's own scrollback, and a selection dragged past the top or
// bottom of the text keeps scrolling it.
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
  const wheel = (x, y, lines, held) => send({ cmd: 'mouse', kind: 'scroll', x, y, lines, held });
  const term = async () => (await send({ cmd: 'state' })).workspaces[0].terminals[0];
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
  // Several reports can arrive in one read, so split them apart: [all, button, x, y, M or m].
  const sgrAll = (s) => [...inputs(s).join('').matchAll(/ESC\[<(\d+);(\d+);(\d+)([Mm])/g)];
  // The pointer moving onto the terminal first is reported as motion (button 35): the program asked for all motion.
  const reports = (s) => sgrAll(s).filter((m) => m[1] !== '35');
  let got = inputs(await waitScreen((s) => reports(s).length >= 5, 3000));
  const sgr = reports(await screen());
  check(sgr.length === 5 && got.join('').replace(/ESC\[<\d+;\d+;\d+M/g, '') === '', `wheel sends one SGR mouse report per line and nothing else (${JSON.stringify(got)})`);
  check(sgr.slice(0, 3).every((m) => m?.[1] === '64') && sgr.slice(3).every((m) => m?.[1] === '65'), 'wheel up is button 64, wheel down is button 65');
  check(sgr[0] && sgr[3] && +sgr[3][2] > +sgr[0][2] && sgr[0][3] === sgr[3][3], 'reports carry the cell under the pointer');
  check(!got.some((l) => l.includes('ESCO')), 'no arrow keys are sent to a program that asked for mouse reports');
  await quit();

  // Clicks and drags go to the program too: Claude Code and Codex place their cursor where you click, and select and
  // scroll their own view while you drag.
  const after = async (n, act) => {
    await act();
    return waitScreen((s) => reports(s).length >= n, 3000).then(reports);
  };
  await run('alt sgr');
  let r = await after(2, () => send({ cmd: 'mouse', kind: 'click', x: 520, y: 300 }));
  check(r.length === 2 && r[0][1] === '0' && r[0][4] === 'M' && r[1][1] === '0' && r[1][4] === 'm', `a click is a press and a release of button 0 (${JSON.stringify(r.map((m) => m[0]))})`);
  check(r[0][2] === r[1][2] && r[0][3] === r[1][3], 'the press and the release are for the cell clicked');
  const clickCol = +r[0][2];
  await quit();

  await run('alt sgr');
  r = await after(3, () => send({ cmd: 'mouse', kind: 'drag', x: 400, y: 300, to_x: 640, to_y: 360 }));
  r = reports(await waitScreen((s) => reports(s).some((m) => m[4] === 'm'), 3000));
  const moves = r.filter((m) => m[1] === '32');
  check(r[0]?.[1] === '0' && r[0][4] === 'M', `a drag starts with a press (${JSON.stringify(r.map((m) => m[0]))})`);
  check(moves.length >= 3 && moves.every((m, i) => i === 0 || +m[2] >= +moves[i - 1][2]), 'the drag is reported as motion with button 0 held (32), moving right');
  check(r.at(-1)[1] === '0' && r.at(-1)[4] === 'm' && +r.at(-1)[2] > +r[0][2] && +r.at(-1)[3] > +r[0][3], 'the drag ends with a release where it was let go');
  await quit();

  // Dragged past the top of the terminal, the report stays on the first row instead of going off the grid.
  await run('alt sgr');
  await send({ cmd: 'mouse', kind: 'drag', x: 500, y: 300, to_x: 500, to_y: 2 });
  r = reports(await waitScreen((s) => reports(s).some((m) => m[4] === 'm'), 3000));
  check(r.at(-1)?.[3] === '1' && r.at(-1)[4] === 'm', `a drag past the top is reported on row 1 (${r.at(-1)?.[0]})`);
  await quit();

  await run('alt sgr');
  r = await after(2, () => send({ cmd: 'mouse', kind: 'click', x: 520, y: 300, button: 'right' }));
  check(r.length === 2 && r[0][1] === '2' && r[0][4] === 'M' && r[1][1] === '2' && r[1][4] === 'm', `a right click is button 2 (${JSON.stringify(r.map((m) => m[0]))})`);
  await quit();

  // Motion with no button, for programs that asked for all motion (?1003).
  await run('alt sgr');
  await send({ cmd: 'mouse', kind: 'move', x: 300, y: 250 });
  await send({ cmd: 'mouse', kind: 'move', x: 700, y: 250 });
  r = sgrAll(await waitScreen((s) => sgrAll(s).filter((m) => m[1] === '35').length >= 2, 3000)).filter((m) => m[1] === '35');
  check(r.length >= 2 && +r.at(-1)[2] > +r[0][2], `moving the pointer is reported as motion with no button (35) (${JSON.stringify(r.map((m) => m[0]))})`);
  await quit();

  // Shift-drag selects in Tern, and the program hears nothing of it.
  await run('alt sgr');
  await send({ cmd: 'type', text: 'x' }); // the program prints a line we can select
  await waitScreen((s) => inputs(s).includes('x'));
  const before = (await screen()).split('\n').findIndex((l) => l === 'IN x');
  await send({ cmd: 'mouse', kind: 'drag', x: 260, y: 200, to_x: 900, to_y: 400, mods: 'shift' });
  await sleep(300);
  const t = await term();
  check(reports(t.screen).length === 0, `Shift-drag sends no mouse reports (${JSON.stringify(reports(t.screen).map((m) => m[0]))})`);
  check(typeof t.selection === 'string' && t.selection.length > 0 && before >= 0, 'Shift-drag selects text in Tern');
  await quit();

  // The click went to the cell under the pointer: a click further right is reported further right.
  await run('alt sgr');
  r = await after(2, () => send({ cmd: 'mouse', kind: 'click', x: 760, y: 300 }));
  check(+r[0]?.[2] > clickCol, 'a click further right is reported in a column further right');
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

  // A selection dragged past the top of the text keeps scrolling back while the pointer stays there, and takes in
  // the lines it scrolls past. The button is let go outside the terminal.
  await send({ cmd: 'type', text: 'clear; seq 1 300\n' });
  await waitScreen((t) => /^300$/m.test(t));
  const lastShown = async () => Math.max(...(await screen()).split('\n').filter((l) => /^\d+$/.test(l)).map(Number));
  const firstShown = async () => Math.min(...(await screen()).split('\n').filter((l) => /^\d+$/.test(l)).map(Number));
  const top0 = await firstShown();
  await send({ cmd: 'mouse', kind: 'drag', x: 500, y: 400, to_x: 500, to_y: 2, hold: true });
  await sleep(1200); // the pointer does not move meanwhile
  const top1 = await firstShown();
  check(top1 < top0 - 10, `holding a selection above the text scrolls back (first line shown ${top0} → ${top1})`);
  await send({ cmd: 'mouse', kind: 'release', x: 500, y: 2 });
  await sleep(300);
  const top2 = await firstShown();
  await sleep(400);
  check((await firstShown()) === top2, 'scrolling stops when the button is let go, even outside the terminal');
  let sel = (await term()).selection ?? '';
  let nums = sel.split('\n').map((l) => l.trim()).filter((l) => /^\d+$/.test(l)).map(Number);
  check(nums.length > 0 && Math.min(...nums) <= top2 && Math.max(...nums) >= top0, `the selection spans the lines scrolled past (${nums.length} lines, ${Math.min(...nums)}…${Math.max(...nums)})`);

  // And past the bottom, it scrolls forward again.
  const bottom0 = await lastShown();
  await send({ cmd: 'mouse', kind: 'drag', x: 500, y: 300, to_x: 500, to_y: 3000, hold: true });
  await sleep(800);
  const bottom1 = await lastShown();
  await send({ cmd: 'mouse', kind: 'release', x: 500, y: 3000 });
  check(bottom1 > bottom0 + 10, `holding a selection below the text scrolls forward (last line shown ${bottom0} → ${bottom1})`);

  // Turning the wheel while dragging a selection grows the selection to the lines scrolled into view.
  await wheel(500, 300, 20);
  await send({ cmd: 'mouse', kind: 'drag', x: 500, y: 500, to_x: 500, to_y: 300, hold: true });
  const selBefore = ((await term()).selection ?? '').split('\n').length;
  await wheel(500, 300, 10, true);
  await sleep(200);
  const selAfter = ((await term()).selection ?? '').split('\n').length;
  await send({ cmd: 'mouse', kind: 'release', x: 500, y: 300 });
  check(selAfter >= selBefore + 8, `the wheel during a drag grows the selection (${selBefore} → ${selAfter} lines)`);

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
