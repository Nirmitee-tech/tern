// Checks Focus Mode (issue #75) through the control socket (TERN_TEST=1): a session starts with no task; a task is
// added with the terminals picked for it; clicking one shows its project with only those as tabs, while the others run
// on; titles and descriptions change in the list; Files, Git and unsaved edits stay the project's; a closed terminal is
// replaced; a folder that isn't open is opened from the card; tasks come back after a restart; leaving shows everything.
// Build first: cargo build --features test-support   Usage: node tests/focus.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-focus-'));
const failures = [];
const check = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) failures.push(what); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const repo = (name) => {
  const dir = path.join(work, name);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, `${path.basename(name)}.md`), `# ${name}\n`);
  execFileSync('git', ['-C', dir, 'init', '-q', '-b', 'main']);
  return dir;
};
const layout = { panel: null, panelWidth: 280, railWidth: 240, editorFraction: 0.5 };
const children = [];

async function launch(ud) {
  const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
  children.push(child);
  let conn;
  for (let i = 0; i < 100 && !conn; i++) {
    await sleep(100);
    conn = await new Promise((res) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', () => res(null)); });
  }
  if (!conn) throw new Error('no control socket');
  let buf = ''; const waiting = [];
  conn.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); waiting.shift()(JSON.parse(l)); } });
  const send = (o) => new Promise((r) => { waiting.push(r); conn.write(JSON.stringify(o) + '\n'); });
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 6000) => { const t0 = Date.now(); let s; while (Date.now() - t0 < ms) { s = await state(); if (s && pred(s)) return s; await sleep(80); } return s; };
  // Fails the test when the socket refuses it, so a typo here isn't taken for a pass.
  const focus = async (op, more = {}) => { const r = await send({ cmd: 'focus', op, ...more }); if (r.error) check(false, `focus ${op}: ${r.error}`); return r; };
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, `focus-${name}.png`) });
  const click = async (rect, more = {}) => { await send({ cmd: 'mouse', x: rect.x + 60, y: rect.y + (more.dy ?? 14), ...more }); };
  const quit = async () => { await sleep(700); await send({ cmd: 'quit' }); await sleep(500); child.kill(); try { fs.rmSync(path.join(ud, 'tern.sock')); } catch {} };
  return { send, state, waitFor, focus, shot, click, quit };
}
const setup = (name, ws, settings = {}) => {
  const ud = path.join(work, name);
  fs.mkdirSync(ud, { recursive: true });
  fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name, layout, openFiles: [], bounds: { x: 80, y: 80, width: 1280, height: 800 }, ...ws }] }));
  fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ ...settings, checkForUpdates: false }));
  return ud;
};
const titles = (s) => s.focusMode.tasks.map((t) => t.title + (t.shown ? '*' : ''));
const active = (s) => s.terminals.find((t) => t.active);
const byName = (s, name) => s.terminals.find((t) => t.name === name);
const lastTick = (t) => Math.max(0, ...[...(t?.screen ?? '').matchAll(/tick-(\d+)/g)].map((m) => Number(m[1])));

// ---------- the issue's acceptance scenario, and a restart ----------
async function acceptance(A, B, C, D) {
  const ud = setup('focus', { folder: A, activeTerminalId: 'logs',
    terminals: [
      { id: 'dev', cwd: A, group: 'gA', title: 'Dev' }, { id: 'tests', cwd: A, group: 'gA', title: 'Tests' }, { id: 'logs', cwd: A, group: 'gA', title: 'Logs' },
      { id: 'docs', cwd: B, group: 'gB', title: 'Docs' }],
    groups: [{ id: 'gA', name: 'Project A', color: 'blue' }, { id: 'gB', name: 'Project B', color: 'green' }] });
  let t = await launch(ud);
  let s = await t.waitFor((s) => s.terminals.length === 4);
  const shells = Object.fromEntries(s.terminals.map((x) => [x.name, x.id]));

  // 1. A fresh session has no task, and doesn't take the project that was on screen.
  await t.send({ cmd: 'key', key: 'f', mods: 'alt-cmd' });
  s = await t.waitFor((s) => s.focusMode.on);
  check(s.focusMode.on && s.focusMode.tasks.length === 0 && s.rail.length === 0, `⌥⌘F starts Focus Mode with no task in the list (${JSON.stringify(titles(s))})`);
  check(!active(s) && s.tabBar.length === 0 && s.emptyScreen === 'No tasks yet.', `no terminal is on screen (${s.emptyScreen})`);
  check(s.terminals.length === 4, 'and all four run on');
  await t.shot('1-empty');
  await t.send({ cmd: 'action', name: 'new_terminal' });
  s = await t.waitFor((s) => s.focusMode.form);
  check(s.focusMode.form?.new && s.terminals.length === 4, '⌘T with no task asks for a task rather than opening a terminal out of sight');

  // 2. The card: nothing is guessed, and it says what it still needs.
  let f = s.focusMode.form;
  check(f.project === null && same(f.projects, ['Project A', 'Project B']) && f.needs === 'Name the task.', `the card lists the projects and picks none (${f.project}, ${f.needs})`);
  await t.focus('title', { value: 'Fix API latency' });
  await t.focus('description', { value: 'Reproduced with k6. Next: compare p95 with the new index.' });
  check((await t.state()).focusMode.form.needs === 'Choose a project.', 'then it asks for a project');
  await t.focus('project', { value: 'Project A' });
  f = (await t.state()).focusMode.form;
  check(same(f.listed, ['Dev', 'Tests', 'Logs']) && f.ticked.length === 0 && f.needs === 'Select a terminal.', `a project's terminals are listed by name, none ticked (${JSON.stringify(f.listed)}, ${f.needs})`);
  await t.focus('save');
  check((await t.state()).focusMode.tasks.length === 0, 'it is not saved with no terminal');
  await t.focus('terminal', { value: 'Dev' });
  await t.focus('terminal', { value: 'Tests' });
  // The ticks fade in over a few frames, and behind a locked screen only a screenshot draws one.
  for (let i = 0; i < 6; i++) { await t.shot('2-card'); await sleep(80); }
  // Enter in the title saves, by a real key.
  await t.send({ cmd: 'key', key: 'enter' });
  s = await t.waitFor((s) => s.focusMode.tasks.length === 1);
  check(same(titles(s), ['Fix API latency*']) && !s.focusMode.form, `Enter adds the task and shows it (${JSON.stringify(titles(s))})`);
  check(same(s.tabBar, ['Dev', 'Tests']) && active(s)?.name === 'Dev', `only its terminals are tabs (${JSON.stringify(s.tabBar)})`);
  check(s.focusMode.tasks[0].project === 'Project A' && s.rail[0]?.kind === 'task', 'the list shows it with its project');

  // 3. A second one; a project with a single terminal has it ticked.
  await t.focus('add');
  await t.focus('title', { value: 'Review documentation' });
  await t.focus('project', { value: 'Project B' });
  f = (await t.state()).focusMode.form;
  check(same(f.ticked, ['Docs']) && f.needs === null, `a project's only terminal is ticked (${JSON.stringify(f.ticked)})`);
  await t.focus('save');
  s = await t.waitFor((s) => s.focusMode.tasks.length === 2);
  check(same(titles(s), ['Fix API latency', 'Review documentation*']) && same(s.tabBar, ['Docs']) && active(s)?.name === 'Docs', `the second task shows its one terminal (${JSON.stringify(s.tabBar)})`);
  check(s.files.length === 0 || s.files.includes('B.md'), 'and its project');

  // 4. Click the first in the list: its terminals, and all of Files and Git.
  await t.click(s.rail[0]);
  s = await t.waitFor((s) => s.focusMode.tasks[0].shown);
  check(same(s.tabBar, ['Dev', 'Tests']) && active(s)?.name === 'Dev' && !s.tabBar.includes('Logs'), `a click shows the first again, without Logs (${JSON.stringify(s.tabBar)})`);
  await t.send({ cmd: 'type', text: 'for i in $(seq 1 2000); do echo tick-$i; sleep 0.05; done\n' });
  await t.waitFor((s) => lastTick(byName(s, 'Dev')) > 3);
  await t.send({ cmd: 'action', name: 'toggle_files' });
  s = await t.waitFor((s) => s.files.includes('A.md'));
  check(s.panel === 'files' && s.files.includes('A.md'), `Files shows the whole project (${JSON.stringify(s.files)})`);
  await t.send({ cmd: 'open', path: path.join(A, 'A.md') });
  await t.waitFor((s) => s.tabs.includes('A.md'));
  await t.send({ cmd: 'editor_set', text: '# not saved yet\n' });
  await t.send({ cmd: 'action', name: 'toggle_git' });
  s = await t.waitFor((s) => s.panel === 'git' && s.git.length > 0);
  check(same(s.git, ['A.md']), `and Git its changes (${JSON.stringify(s.git)})`);
  await t.shot('3-two-tasks');

  // 5. Edit it in the list, switch away and back.
  s = await t.state();
  await t.click(s.rail[0], { dy: 34 });
  await t.click(s.rail[0], { dy: 34, count: 2 });
  s = await t.waitFor((s) => s.renaming === 'task');
  check(s.renaming === 'task', `a double-click on the title edits it (${s.renaming})`);
  await t.focus('title', { value: 'Fix the API latency' });
  await t.send({ cmd: 'key', key: 'enter' });
  await t.focus('note');
  check((await t.state()).renaming === 'taskNote', 'and the description is edited in place too');
  await t.focus('description', { value: 'Index added. Next: measure again.' });
  await t.send({ cmd: 'key', key: 'enter' });
  s = await t.waitFor((s) => s.renaming === '');
  check(s.focusMode.tasks[0].description === 'Index added. Next: measure again.' && s.projects[0].name === 'Project A', 'which leaves the project\'s name alone');
  await t.send({ cmd: 'action', name: 'next_terminal' });
  s = await t.waitFor((s) => active(s)?.name === 'Tests');
  check(active(s)?.name === 'Tests', 'the next tab is the task\'s other one');
  await t.send({ cmd: 'action', name: 'next_terminal' });
  s = await t.waitFor((s) => active(s)?.name === 'Dev');
  check(active(s)?.name === 'Dev', 'and the one after it is the first again, not Logs');
  await t.send({ cmd: 'action', name: 'next_terminal' });
  const before = lastTick(byName(await t.waitFor((s) => active(s)?.name === 'Tests'), 'Dev'));
  await t.send({ cmd: 'key', key: 'e', mods: 'cmd' });
  s = await t.waitFor((s) => s.focusMode.tasks[1].shown);
  check(same(s.tabBar, ['Docs']) && s.tabs.length === 0 && s.panel === null, `⌘E switches to the other task, with its own files and panel (${JSON.stringify([s.tabBar, s.tabs, s.panel])})`);
  s = await t.waitFor((s) => lastTick(byName(s, 'Dev')) > before + 5, 10000);
  check(lastTick(byName(s, 'Dev')) > before + 5, `the running command goes on out of sight (${before} → ${lastTick(byName(s, 'Dev'))})`);
  await t.send({ cmd: 'key', key: 'e', mods: 'cmd' });
  s = await t.waitFor((s) => s.focusMode.tasks[0].shown);
  check(same(s.tabBar, ['Dev', 'Tests']) && active(s)?.name === 'Tests', `⌘E again comes back, at the tab it was on (${active(s)?.name})`);
  check(s.focusMode.tasks[0].title === 'Fix the API latency' && s.focusMode.tasks[0].description.startsWith('Index added'), 'the edits are kept');
  check(s.activeDirty === true && s.activeText === '# not saved yet\n', 'and so is the unsaved edit');
  await t.send({ cmd: 'key', key: '2', mods: 'cmd' });
  s = await t.waitFor((s) => s.focusMode.tasks[1].shown);
  check(s.focusMode.tasks[1].shown, '⌘2 goes to the second task');
  // Quick open lists the tasks' terminals only.
  await t.send({ cmd: 'palette', op: 'open', value: 'open' });
  s = await t.waitFor((s) => s.palette);
  const listed = s.palette.items.filter((x) => x.startsWith('terminal:'));
  check(same(listed, ['terminal:Dev', 'terminal:Tests', 'terminal:Docs']), `⌘P lists the tasks' terminals (${JSON.stringify(listed)})`);
  await t.send({ cmd: 'palette', op: 'close' });

  // A restart comes back to the same task.
  await t.send({ cmd: 'key', key: '1', mods: 'cmd' });
  await t.waitFor((s) => s.focusMode.tasks[0].shown && active(s)?.name === 'Tests');
  await t.send({ cmd: 'action', name: 'save' });
  await t.quit();
  t = await launch(ud);
  s = await t.waitFor((s) => s.terminals.length === 4 && active(s));
  check(s.focusMode.on && same(titles(s), ['Fix the API latency*', 'Review documentation']) && active(s)?.name === 'Tests', `after a restart the tasks are there, at the same tab (${JSON.stringify(titles(s))}, ${active(s)?.name})`);
  check(same(s.tabBar, ['Dev', 'Tests']) && s.tabs.includes('A.md') && s.panes === 1, `with the project's files, and no pane made for another (${JSON.stringify(s.tabs)}, ${s.panes})`);

  // 6. Leave: everything is back, and the same shells.
  await t.send({ cmd: 'key', key: 'f', mods: 'alt-cmd' });
  s = await t.waitFor((s) => !s.focusMode.on);
  check(same(s.rail.map((r) => r.name), ['Project A', 'Project B']) && same(s.tabBar, ['Dev', 'Tests', 'Logs']), `leaving shows the projects and every terminal (${JSON.stringify(s.tabBar)})`);
  check(active(s)?.name === 'Tests' && Object.entries(shells).every(([n, id]) => byName(s, n)?.id === id), 'on the tab that was on screen');
  await t.shot('4-left');

  // The next session starts empty, and offers these.
  await t.focus('toggle');
  s = await t.waitFor((s) => s.focusMode.on);
  check(s.focusMode.tasks.length === 0 && s.focusMode.canBringBack === 2, `a new session is empty and offers the last tasks (${s.focusMode.canBringBack})`);
  await t.shot('5-bring-back');
  await t.focus('bring_back');
  s = await t.waitFor((s) => s.focusMode.tasks.length === 2);
  check(same(titles(s), ['Fix the API latency*', 'Review documentation']) && same(s.tabBar, ['Dev', 'Tests']), `which come back as they were (${JSON.stringify(titles(s))})`);

  // Terminals that close, new ones, and a folder that isn't open yet.
  await t.send({ cmd: 'action', name: 'new_terminal' });
  s = await t.waitFor((s) => s.terminals.length === 5 && active(s) && !['Dev', 'Tests'].includes(active(s).name));
  check(s.focusMode.tasks[0].terminals.length === 3 && s.tabBar.length === 3 && active(s).group === 'gA', `⌘T adds a terminal to the task (${JSON.stringify(s.tabBar)})`);
  await t.send({ cmd: 'action', name: 'close_terminal' });
  s = await t.waitFor((s) => s.terminals.length === 4 && active(s));
  check(active(s)?.name === 'Tests' && s.tabBar.length === 2, `closing it leaves the task's nearest, not Logs (${active(s)?.name})`);
  await t.focus('select', { index: 1 });
  await t.waitFor((s) => active(s)?.name === 'Docs');
  await t.send({ cmd: 'action', name: 'close_terminal' });
  s = await t.waitFor((s) => s.terminals.length === 3);
  check(!active(s) && s.emptyScreen === 'No terminal open in Review documentation.' && s.focusMode.tasks.length === 2, `a task whose terminal closed stays, and says so (${s.emptyScreen})`);
  await t.shot('6-no-terminal');
  await t.focus('edit', { index: 1 });
  await t.focus('new_terminal');
  s = await t.waitFor((s) => s.terminals.length === 4);
  check(s.focusMode.form?.ticked.length === 1 && !s.focusMode.form.new && !active(s), `the card opens a replacement and ticks it (${JSON.stringify(s.focusMode.form?.ticked)})`);
  await t.focus('save');
  s = await t.waitFor((s) => active(s));
  check(active(s)?.cwd === B && s.tabBar.length === 1, `which the task then shows (${active(s)?.cwd})`);

  await t.focus('add');
  await t.focus('title', { value: 'Plan the release' });
  await t.focus('open_folder', { value: C });
  s = await t.waitFor((s) => s.terminals.length === 5);
  check(s.focusMode.form.project === 'C' && s.focusMode.form.ticked.length === 1 && s.focusMode.tasks[1].shown, `Open folder adds a project with a terminal ticked, the shown task staying put (${s.focusMode.form.project})`);
  // ⌘1 doesn't act behind the card; Escape closes it.
  await t.send({ cmd: 'key', key: '1', mods: 'cmd' });
  s = await t.state();
  check(s.focusMode.tasks[1].shown && s.focusMode.form?.title === 'Plan the release', 'a shortcut doesn\'t switch tasks behind the card');
  await t.focus('save');
  s = await t.waitFor((s) => s.focusMode.tasks.length === 3);
  check(s.focusMode.tasks[2].shown && active(s)?.cwd === C, `and the task shows it (${active(s)?.cwd})`);
  await t.focus('add');
  await t.send({ cmd: 'key', key: 'escape' });
  s = await t.waitFor((s) => !s.focusMode.form);
  check(!s.focusMode.form && s.focusMode.tasks.length === 3, 'Escape closes the card');
  // A folder opened some other way (⌘N, dropped on Tern) that no task has: a task is offered for it, and the card
  // has the keyboard.
  await t.send({ cmd: 'project', op: 'new', path: D });
  s = await t.waitFor((s) => s.focusMode.form);
  check(s.focusMode.form?.project === 'D' && s.focusMode.form.ticked.length === 1 && s.focusMode.tasks[2].shown, `a project added with ⌘N is offered as a task (${s.focusMode.form?.project})`);
  await t.focus('title', { value: 'Try the tool' });
  await sleep(300);
  await t.send({ cmd: 'key', key: 'enter' });
  s = await t.waitFor((s) => s.focusMode.tasks.length === 4);
  check(s.focusMode.tasks[3]?.shown && active(s)?.cwd === D, `Enter there adds it (${JSON.stringify(titles(s))})`);
  await t.send({ cmd: 'action', name: 'close_terminal' });
  s = await t.waitFor((s) => s.terminals.length === 5);
  await t.focus('remove', { index: 3 });
  s = await t.waitFor((s) => s.focusMode.tasks.length === 3);
  check(s.focusMode.tasks[2].shown && active(s)?.cwd === C, `without it, the task shown before is back (${JSON.stringify(titles(s))})`);
  await t.focus('select', { index: 0 });
  await t.send({ cmd: 'tab', op: 'move', index: s.terminals.findIndex((x) => x.name === 'Tests'), value: 'gB' });
  s = await t.waitFor((s) => s.tabBar.length === 1);
  check(same(s.tabBar, ['Dev']) && active(s)?.name === 'Dev' && s.focusMode.tasks[0].shown, `a terminal moved to another project leaves the task (${JSON.stringify(s.tabBar)})`);
  await t.focus('remove', { index: 0 });
  s = await t.waitFor((s) => s.focusMode.tasks.length === 2);
  check(titles(s).some((x) => x.endsWith('*')) && s.terminals.length === 5, `removing a task shows another and stops nothing (${JSON.stringify(titles(s))})`);
  await t.focus('toggle');
  s = await t.waitFor((s) => !s.focusMode.on);
  check(same(s.rail.map((r) => r.name), ['Project A', 'Project B', 'C', 'D']), `and all projects are listed after (${JSON.stringify(s.rail.map((r) => r.name))})`);
  await t.quit();
}

// ---------- the other layouts, the keyboard in the card, and terminals in no group ----------
async function layouts(A, B) {
  const ud = setup('layouts', { folder: A, activeTerminalId: 'a', layout: { ...layout, railCollapsed: true },
    terminals: [{ id: 'a', cwd: A, title: 'Shell' }, { id: 'a2', cwd: A, title: 'Other' }, { id: 'b', cwd: B, group: 'gB', title: 'Docs' }],
    groups: [{ id: 'gB', name: 'B', color: 'green' }] });
  const t = await launch(ud);
  let s = await t.waitFor((s) => s.terminals.length === 3);
  // The command that adds a task turns Focus Mode on.
  await t.focus('add');
  s = await t.waitFor((s) => s.focusMode.form);
  check(s.focusMode.on && s.focusMode.form?.new, 'Add task turns Focus Mode on');
  // Tab goes from the title through the description to the projects, and Space picks one.
  await t.focus('title', { value: 'Terminals in no group' });
  for (const key of ['tab', 'tab', 'space']) { await t.send({ cmd: 'key', key, up: true }); await sleep(60); }
  s = await t.state();
  check(s.focusMode.form.description === '' && s.focusMode.form.project !== null, `Tab leaves the description, and Space picks a project (${JSON.stringify([s.focusMode.form.description, s.focusMode.form.project])})`);
  await t.focus('project', { value: 'A' });
  await t.focus('terminal', { value: 'Shell' });
  await t.focus('save');
  s = await t.waitFor((s) => s.focusMode.tasks.length === 1);
  check(s.focusMode.tasks[0].project === 'A' && same(s.tabBar, ['Shell']), `terminals in no group can be a task's too (${JSON.stringify(s.focusMode.tasks[0])})`);
  await t.focus('add');
  await t.focus('title', { value: 'Write docs' });
  await t.focus('project', { value: 'B' });
  await t.focus('save');
  s = await t.waitFor((s) => s.focusMode.tasks.length === 2);
  check(s.rail.length === 2 && s.rail[0].w < 60, `the collapsed list has a square for each task (${JSON.stringify(s.rail.map((r) => r.name))})`);
  await t.shot('7-collapsed');
  await t.click({ x: s.rail[0].x - 34, y: s.rail[0].y }, { dy: 20 });
  s = await t.waitFor((s) => s.focusMode.tasks[0].shown);
  check(s.focusMode.tasks[0].shown && same(s.tabBar, ['Shell']), 'and a click on one shows it');
  await t.send({ cmd: 'settings', op: 'projects', value: 'top' });
  s = await t.waitFor((s) => s.projectsOnTop && s.rail.length === 2 && s.rail[1].x > s.rail[0].x);
  await t.shot('8-on-top');
  await t.click({ x: s.rail[1].x - 40, y: s.rail[1].y });
  s = await t.waitFor((s) => s.focusMode.tasks[1].shown);
  check(s.focusMode.tasks[1].shown && same(s.tabBar, ['Docs']), 'on top, the tasks are in the bar and a click shows one');
  await t.focus('toggle');
  s = await t.waitFor((s) => !s.focusMode.on);
  check(s.rail.length === 2 && s.terminals.length === 3, `leaving brings the projects back there too (${JSON.stringify(s.rail.map((r) => r.name))})`);
  // Tasks are a part of Focus Mode: the shortcut says so when it is off.
  await t.send({ cmd: 'key', key: 'e', mods: 'cmd' });
  s = await t.waitFor((s) => s.notice);
  check(s.notice?.text === 'Tasks are part of Focus Mode. Turn it on first (⌥⌘F)', `⌘E with Focus Mode off says what it needs (${s.notice?.text})`);
  await t.quit();
}

// ---------- a workspace, and leaving with a task that has no terminal ----------
async function workspaces(A, B, C) {
  const file = path.join(path.dirname(A), 'Shop.code-workspace');
  fs.writeFileSync(file, JSON.stringify({ folders: [{ name: 'api', path: A }, { name: 'web', path: B }] }));
  const ud = setup('workspaces', { folder: C, activeTerminalId: 'c', layout: { ...layout, panel: 'files' },
    terminals: [{ id: 'a', cwd: A, group: 'gA', title: 'Api' }, { id: 'a2', cwd: A, group: 'gA', title: 'Api logs' }, { id: 'b', cwd: B, group: 'gB', title: 'Web' }, { id: 'c', cwd: C, group: 'gC', title: 'Other' }],
    groups: [{ id: 'gA', name: 'api', section: 's' }, { id: 'gB', name: 'web', section: 's' }, { id: 'gC', name: 'other' }], sections: [{ id: 's', name: 'Shop', file }] });
  const t = await launch(ud);
  let s = await t.waitFor((s) => s.terminals.length === 4);
  await t.focus('add');
  await t.focus('title', { value: 'Speed up checkout' });
  await t.focus('project', { value: 'api' });
  await t.focus('terminal', { value: 'Api' });
  await t.focus('save');
  s = await t.waitFor((s) => same(s.tabBar, ['Api']));
  check(same(s.tabBar, ['Api']), `in a workspace of two projects, a task shows its own terminals only (${JSON.stringify(s.tabBar)})`);
  if (s.panel !== 'files') await t.send({ cmd: 'action', name: 'toggle_files' });
  s = await t.waitFor((s) => s.files.includes('[api]') && s.files.includes('[web]'));
  check(s.files.includes('[api]') && s.files.includes('[web]'), `and Files shows the workspace's folders, as it does outside Focus Mode (${JSON.stringify(s.files)})`);
  await t.send({ cmd: 'action', name: 'close_terminal' });
  s = await t.waitFor((s) => s.terminals.length === 3);
  check(!active(s) && s.focusMode.tasks[0].terminals.length === 0, 'closing its last terminal shows none of the workspace\'s others');
  await t.focus('toggle');
  s = await t.waitFor((s) => !s.focusMode.on && active(s));
  check(active(s)?.name === 'Api logs' && same(s.tabBar, ['Api logs', 'Web']), `leaving then shows the project it was on (${active(s)?.name}, ${JSON.stringify(s.tabBar)})`);
  await t.quit();
}

try {
  // Three Terns side by side, each with its own folders.
  await Promise.all([acceptance(repo('A'), repo('B'), repo('C'), repo('D')), (async () => { fs.mkdirSync(path.join(work, 'two')); await layouts(repo('two/A'), repo('two/B')); })(),
    (async () => { fs.mkdirSync(path.join(work, 'three')); await workspaces(repo('three/A'), repo('three/B'), repo('three/C')); })()]);
} catch (e) {
  check(false, `it ran to the end (${e.stack})`);
} finally {
  children.forEach((c) => c.kill());
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed` : '\nall passed');
process.exit(failures.length ? 1 : 0);
