// End-to-end check of a project's terminals split into panes: right and down, nested, moving between them, a
// click, a divider dragged, maximize, a tab with no pane shown alone, a second split, closing a pane, the layout
// coming back after a restart, and a terminal moved to another project leaving the panes. Build first: cargo build --features test-support
// Usage: node tests/splits.mjs [path-to-binary]   Screenshots go to $TERN_SHOTS (default /tmp).
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
// Short: the control socket's path has to fit in 104 characters.
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-sp-'));
const repo = path.join(work, 'app');
const userData = path.join(work, 'ud');
fs.mkdirSync(repo, { recursive: true });
fs.mkdirSync(userData, { recursive: true });
execFileSync('git', ['-C', repo, 'init', '-q', '-b', 'main']);
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(
  path.join(userData, 'state.json'),
  JSON.stringify({
    version: 1,
    openWindows: ['w'],
    workspaces: [{ id: 'w', name: 'app', folder: repo, terminals: [{ id: 't1', cwd: repo }], activeTerminalId: 't1', openFiles: [], layout }],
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
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, name) });
  const action = (name) => send({ cmd: 'action', name });
  const active = (s) => s.terminals.find((t) => t.active);
  const byId = (s, id) => s.terminals.find((t) => t.id === id);
  const walk = (n) => (n == null ? [] : n.pane ? [n.pane] : [...walk(n.split.first), ...walk(n.split.second)]);
  const leaves = (s) => walk(s.splits.tree);
  const splitsOf = (s) => JSON.stringify(s.splits.all.map(walk));
  const beside = (s) => s.terminals.filter((t) => t.beside).map((t) => t.id);
  const pick = (s, id) => action(`select_terminal:${s.terminals.findIndex((t) => t.id === id)}`);
  const prompt = (t) => /[%$] *$/m.test(t?.screen ?? '');
  // The rows and columns the shell in the active terminal sees.
  const size = async () => {
    // A terminal takes its new size as the window draws; reading the state draws it first.
    await state();
    await send({ cmd: 'type', text: 'clear; stty size\r' });
    await sleep(400);
    const found = (s) => active(s)?.screen.match(/^(\d+) (\d+)$/m);
    const m = found(await waitFor(found));
    return m ? { rows: Number(m[1]), cols: Number(m[2]) } : null;
  };

  let s = await waitFor((s) => prompt(byId(s, 't1')));
  const whole = await size();
  check(s.splits.tree === null && whole?.cols > 100, `one terminal fills the window, unsplit (${JSON.stringify(whole)})`);

  // Split right: a new terminal in the same folder beside it, which takes the keyboard.
  await action('split_right');
  s = await waitFor((s) => s.terminals.length === 2 && leaves(s).length === 2 && prompt(active(s)));
  const t2 = active(s)?.id;
  check(JSON.stringify(leaves(s)) === JSON.stringify(['t1', t2]) && s.splits.tree.split.axis === 'right', `split right puts a new terminal beside the first (${JSON.stringify(s.splits.tree)})`);
  check(active(s)?.cwd === repo, `in the same folder (${active(s)?.cwd})`);
  const half = await size();
  check(half && half.rows >= whole.rows - 1 && half.cols < whole.cols * 0.6, `side by side, each has half the columns and (but for the outline) every row (${JSON.stringify(half)} of ${JSON.stringify(whole)})`);

  // Split that one down: one on the left beside two stacked.
  await action('split_down');
  s = await waitFor((s) => s.terminals.length === 3 && leaves(s).length === 3 && prompt(active(s)));
  const t3 = active(s)?.id;
  check(JSON.stringify(leaves(s)) === JSON.stringify(['t1', t2, t3]), `split down nests inside the right pane (${JSON.stringify(leaves(s))})`);
  const quarter = await size();
  check(quarter && quarter.cols === half.cols && quarter.rows < whole.rows * 0.6, `stacked, each has half the rows (${JSON.stringify(quarter)})`);
  await shot('splits-1-three-panes.png');

  // Every pane's terminal is on screen and drawn; typing goes to the one you're in.
  await send({ cmd: 'type', text: 'echo in-the-bottom-pane\r' });
  s = await waitFor((s) => byId(s, t3).screen.includes('in-the-bottom-pane'));
  check(!byId(s, 't1').screen.includes('in-the-bottom-pane') && !byId(s, t2).screen.includes('in-the-bottom-pane'), 'typing goes to the pane you are in only');
  check(s.terminals.every((t) => t.grid), 'all three panes are drawn');

  // ⌥⌘ and an arrow move between panes.
  await action('focus_pane:left');
  s = await state();
  check(active(s)?.id === 't1', `left of the bottom pane is the tall one (${active(s)?.id})`);
  await action('focus_pane:right');
  s = await state();
  check(active(s)?.id === t2, `right of the tall one is the top one (${active(s)?.id})`);
  await action('focus_pane:down');
  s = await state();
  check(active(s)?.id === t3, `below the top one is the bottom one (${active(s)?.id})`);

  // A click in a pane moves there.
  const [x1, y1] = byId(s, 't1').grid;
  await send({ cmd: 'mouse', x: x1 + 30, y: y1 + 40 });
  s = await state();
  check(active(s)?.id === 't1', `a click in a pane moves to it (${active(s)?.id})`);

  // Maximize shows the pane you're in alone, and again shows them all.
  await action('maximize_pane');
  s = await state();
  const alone = await size();
  check(s.splits.maximized && alone?.cols === whole.cols && alone?.rows === whole.rows, `maximize shows the pane alone at the window's size (${JSON.stringify(alone)})`);
  await shot('splits-2-maximized.png');
  await action('maximize_pane');
  s = await state();
  const back = await size();
  check(!s.splits.maximized && leaves(s).length === 3 && Math.abs(back?.cols - half.cols) <= 2, `and maximize again brings the panes back (${JSON.stringify(back)})`);

  // The divider between the left pane and the right column drags; the left pane widens.
  s = await state();
  const [lx] = byId(s, 't1').grid;
  const [rx, ry] = byId(s, t2).grid;
  const pad = lx - 225; // the project list is 220 wide, then its divider
  const divider = rx - pad - 3;
  await send({ cmd: 'mouse', kind: 'drag', x: divider, y: ry + 60, to_x: divider + 160, to_y: ry + 60 });
  await sleep(300);
  const wider = await size();
  check(wider && wider.cols > half.cols + 8, `dragging the divider right widens the left pane (${JSON.stringify(wider)} was ${JSON.stringify(half)})`);
  s = await state();
  check(s.splits.tree.split.ratio > 0.55, `and the split keeps its new ratio (${s.splits.tree.split.ratio})`);

  // The tabs of the panes beside the one you're in are marked as on screen.
  check(JSON.stringify(beside(s).sort()) === JSON.stringify([t2, t3].sort()), `the other panes' tabs are marked on screen (${beside(s)})`);

  // A tab with no pane shows alone, at full size, and the split is kept for when one of its tabs is picked.
  await action('new_terminal');
  s = await waitFor((s) => s.terminals.length === 4 && prompt(active(s)));
  const t4 = active(s)?.id;
  check(s.splits.tree === null && splitsOf(s) === JSON.stringify([['t1', t2, t3]]), `a new terminal shows alone and the split is kept (${JSON.stringify(s.splits)})`);
  check(beside(s).length === 0, `and no tab is marked on screen beside it (${beside(s)})`);
  const solo = await size();
  check(solo?.cols === whole.cols && solo?.rows === whole.rows, `at the window's size (${JSON.stringify(solo)})`);
  await pick(s, t2);
  s = await state();
  check(JSON.stringify(leaves(s)) === JSON.stringify(['t1', t2, t3]) && active(s)?.id === t2, `picking a tab of the split brings the split back, at that pane (${JSON.stringify(leaves(s))}, ${active(s)?.id})`);
  await pick(s, t4);
  s = await state();
  check(s.splits.tree === null && active(s)?.id === t4, `picking the lone tab again shows it alone (${JSON.stringify(s.splits.tree)})`);
  // Cycling through the tabs shows each where it is, and leaves the layout as it was.
  for (let i = 0; i < 4; i++) await action('next_terminal');
  s = await state();
  check(active(s)?.id === t4 && splitsOf(s) === JSON.stringify([['t1', t2, t3]]), `cycling through every tab changes no pane (${splitsOf(s)})`);
  await pick(s, 't1');
  s = await state();
  // From a tab's menu, another terminal goes beside the one you're in.
  await action(`split_with:down:${t4}`);
  s = await state();
  check(JSON.stringify(leaves(s)) === JSON.stringify(['t1', t4, t2, t3]) && active(s)?.id === t4, `a tab's "Split down" puts that terminal under the one you're in (${JSON.stringify(leaves(s))})`);
  await shot('splits-3-grid.png');

  // Closing a terminal closes its pane, and its neighbour takes the space and the keyboard.
  await action('close_terminal');
  s = await waitFor((s) => s.terminals.length === 3);
  check(JSON.stringify(leaves(s)) === JSON.stringify(['t1', t2, t3]) && active(s)?.id === 't1', `closing a pane's terminal gives its space to its neighbour (${JSON.stringify(leaves(s))}, ${active(s)?.id})`);

  // The layout is saved with the project and comes back with its terminals.
  await sleep(1200);
  const saved = JSON.parse(fs.readFileSync(path.join(userData, 'state.json'), 'utf8')).workspaces[0];
  const savedSplits = Object.values(saved.projects ?? {}).find((p) => p.splits)?.splits;
  check(savedSplits?.length === 1 && savedSplits[0].split?.axis === 'right', `the layout is saved with the project (${JSON.stringify(savedSplits)})`);
  await send({ cmd: 'quit' });
  close();
  await new Promise((r) => child.once('exit', r));
  child = launch();
  ({ send, close } = await connect());
  s = await waitFor((s) => s.terminals.length === 3 && leaves(s).length === 3 && s.terminals.every((t) => t.grid));
  check(JSON.stringify(leaves(s)) === JSON.stringify(['t1', t2, t3]), `after a restart the panes come back (${JSON.stringify(leaves(s))})`);
  check(s.splits.tree?.split?.ratio > 0.55, `with the divider where it was left (${s.splits.tree?.split?.ratio})`);
  await shot('splits-4-restored.png');

  // Closing panes down to one leaves no split.
  await action(`select_terminal:${s.terminals.findIndex((t) => t.id === t3)}`);
  await action('close_terminal');
  await waitFor((s) => s.terminals.length === 2);
  await action('close_terminal');
  s = await waitFor((s) => s.terminals.length === 1);
  check(s.splits.tree === null && !s.splits.maximized, `with one terminal left there is no split (${JSON.stringify(s.splits)})`);
  const last = await size();
  check(last?.cols === whole.cols && last?.rows === whole.rows, `and it fills the window again (${JSON.stringify(last)})`);

  // A project keeps more than one split: one picked shows, the other waits.
  s = await state();
  const a1 = active(s).id;
  await action('split_right');
  s = await waitFor((s) => s.terminals.length === 2 && leaves(s).length === 2);
  const a2 = active(s).id;
  await action('new_terminal');
  s = await waitFor((s) => s.terminals.length === 3 && prompt(active(s)));
  const b1 = active(s).id;
  await action('split_down');
  s = await waitFor((s) => s.terminals.length === 4 && leaves(s).length === 2);
  const b2 = active(s).id;
  check(splitsOf(s) === JSON.stringify([[a1, a2], [b1, b2]]) && JSON.stringify(leaves(s)) === JSON.stringify([b1, b2]), `a terminal shown alone splits into a second split (${splitsOf(s)})`);
  await pick(s, a2);
  s = await state();
  check(JSON.stringify(leaves(s)) === JSON.stringify([a1, a2]), `and picking a tab of the first shows the first (${JSON.stringify(leaves(s))})`);

  // A terminal moved to another project leaves this one's panes at once.
  await action('focus_pane:left');
  s = await state();
  await send({ cmd: 'tab', index: s.terminals.findIndex((t) => t.id === a2), op: 'new_group' });
  s = await waitFor((s) => s.splits.tree === null);
  check(s.splits.tree === null && active(s)?.id === a1 && splitsOf(s) === JSON.stringify([[b1, b2]]), `moving a pane's terminal to another project takes it out of the panes (${JSON.stringify(s.splits)}, ${active(s)?.id})`);
  const moved = await size();
  check(moved?.cols === whole.cols && moved?.rows === whole.rows, `and the one left fills the window (${JSON.stringify(moved)})`);
  close();
} catch (e) {
  failures.push(String(e?.stack ?? e));
  console.log(e);
} finally {
  child.kill();
  fs.rmSync(work, { recursive: true, force: true });
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'All checks passed');
process.exit(failures.length ? 1 : 0);
