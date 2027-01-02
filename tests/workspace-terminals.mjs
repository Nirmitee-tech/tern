// Checks where a workspace's terminals start, through the control socket (TERN_TEST=1). A .code-workspace file whose
// settings name a folder (terminal.integrated.cwd) opens every new terminal there, also when that is the folder the file
// is in and none of the workspace's own: such a terminal is the workspace's, so the list, Files and Git still show only
// the folders in the file. The branch button follows the folder a terminal has gone into, or the repository picked beside it.
// A file that says nothing asks, with a list of its folders. Also: a split starts where the terminal beside it did when
// the file says so, a folder's own New terminal, quick open in every folder, a task in Focus Mode, the settings changing,
// closing the last terminal, and a restart.
// Build first: cargo build --features test-support   Usage: node tests/workspace-terminals.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-ws-terminals-'));
// Two repositories in a folder that is not one, with another folder the workspace doesn't list.
const top = path.join(work, 'Shop');
const web = path.join(top, 'ShopFrontend');
const api = path.join(top, 'ShopBackend');
const ud = path.join(work, 'ud');
for (const d of [path.join(web, 'src'), path.join(api, 'src'), path.join(top, 'scratch'), ud]) fs.mkdirSync(d, { recursive: true });
fs.writeFileSync(path.join(top, 'scratch', 'unlisted.txt'), 'x\n');
const git = (repo, ...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@example.com', ...args], { encoding: 'utf8' }).trim();
for (const [repo, branch] of [[web, 'main'], [api, 'develop']]) {
  fs.writeFileSync(path.join(repo, 'src', 'index.ts'), 'export {}\n');
  git(repo, 'init', '-q', '-b', branch);
  git(repo, 'add', '.');
  git(repo, 'commit', '-q', '-m', 'start');
}
fs.writeFileSync(path.join(api, 'src', 'new.ts'), 'export {}\n');
const file = path.join(top, 'Shop.code-workspace');
const write = (settings, backend = 'Backend') => fs.writeFileSync(file, `{\n  "folders": [\n    { "name": "Frontend", "path": "ShopFrontend", },\n    { "name": "${backend}", "path": "ShopBackend", },\n  ],\n  "settings": ${JSON.stringify({ ...settings, 'peacock.color': '#215732' })},\n}\n`);
write({ 'terminal.integrated.cwd': top, 'terminal.integrated.splitCwd': 'initial' });
fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ checkForUpdates: false }));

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
      return (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); });
    } catch {}
  }
  throw new Error('no control socket');
}

async function start() {
  const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
  const send = await connect();
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 8000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (s && pred(s)) return s;
      await sleep(80);
    }
    return s;
  };
  const action = (name) => send({ cmd: 'action', name });
  // The folder a new terminal is asked for, at this row. (An op on the palette draws it, behind other windows too.)
  const asked = async (row) => {
    await waitFor((s) => s.palette?.mode === 'folder');
    await send({ cmd: 'palette', op: 'focus' });
    return waitFor((s) => s.palette?.selected === row);
  };
  const shot = async (name) => {
    await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
    await sleep(300);
    await send({ cmd: 'screenshot', path: path.join(shots, name) });
  };
  const quit = async () => {
    await sleep(1000); // saved a moment after a change
    const gone = child.exitCode !== null || new Promise((r) => child.once('exit', r));
    await send({ cmd: 'quit' });
    await Promise.race([gone, sleep(5000)]);
    child.kill();
    fs.rmSync(path.join(ud, 'tern.sock'), { force: true });
  };
  return { send, state, waitFor, action, asked, shot, quit };
}

const active = (s) => s?.terminals.find((t) => t.active);
const cwds = (s) => s.terminals.map((t) => path.relative(work, t.cwd)).join(' ');
// The rows of the list, as drawn.
const rows = (s) => s.rail.map((r) => `${r.kind}:${r.name}`).join(' ');
const roots = (s) => s.files.filter((f) => f.startsWith('[')).join(' ');
const own = (s) => s.sections[0].id;
// The title bar: the repository it is on, and the branch.
const on = (s) => `${s.branch.repository} ${s.branch.label}`;
const projectAt = (s, name) => s.projects.findIndex((p) => p.name === name);

let t = await start();
try {
  // Opened, its first terminal is where the file says, with nothing asked.
  await t.send({ cmd: 'open_urls', urls: [`file://${file}`] });
  let s = await t.waitFor((s) => s.workspace === 'Shop' && s.terminals.length === 1);
  check(active(s)?.cwd === top && !s.palette, `the first terminal starts in terminal.integrated.cwd (${s && cwds(s)}, ${JSON.stringify(s?.palette)})`);
  check(active(s)?.group === own(s), 'it is the workspace\'s own, in none of its folders');
  await t.action('toggle_files');
  s = await t.waitFor((s) => roots(s) === '[Frontend] [Backend]');
  check(roots(s) === '[Frontend] [Backend]', `Files shows the folders in the file by their names, not the terminal's (${roots(s)})`);
  await t.shot('ws-terminals-1-files.png');
  s = await t.state();
  check(rows(s) === 'section:Shop', `and the list has the workspace, without them (${rows(s)})`);
  await t.action('toggle_git');
  s = await t.waitFor((s) => s.gitCount === 1 && s.repos.repos.every((r) => r.head));
  check(JSON.stringify(s.repos.repos.map((r) => [r.name, r.head, r.count])) === '[["Frontend","main",0],["Backend","develop",1]]', `Git shows a block for each (${JSON.stringify(s.repos.repos.map((r) => [r.name, r.head, r.count]))})`);
  check(on(s) === 'Frontend main', `the title bar is on the first folder (${on(s)})`);
  check(JSON.stringify(s.branch.repositories) === '["Frontend main","Backend develop"]', `with each repository and its branch to pick from (${JSON.stringify(s.branch.repositories)})`);
  await t.shot('ws-terminals-2-git.png');

  // Picked there, a repository with no terminal gets the branch button, and the terminal stays as it is.
  await t.send({ cmd: 'branch', op: 'pick' });
  s = await t.waitFor((s) => s.branch.picking);
  check(s.branch.picking, 'the repository button opens its list');
  await t.shot('ws-terminals-2-repository.png');
  await t.send({ cmd: 'branch', op: 'pick', value: 'Backend' });
  s = await t.waitFor((s) => on(s) === 'Backend develop');
  check(on(s) === 'Backend develop' && !s.branch.picking && active(s)?.cwd === top && s.terminals.length === 1, `a picked repository has the branch button (${on(s)}, ${cwds(s)})`);
  await t.send({ cmd: 'branch', op: 'open', value: true });
  s = await t.waitFor((s) => s.branch.branches.length > 0);
  check(JSON.stringify(s.branch.branches) === '["develop*"]', `which lists its branches (${JSON.stringify(s.branch.branches)})`);
  await t.send({ cmd: 'branch', op: 'open', value: false });

  // ⌘T goes there again, wherever the shown terminal is now; and the branch button follows that terminal.
  await t.send({ cmd: 'type', text: `cd ${path.join(web, 'src')}\r` });
  s = await t.waitFor((s) => active(s)?.cwd === path.join(web, 'src') && on(s) === 'Frontend main', 12000);
  check(on(s) === 'Frontend main', `the branch button follows a terminal into a folder (${active(s)?.cwd}, ${on(s)})`);
  check(roots(s) === '' || roots(s) === '[Frontend] [Backend]', 'and the folders shown stay');
  // Another repository than the terminal is in: it stays picked while that terminal is on screen, also after a command.
  await t.send({ cmd: 'branch', op: 'pick', value: 'Backend' });
  await t.waitFor((s) => on(s) === 'Backend develop');
  await t.send({ cmd: 'type', text: 'echo still-here\r' });
  await t.waitFor((s) => /^still-here/m.test(active(s)?.screen ?? ''));
  await sleep(700);
  s = await t.state();
  check(on(s) === 'Backend develop' && active(s)?.cwd === path.join(web, 'src'), `a repository picked over the terminal's own stays picked (${on(s)})`);
  const inWeb = active(s).id;
  await t.action('split');
  s = await t.waitFor((s) => s.terminals.length === 2);
  check(active(s)?.cwd === top && s.tabBar.length === 1, `a split starts where the terminal beside it did (${cwds(s)}, ${JSON.stringify(s.tabBar)})`);
  check(on(s) === 'Backend develop', `and, in no folder, leaves the picked one (${on(s)})`);
  await t.action(`select_terminal:${s.terminals.findIndex((x) => x.id === inWeb)}`);
  s = await t.waitFor((s) => on(s) === 'Frontend main');
  check(on(s) === 'Frontend main', `a terminal in another repository ends the pick, also the one it was picked over (${on(s)})`);
  await t.action('new_terminal');
  s = await t.waitFor((s) => s.terminals.length === 3);
  check(active(s)?.cwd === top && !s.palette && s.tabBar.length === 2, `a new terminal starts in the same place (${cwds(s)})`);

  // A folder's own New terminal is in that folder.
  await t.send({ cmd: 'project', op: 'new_terminal', index: projectAt(s, 'Backend') });
  s = await t.waitFor((s) => s.terminals.length === 4 && active(s)?.branch);
  check(active(s)?.cwd === api && s.projects[projectAt(s, 'Backend')].count === 1, `a folder's New terminal starts in it (${cwds(s)})`);
  await t.action('new_terminal');
  s = await t.waitFor((s) => s.terminals.length === 5);
  check(active(s)?.cwd === top, `and the next one is where the file says again (${cwds(s)})`);

  // Quick open finds files of both folders, and only theirs.
  await t.send({ cmd: 'palette', op: 'open', value: 'open' });
  await t.waitFor((s) => s.palette?.files === 3);
  await t.send({ cmd: 'palette', op: 'query', value: 'index' });
  s = await t.waitFor((s) => s.palette?.items.length === 2);
  check(s.palette?.files === 3 && JSON.stringify(s.palette.items) === '["Backend/src/index.ts","Frontend/src/index.ts"]', `quick open lists every folder's files under its name (${JSON.stringify(s.palette)})`);
  await t.send({ cmd: 'key', key: 'enter' });
  s = await t.waitFor((s) => s.tabs.length === 1);
  const saved = () => JSON.parse(fs.readFileSync(path.join(ud, 'state.json'), 'utf8')).workspaces[0];
  const savedAs = async (pred) => {
    for (let i = 0; i < 40; i++) {
      try { if (pred(saved())) break; } catch {}
      await sleep(100);
    }
    return saved();
  };
  const open = (w) => w.projects?.[`section:${own(s)}`]?.activeFile;
  let w = await savedAs(open);
  check(JSON.stringify(s.tabs) === '["index.ts"]' && open(w) === path.join(api, 'src', 'index.ts'), `and opens the one picked (${open(w)})`);

  // Renamed in the file, a folder is called that in the panels and the title bar. The file, saved here, says nothing
  // about terminals any more either: the next one asks.
  write({}, 'api');
  const text = fs.readFileSync(file, 'utf8');
  await t.send({ cmd: 'explorer', op: 'open_file', path: file });
  await t.waitFor((s) => s.tabs.includes('Shop.code-workspace'));
  await t.send({ cmd: 'editor_set', text: `${text}\n` });
  await t.action('save');
  w = await savedAs((w) => !w.sections[0].terminals);
  check(!w.sections[0].terminals, `the workspace follows its file's settings (${JSON.stringify(w.sections[0])})`);
  s = await t.waitFor((s) => s.repos.repos[1]?.name === 'api' && s.branch.repositories[1] === 'api develop');
  check(s.repos.repos[1]?.name === 'api' && s.branch.repositories[1] === 'api develop' && projectAt(s, 'api') >= 0, `a folder renamed in the file is renamed in Git and the title bar (${s.repos.repos.map((r) => r.name)}, ${JSON.stringify(s.branch.repositories)})`);
  await t.action('new_terminal');
  s = await t.asked(1);
  check(JSON.stringify(s.palette?.items) === '["Frontend","api"]' && s.terminals.length === 5, `with no folder in the file, a new terminal asks (${JSON.stringify(s.palette)})`);
  check(s.palette?.selected === 1, `the folder last used is the one Enter picks (${s.palette?.selected})`);
  await t.shot('ws-terminals-3-pick.png');
  await t.send({ cmd: 'key', key: 'escape' });
  s = await t.waitFor((s) => !s.palette);
  check(!s.palette && s.terminals.length === 5, 'Escape opens none');
  await t.action('new_terminal');
  await t.asked(1);
  await t.send({ cmd: 'key', key: 'up' });
  await t.asked(0);
  await t.send({ cmd: 'key', key: 'enter' });
  s = await t.waitFor((s) => s.terminals.length === 6 && active(s)?.branch && !s.palette);
  check(active(s)?.cwd === web && s.projects[projectAt(s, 'Frontend')].count === 1, `the terminal starts in the folder picked (${cwds(s)})`);

  // A task in Focus Mode is in one project, which may be the workspace's own terminals: nothing to ask there.
  await t.send({ cmd: 'focus', op: 'toggle' });
  await t.send({ cmd: 'focus', op: 'add' });
  await t.send({ cmd: 'focus', op: 'title', value: 'Ship it' });
  await t.send({ cmd: 'focus', op: 'project', value: 'Shop' });
  await t.waitFor((s) => s.focusMode.form?.project === 'Shop');
  await t.send({ cmd: 'focus', op: 'new_terminal' });
  s = await t.waitFor((s) => s.terminals.length === 7 && s.focusMode.form?.ticked.length === 1);
  await t.send({ cmd: 'focus', op: 'save' });
  s = await t.waitFor((s) => s.focusMode.tasks.length === 1 && active(s));
  await t.action('new_terminal');
  s = await t.waitFor((s) => s.terminals.length === 8 && s.tabBar.length === 2);
  check(!s.palette && s.terminals.filter((x) => x.group === own(s)).length === 6 && s.workspace === 'Shop', `a task on the workspace's own terminals opens more of them (${cwds(s)}, ${JSON.stringify(s.tabBar)})`);
  await t.send({ cmd: 'focus', op: 'remove', index: 0 });
  await t.send({ cmd: 'focus', op: 'toggle' });
  s = await t.waitFor((s) => !s.focusMode.on && active(s));
  for (let n = 8; n > 6; n--) {
    const i = s.terminals.findIndex((x) => x.group === own(s));
    await t.action(`select_terminal:${i}`);
    await t.action('close_terminal');
    s = await t.waitFor((s) => s.terminals.length === n - 1);
  }

  await t.quit();

  // Back after a restart: every terminal in its place, and still no row for the workspace's own.
  write({ 'terminal.integrated.cwd': '${workspaceFolder:api}/src' }, 'api');
  t = await start();
  s = await t.waitFor((s) => s.terminals.length === 6);
  await sleep(500);
  s = await t.state();
  check(s.terminals.length === 6 && s.terminals.filter((x) => x.group === own(s)).length === 4 && s.workspace === 'Shop', `a restart brings them back (${cwds(s)})`);
  await t.shot('ws-terminals-4-restart.png');
  check(rows(await t.state()) === 'section:Shop', `with the same list (${rows(await t.state())})`);
  // A folder inside one of the workspace's: the terminal is that folder's.
  await savedAs((w) => w.sections[0].terminals?.folder);
  await t.action('new_terminal');
  s = await t.waitFor((s) => s.terminals.length === 7);
  check(active(s)?.cwd === path.join(api, 'src') && s.projects[projectAt(s, 'api')].count === 2, `one that starts inside a folder is that folder's (${cwds(s)}, ${JSON.stringify(s.projects)})`);

  // Every terminal of its own closed: the workspace stays, with its folders.
  for (let n = 7; n > 0; n--) {
    await t.action('close_terminal');
    await t.waitFor((s) => s.terminals.length === n - 1);
  }
  s = await t.waitFor((s) => s.emptyScreen !== null);
  check(s.emptyScreen === 'No terminal open in Shop.' && s.projects.map((p) => p.name).join(' ') === 'Frontend api', `with no terminal left the workspace keeps its folders (${s.emptyScreen}, ${JSON.stringify(s.projects.map((p) => p.name))})`);

  // Opened again, with a terminal of its own; closing the workspace asks, and closes that too.
  write({ 'terminal.integrated.cwd': top }, 'api');
  await t.send({ cmd: 'project', op: 'open_workspace', path: file });
  await savedAs((w) => w.sections[0].terminals?.folder === top);
  s = await t.state();
  if (!s.terminals.length) await t.action('new_terminal');
  s = await t.waitFor((s) => active(s)?.group === own(s));
  check(active(s)?.cwd === top && s.sections.length === 1, `opened again it is the same workspace, its terminal at the root (${cwds(s)}, ${s.sections.length})`);
  await t.send({ cmd: 'project', op: 'close_workspace', section: 0 });
  const { prompt } = await t.send({ cmd: 'state' });
  await t.send({ cmd: 'prompt', answer: 'Close' });
  s = await t.waitFor((s) => s.sections.length === 0);
  check(!!prompt && s.sections.length === 0 && s.projects.length === 0 && s.terminals.length === 0, `closing the workspace asks, and closes its own terminal (${JSON.stringify(prompt?.message)}; ${rows(s)}, ${cwds(s)})`);
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  await t.quit().catch(() => {});
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
