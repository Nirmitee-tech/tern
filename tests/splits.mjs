// End-to-end check of several terminals in one tab: ⌘D adds one, side by side, with the tab's terminals in a list on the
// right; moving between them, dragging one to the tab bar and a tab into the list, the dividers, naming the
// tab, closing one, and all of it back after a restart. What else decides which terminals show (Focus Mode, workspaces)
// is in tests/splits-tabs.mjs. Build first: cargo build --features test-support
// Usage: node tests/splits.mjs [path-to-binary]   Screenshots go to $TERN_SHOTS (default /tmp).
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
    workspaces: [{
      id: 'w', name: 'app', folder: repo, terminals: [{ id: 't1', cwd: repo, title: 'Dev' }], activeTerminalId: 't1', openFiles: [], layout,
      bounds: { x: 80, y: 80, width: 1400, height: 800 },
    }],
  }),
);
fs.writeFileSync(path.join(userData, 'settings.json'), JSON.stringify({ checkForUpdates: false }));

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

async function connect() {
  const sock = path.join(userData, 'tern.sock');
  for (let i = 0; i < 100; i++) {
    const c = await new Promise((resolve) => {
      const s = net.connect(sock, () => resolve(s));
      s.once('error', () => resolve(null));
    });
    if (c) {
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
      // Fails the test when the socket refuses something, so a typo here isn't taken for a pass.
      const send = async (obj) => {
        const r = await new Promise((done) => { waiters.push(done); c.write(JSON.stringify(obj) + '\n'); });
        if (r.error) check(false, `${JSON.stringify(obj)}: ${r.error}`);
        return r;
      };
      return { send, close: () => c.end() };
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
      await sleep(100);
    }
    return s;
  };
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, `splits-${name}.png`) });
  const action = (name) => send({ cmd: 'action', name });
  const key = (key, mods = '') => send({ cmd: 'key', key, mods });
  const click = (r, more = {}) => send({ cmd: 'mouse', x: r.x + 30, y: r.y + r.h / 2, ...more });
  // From one row to another, dropped before or after its middle.
  const drag = (from, to, side, across) => {
    const f = side === 'before' ? 0.25 : 0.75;
    return send({ cmd: 'mouse', kind: 'drag', x: from.x + 30, y: from.y + from.h / 2, to_x: to.x + to.w * (across ? f : 0.5), to_y: to.y + to.h * (across ? 0.5 : f) });
  };
  const active = (s) => s.terminals.find((t) => t.active);
  const byId = (s, id) => s.terminals.find((t) => t.id === id);
  const row = (s, id) => s.splits.rows.find((r) => r.id === id);
  const tab = (s, id) => s.tabRects.find((r) => r.id === id);
  const prompt = (t) => /[%$] *$/m.test(t?.screen ?? '');
  // One more terminal, by `how`, and its id.
  const added = async (how) => {
    const before = (await state()).terminals.map((t) => t.id);
    await how();
    const s = await waitFor((s) => s.terminals.length > before.length && active(s) && !before.includes(active(s).id) && prompt(active(s)));
    return active(s).id;
  };
  // The rows and columns the shell in the active terminal sees.
  const size = async () => {
    // A terminal takes its new size as the window draws; reading the state draws it first.
    await state();
    await send({ cmd: 'type', text: 'clear; stty size\r' });
    await sleep(300);
    const found = (s) => active(s)?.screen.match(/^(\d+) (\d+)$/m);
    const m = found(await waitFor(found));
    return m ? { rows: Number(m[1]), cols: Number(m[2]) } : null;
  };

  let s = await waitFor((s) => prompt(byId(s, 't1')));
  const whole = await size();
  check(same(s.tabBar, ['Dev']) && s.splits.rows.length === 0 && whole?.cols > 100, `a tab with one terminal has no list (${JSON.stringify(whole)})`);

  // ⌘D: one more terminal in the same tab and folder, beside the first, and it takes the keyboard.
  const t2 = await added(() => key('d', 'cmd'));
  s = await state();
  check(same(s.splits.shown, ['t1', t2]) && same(s.tabBar, ['Dev']), `⌘D adds a terminal to the tab, not a tab (${s.splits.shown}; tabs ${s.tabBar})`);
  check(active(s).cwd === repo, `in the same folder (${active(s).cwd})`);
  const t3 = await added(() => key('d', 'cmd'));
  s = await state();
  check(same(s.splits.shown, ['t1', t2, t3]) && same(s.tabBar, ['Dev']), `and again, a third (${s.splits.shown}; tabs ${s.tabBar})`);
  const third = await size();
  const [g1, g2, g3] = ['t1', t2, t3].map((id) => byId(s, id).grid);
  check(g1[1] === g2[1] && g2[1] === g3[1] && Math.abs(g2[0] - g1[0] - (g3[0] - g2[0])) < 2, `side by side, equally wide (at ${[g1[0], g2[0], g3[0]].map(Math.round)})`);
  check(third.rows >= whole.rows - 1 && third.cols < whole.cols / 3, `each with every row (${JSON.stringify(third)} of ${JSON.stringify(whole)})`);
  check(same(s.splits.rows.map((r) => r.id), ['t1', t2, t3]) && s.splits.rows.every((r) => r.x > g3[0] + 100), `the list on the right has the three (${s.splits.rows.map((r) => r.name)})`);
  await shot('1-side-by-side');

  // Every terminal is on screen and drawn; typing goes to the one you're in.
  await send({ cmd: 'type', text: 'echo in-the-third\r' });
  s = await waitFor((s) => byId(s, t3).screen.includes('in-the-third'));
  check(['t1', t2].every((id) => !byId(s, id).screen.includes('in-the-third')) && s.splits.onScreen.length === 3, "typing goes to the one you're in only");

  // A click in the list, or in a pane, goes to that terminal; so do ⌥⌘ and an arrow, going round at the end.
  await click(row(s, t2));
  s = await state();
  check(active(s).id === t2 && s.splits.shown.length === 3, `a click in the list goes to that terminal (${active(s).id})`);
  await send({ cmd: 'mouse', x: g1[0] + 30, y: g1[1] + 40 });
  s = await state();
  check(active(s).id === 't1', `and so does one in its pane (${active(s).id})`);
  await key('left', 'cmd-alt');
  s = await state();
  check(active(s).id === t3, `⌥⌘← from the first goes round to the last (${active(s).id})`);
  await key('left', 'cmd-alt');
  s = await state();
  check(active(s).id === t2, `and on to the one before (${active(s).id})`);

  // Another tab shows alone. ⇧⌘] and ⌥⌘1 go from tab to tab, and back to the terminal you were in.
  const t4 = await added(() => key('t', 'cmd'));
  s = await state();
  const alone = await size();
  check(same(s.tabBar, ['Dev', 'app']) && s.splits.shown.length === 0 && same(alone, whole), `⌘T opens another tab, with its terminal alone (tabs ${s.tabBar}, ${JSON.stringify(alone)})`);
  await key(']', 'cmd-shift');
  s = await state();
  check(active(s).id === t2 && s.splits.shown.length === 3, `⇧⌘] goes to the first tab, at the terminal you were in (${active(s).id})`);
  await key(']', 'cmd-shift');
  s = await state();
  check(active(s).id === t4, `and again to the other tab, not through the first one's terminals (${active(s).id})`);
  await key('1', 'cmd-alt');
  s = await state();
  check(active(s).id === t2, `⌥⌘1 is the first tab (${active(s).id})`);

  // Dragged from the list to the tab bar, a terminal gets a tab of its own, and shows alone.
  await drag(row(s, t3), tab(s, t4), 'after', true);
  s = await waitFor((s) => s.tabBar.length === 3);
  check(same(s.tabRects.map((r) => r.id), ['t1', t4, t3]) && active(s).id === t3 && s.splits.shown.length === 0, `dragged to the tab bar it is a tab, where it was dropped (${s.tabRects.map((r) => r.id)})`);
  const out = await size();
  check(same(out, whole), `with the whole window for itself (${JSON.stringify(out)})`);
  // Dropped on the tab it is in, it goes next to that; and the first of a tab's terminals can go too.
  await click(tab(s, 't1'));
  s = await state();
  await drag(row(s, 't1'), tab(s, 't1'), 'before', true);
  s = await waitFor((s) => s.tabBar.length === 4);
  check(same(s.tabRects.map((r) => r.id), ['t1', t2, t4, t3]) && active(s).id === 't1' && s.splits.all.length === 0, `also when dropped on its own tab (${s.tabRects.map((r) => r.id)})`);

  // Tabs dragged together again: into the list of the shown one, where they are dropped.
  await key('d', 'cmd');
  s = await waitFor((s) => s.splits.shown.length === 2);
  const t5 = active(s).id;
  s = await state();
  await drag(tab(s, t3), row(s, t5), 'before');
  s = await waitFor((s) => s.splits.shown.length === 3);
  check(same(s.splits.shown, ['t1', t3, t5]) && active(s).id === t3 && s.tabBar.length === 3, `a tab dragged into the list joins the tab there (${s.splits.shown})`);
  await drag(row(s, 't1'), row(s, t5), 'after');
  s = await waitFor((s) => s.splits.shown[2] === 't1');
  check(same(s.splits.shown, [t3, t5, 't1']), `and a terminal dragged within the list changes places (${s.splits.shown})`);
  // Past the last tab, where the bar is empty.
  s = await state();
  await send({ cmd: 'mouse', kind: 'drag', x: row(s, t5).x + 30, y: row(s, t5).y + 13, to_x: 1200, to_y: s.tabRects[0].y + 10 });
  s = await waitFor((s) => s.splits.shown.length === 0);
  check(s.tabRects.at(-1)?.id === t5 && active(s).id === t5, `dropped past the last tab, one goes last (${s.tabRects.map((r) => r.id)})`);
  // ⇧⌘↩ does what the drag to the tab bar does, and the tab's menu what the drag into the list does.
  await action(`select_terminal:${s.terminals.findIndex((t) => t.id === 't1')}`);
  await action(`join_tab:${t5}`);
  s = await waitFor((s) => s.splits.shown.length === 3);
  check(same(s.splits.shown, [t3, 't1', t5]), `"Move into the shown tab" puts it last (${s.splits.shown})`);
  await key('enter', 'cmd-shift');
  s = await waitFor((s) => s.splits.shown.length === 0);
  check(active(s).id === t5 && same(s.splits.all, [[t3, 't1']]), `⇧⌘↩ gives it its own tab again (${JSON.stringify(s.splits.all)})`);

  // The divider between two shares their room out differently.
  await action(`select_terminal:${s.terminals.findIndex((t) => t.id === t3)}`);
  s = await state();
  const half = await size();
  const [ax, ay] = byId(s, t3).grid;
  const divider = byId(s, 't1').grid[0] - (ax - 225) - 3; // the project list is 220 wide, then its divider
  await send({ cmd: 'mouse', kind: 'drag', x: divider, y: ay + 60, to_x: divider + 160, to_y: ay + 60 });
  const wider = await size();
  s = await state();
  check(wider.cols > half.cols + 12 && s.splits.shares[0] > s.splits.shares[1], `dragging the divider widens the one on its left (${half.cols} to ${wider.cols} columns)`);

  // The list's left edge drags too: wider, and narrower down to where a name still shows.
  const list = (s) => Math.round(s.splits.rows[0].w);
  const pull = async (by) => {
    const r = (await state()).splits.rows[0];
    // The rows are 5 in from the list, and the line in the middle of the divider's 5.
    const x = r.x - 5 - 2.5;
    await send({ cmd: 'mouse', kind: 'drag', x, y: r.y + 300, to_x: x + by, to_y: r.y + 300 });
    return state();
  };
  const was = list(await state());
  const before = await size();
  s = await pull(-90);
  check(Math.abs(list(s) - was - 90) <= 1 && (await size()).cols < before.cols, `dragging the list's edge makes it wider (${was} to ${list(s)})`);
  s = await pull(400);
  check(list(s) === 62 && (await size()).cols > before.cols, `and narrower, but not gone (${list(s)})`);
  await shot('4-narrow-list');
  s = await pull(-2000);
  check(list(s) === 410, `nor over the terminals (${list(s)})`);
  s = await pull(210);
  const width = list(s);
  check(s.splits.shown.length === 2, 'the terminals stay in the tab');

  // A double-click names the tab, apart from its terminals.
  await click(tab(s, t3));
  await click(tab(s, t3), { count: 2 });
  s = await waitFor((s) => s.renaming === 'split');
  await send({ cmd: 'tab', index: 0, op: 'name', value: 'Servers' });
  await key('enter');
  s = await waitFor((s) => s.renaming === '');
  check(s.tabBar.includes('Servers') && same(s.splits.rows.map((r) => r.name), ['app', 'Dev']), `a double-click names the tab, not a terminal in it (tabs ${s.tabBar}; list ${s.splits.rows.map((r) => r.name)})`);

  // Saved, and back after a restart.
  await sleep(1200);
  const shares = s.splits.shares;
  const saved = JSON.parse(fs.readFileSync(path.join(userData, 'state.json'), 'utf8')).workspaces[0];
  check(saved.splits?.length === 1 && saved.splits[0].name === 'Servers' && saved.splits[0].panes.length === 2, `saved with the window (${JSON.stringify(saved.splits)})`);
  await send({ cmd: 'quit' });
  close();
  await new Promise((r) => child.once('exit', r));
  child = launch();
  ({ send, close } = await connect());
  s = await waitFor((s) => s.splits.shown.length === 2 && s.splits.onScreen.every((id) => byId(s, id).grid && prompt(byId(s, id))));
  check(same(s.splits.shown, [t3, 't1']) && same(s.splits.shares.map((x) => x.toFixed(2)), shares.map((x) => x.toFixed(2))), `after a restart they are together as they were (${JSON.stringify(s.splits.shown)}, ${s.splits.shares})`);
  check(s.tabBar.includes('Servers'), `under the tab's name (${s.tabBar})`);
  check(list(s) === width, `and the list is as wide as it was dragged (${list(s)})`);
  // No name goes back to that of its first terminal.
  await click(tab(s, t3));
  await click(tab(s, t3), { count: 2 });
  await waitFor((s) => s.renaming === 'split');
  await send({ cmd: 'tab', index: 0, op: 'name', value: '' });
  await key('enter');
  s = await waitFor((s) => s.renaming === '');
  check(!s.tabBar.includes('Servers'), `and with no name it goes by its first terminal's (${s.tabBar})`);
  await shot('2-restored');

  // Closing one goes to the next in its tab, and the last left is a tab as any other.
  await action(`select_terminal:${s.terminals.findIndex((t) => t.id === t3)}`);
  await key('w', 'cmd');
  s = await waitFor((s) => !byId(s, t3) && active(s));
  check(active(s).id === 't1' && s.splits.shown.length === 0 && s.tabBar.includes('Dev') && !s.tabBar.includes('Servers'), `closing one of two leaves a tab with the other (${active(s).id}; tabs ${s.tabBar})`);
  const last = await size();
  check(same(last, whole), `which has the whole window (${JSON.stringify(last)})`);

  // A terminal moved to another project leaves the tab.
  const t6 = await added(() => key('d', 'cmd'));
  await action('prev_pane');
  s = await state();
  await send({ cmd: 'tab', index: s.terminals.findIndex((t) => t.id === t6), op: 'new_group' });
  s = await waitFor((s) => s.splits.all.length === 0);
  check(s.splits.all.length === 0 && active(s)?.id === 't1', `one moved to another project leaves the tab (${JSON.stringify(s.splits.all)}, ${active(s)?.id})`);

  // The keys, in Settings.
  await send({ cmd: 'settings_page', op: 'open' });
  await send({ cmd: 'settings_page', op: 'section', value: 'bindings' });
  await send({ cmd: 'settings_page', op: 'bindings_search', value: 'tab' });
  await shot('3-shortcuts');
  await send({ cmd: 'settings_page', op: 'bindings_search', value: '' });
  s = await state();
  const keys = (id) => s.bindings?.rows.find((r) => r.id === id)?.bindings;
  check(same(keys('splitTerminal'), ['cmd-d in terminal']) && keys('nextPane')?.length === 2 && keys('previousPane')?.length === 2 && keys('ownTab')?.length === 1, `their shortcuts are in Input bindings (${['splitTerminal', 'nextPane', 'previousPane', 'ownTab'].map((id) => `${id}: ${keys(id)}`).join('; ')})`);
  check(['editorBeside', 'editorLeft', 'editorAbove', 'editorBelow'].every((id) => same(keys(id), [])), "and so are the terminal's sides, to give a key");
  close();
} catch (e) {
  failures.push(String(e?.stack ?? e));
  console.error(e);
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'All checks passed');
process.exit(failures.length ? 1 : 0);
