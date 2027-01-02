// Checks branches opened in worktrees, and a workspace's colour and menu, through the control socket (TERN_TEST=1). In a
// workspace of two repositories, one is picked in the title bar and a branch of it opened in a worktree: a folder beside
// the repository, shown as a project of its own with a terminal, while the repository stays on its branch and the
// workspace's file as it was. Opened again it is the same project, and after that is closed, the same folder. Also a
// remote branch, a worktree opened from a worktree, and git's reason when it refuses. Then the workspace's one colour,
// closing its terminals without it, the projects along the top, a restart, and a saved file from before.
// Build first: cargo build --features test-support   Usage: node tests/worktrees.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-worktrees-'));
const top = path.join(work, 'shop');
const web = path.join(top, 'frontend');
const api = path.join(top, 'backend');
const beside = path.join(top, 'backend-worktrees');
const ud = path.join(work, 'ud');
for (const d of [web, api, ud]) fs.mkdirSync(d, { recursive: true });
const git = (repo, ...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@example.com', ...args], { encoding: 'utf8' }).trim();
for (const repo of [web, api]) {
  fs.writeFileSync(path.join(repo, 'README.md'), 'hello\n');
  git(repo, 'init', '-q', '-b', 'main');
  git(repo, 'add', '.');
  git(repo, 'commit', '-q', '-m', 'start');
}
for (const b of ['feature/login', 'taken']) git(api, 'branch', b);
git(api, 'config', 'remote.origin.url', path.join(work, 'nowhere'));
git(api, 'config', 'remote.origin.fetch', '+refs/heads/*:refs/remotes/origin/*');
git(api, 'update-ref', 'refs/remotes/origin/far', 'HEAD');
// Something is where the worktree of `taken` would go.
fs.mkdirSync(path.join(beside, 'taken'), { recursive: true });
fs.writeFileSync(path.join(beside, 'taken', 'notes.txt'), 'mine\n');
const file = path.join(top, 'shop.code-workspace');
const text = JSON.stringify({ folders: [{ path: 'frontend' }, { path: 'backend' }], settings: { 'terminal.integrated.cwd': top } });
fs.writeFileSync(file, text);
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
  return { send, state, waitFor, shot, quit };
}

const active = (s) => s?.terminals.find((t) => t.active);
const rows = (s) => s.rail.map((r) => `${r.kind}:${r.name}`).join(' ');
const on = (s) => `${s.branch.repository} ${s.branch.label}`;
const projectAt = (s, name) => s.projects.findIndex((p) => p.name === name);

let t = await start();
// The branches of the workspace's backend, listed.
const list = async () => {
  await t.send({ cmd: 'project', op: 'select_section', section: 0 });
  await t.waitFor((s) => s.workspace === 'shop' && s.branch.repositories.length === 2);
  await t.send({ cmd: 'branch', op: 'pick', value: 'backend' });
  await t.waitFor((s) => on(s) === 'backend main');
  await t.send({ cmd: 'branch', op: 'open', value: true });
  return t.waitFor((s) => s.branch.open && s.branch.branches.length > 0);
};
try {
  await t.send({ cmd: 'open_urls', urls: [`file://${file}`] });
  await t.waitFor((s) => s.workspace === 'shop' && s.terminals.length === 1);
  await t.send({ cmd: 'action', name: 'toggle_git' });
  let s = await list();
  check([...s.branch.branches].sort().join(' ') === 'feature/login main* origin/far taken', `the picked repository's branches are listed (${JSON.stringify(s.branch.branches)})`);
  await t.shot('worktrees-1-branches.png');

  // A branch in a worktree, by the button its row shows under the mouse, which doesn't switch to it as the row does.
  // (The list's first row is its heading.)
  const at = 1 + s.branch.branches.indexOf('feature/login');
  const row = (await t.waitFor((s) => s.branch.rows.length > at)).branch.rows[at];
  await t.send({ cmd: 'mouse', kind: 'move', x: row.x + row.w / 2, y: row.y + row.h / 2 });
  await sleep(300);
  await t.send({ cmd: 'screenshot', path: path.join(shots, 'worktrees-1-hover.png') });
  await t.send({ cmd: 'mouse', kind: 'click', x: row.x + row.w - 22, y: row.y + row.h / 2 });
  const login = path.join(beside, 'feature-login');
  // Beside the repository, as a project, with nothing else changed.
  s = await t.waitFor((s) => active(s)?.cwd === login && s.branch.label === 'feature/login');
  check(active(s)?.cwd === login && s.terminals.length === 2, `a branch opens in a worktree beside its repository, with a terminal (${active(s)?.cwd})`);
  check(s.branch.label === 'feature/login' && s.branch.repository === null && !s.branch.open, `the title bar is on its branch (${JSON.stringify(s.branch)})`);
  check(git(api, 'branch', '--show-current') === 'main' && git(login, 'branch', '--show-current') === 'feature/login', 'the repository stays on its own branch');
  check(git(api, 'status', '--porcelain') === '', 'with no new files in it');
  await t.shot('worktrees-2-project.png');
  s = await t.state();
  check(rows(s) === 'section:shop project:feature-login' && s.workspace === null, `it is a project of its own, beside the workspace (${rows(s)})`);
  check(fs.readFileSync(file, 'utf8') === text, 'whose file is as it was');

  // Opened again, it is shown.
  s = await list();
  check(s.branch.branches.includes('feature/login+'), `the list knows which branch has a worktree (${JSON.stringify(s.branch.branches)})`);
  await t.send({ cmd: 'branch', op: 'worktree', value: 'feature/login' });
  s = await t.waitFor((s) => active(s)?.cwd === login);
  check(active(s)?.cwd === login && s.terminals.length === 2 && s.projects.filter((p) => p.name === 'feature-login').length === 1, `opening it again shows it (${s.terminals.length} terminals)`);
  // And after its project was closed, the folder is opened again.
  await t.send({ cmd: 'project', op: 'close', index: projectAt(s, 'feature-login') });
  if ((await t.send({ cmd: 'state' })).prompt) await t.send({ cmd: 'prompt', answer: 'Close' });
  await t.waitFor((s) => projectAt(s, 'feature-login') < 0);
  await list();
  await t.send({ cmd: 'branch', op: 'worktree', value: 'feature/login' });
  s = await t.waitFor((s) => active(s)?.cwd === login && s.branch.label === 'feature/login');
  check(active(s)?.cwd === login && git(api, 'worktree', 'list').split('\n').length === 2, 'and after its project was closed, opens the same folder');

  // From the worktree, a remote branch: also beside the repository, with a local branch that tracks it.
  await t.send({ cmd: 'branch', op: 'open', value: true });
  await t.waitFor((s) => s.branch.branches.length > 0);
  await t.send({ cmd: 'branch', op: 'worktree', value: 'origin/far' });
  s = await t.waitFor((s) => active(s)?.cwd === path.join(beside, 'far') && s.branch.label === 'far');
  check(active(s)?.cwd === path.join(beside, 'far') && git(path.join(beside, 'far'), 'rev-parse', '--abbrev-ref', 'far@{upstream}') === 'origin/far', `a remote branch gets a local one that tracks it (${active(s)?.cwd})`);

  // Where git refuses, it says why, and nothing is opened or overwritten.
  await list();
  await t.send({ cmd: 'branch', op: 'worktree', value: 'taken' });
  s = await t.waitFor((s) => s.branch.error);
  check(/already exists/.test(s.branch.error ?? '') && s.branch.open && projectAt(s, 'taken') < 0, `git's reason is shown when it refuses (${s.branch.error})`);
  check(fs.readFileSync(path.join(beside, 'taken', 'notes.txt'), 'utf8') === 'mine\n', 'and what is there stays');
  await t.shot('worktrees-3-refused.png');
  await t.send({ cmd: 'branch', op: 'open', value: false });

  // One colour for the workspace, which the window takes as a project's.
  s = await t.state();
  const used = [s.sections[0].color, ...s.groups.filter((g) => g.color).map((g) => g.color)];
  check(used[0] && new Set(used).size === used.length, `the workspace has a colour of its own (${used})`);
  await t.send({ cmd: 'project', op: 'color_workspace', section: 0, value: 'pink' });
  s = await t.waitFor((s) => s.sections[0].color === 'pink');
  await t.shot('worktrees-4-colour.png');
  s = await t.state();
  const hues = new Set(s.projects.filter((p) => p.section === 'shop').map((p) => p.hue));
  check(hues.size === 1 && hues.has(s.accent), `picking another changes it for every folder and the window (${[...hues]}, ${s.accent})`);

  // Its terminals close without it.
  await t.send({ cmd: 'project', op: 'close_workspace_terminals', section: 0 });
  const asked = (await t.send({ cmd: 'state' })).prompt;
  check(asked?.message === 'Close the terminal in shop?', `closing its terminals asks first (${JSON.stringify(asked)})`);
  await t.send({ cmd: 'prompt', answer: 'Close' });
  s = await t.waitFor((s) => s.emptyScreen !== null);
  check(s.emptyScreen === 'No terminal open in shop.' && s.sections.length === 1, `and it stays in the list (${s.emptyScreen})`);
  // With none, a repository can still be picked.
  await t.send({ cmd: 'branch', op: 'pick', value: 'backend' });
  s = await t.waitFor((s) => on(s) === 'backend main');
  await t.send({ cmd: 'branch', op: 'pick', value: 'frontend' });
  s = await t.waitFor((s) => on(s) === 'frontend main');
  check(on(s) === 'frontend main', `a repository is picked with no terminal too (${on(s)})`);

  // Along the top it is one item too.
  await t.send({ cmd: 'settings', op: 'projects', value: 'top' });
  s = await t.waitFor((s) => s.projectsOnTop && s.rail.length === 3);
  await t.shot('worktrees-5-top.png');
  s = await t.state();
  check(s.projectsOnTop && rows(s) === 'section:shop project:feature-login project:far', `in the bar along the top it is one item (${s.projectsOnTop}, ${rows(s)})`);
  await t.quit();

  // Back after a restart, in its colour.
  t = await start();
  s = await t.waitFor((s) => s.sections.length === 1);
  check(s.sections[0].color === 'pink', `a restart keeps its colour (${s.sections[0].color})`);
  await t.quit();

  // Saved by a Tern that had a colour for each folder: the workspace takes the first's.
  const saved = path.join(ud, 'state.json');
  const old = JSON.parse(fs.readFileSync(saved, 'utf8'));
  for (const w of old.workspaces) {
    delete w.sections[0].color;
    w.groups.filter((g) => g.section).forEach((g, i) => { g.color = ['green', 'violet'][i]; });
  }
  fs.writeFileSync(saved, JSON.stringify(old));
  t = await start();
  s = await t.waitFor((s) => s.sections.length === 1);
  check(s.sections[0].color === 'green' && s.groups.every((g) => s.projects.find((p) => p.group === g.id)?.section !== 'shop' || g.color === null), `an older file's first folder gives it its colour (${s.sections[0].color})`);
} catch (e) {
  check(false, `no error: ${e.stack}`);
} finally {
  await t.quit();
  await cleanUp(work);
}
console.log(failures.length ? `${failures.length} failed` : 'all passed');
process.exit(failures.length ? 1 : 0);
