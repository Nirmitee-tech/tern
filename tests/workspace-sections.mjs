// Checks workspaces (VS Code workspace files) filed under sections, through the control socket (TERN_TEST=1), with
// real mouse drags: one dragged into a section, around inside it and out again, projects and other workspaces dropped
// beside it there, a section that holds only a workspace, folding (with the dots of its terminals on the section), and
// the same in the bar on top. Then what its menu does, a restart, a folder that leaves the workspace's file, closing it, and removing the section.
// Build first: cargo build --features test-support   Usage: node tests/workspace-sections.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { spawn } from 'node:child_process';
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-wssec-'));
const ud = path.join(work, 'ud');
// A shell with no start-up files of yours.
const zdot = path.join(work, 'zdot');
fs.mkdirSync(zdot);
const dir = (name) => path.join(work, name);
for (const d of ['api', 'blog', 'loose', 'frontend', 'backend', 'lib', 'ud']) fs.mkdirSync(dir(d));
const appFile = dir('app.code-workspace');
const writeApp = (...folders) => fs.writeFileSync(appFile, JSON.stringify({ folders: folders.map((f) => ({ path: f })) }));
writeApp('frontend', 'backend');
fs.writeFileSync(dir('lib.code-workspace'), JSON.stringify({ folders: [{ path: 'lib' }] }));

// A section with a project in it, two workspaces and a project in none.
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
const terms = [
  { id: 'a1', cwd: dir('api'), group: 'ga' },
  { id: 'f1', cwd: dir('frontend'), group: 'gf' },
  { id: 'k1', cwd: dir('backend'), group: 'gk' },
  { id: 'b1', cwd: dir('blog'), group: 'gb' },
];
const groups = [
  { id: 'ga', name: 'api', color: 'blue', folder: dir('api'), section: 's1' },
  { id: 'gf', name: 'frontend', folder: dir('frontend'), section: 'sa' },
  { id: 'gk', name: 'backend', folder: dir('backend'), section: 'sa' },
  { id: 'gb', name: 'blog', color: 'violet', folder: dir('blog') },
  { id: 'gl', name: 'lib', folder: dir('lib'), section: 'sl' },
];
const sections = [
  { id: 's1', name: 'Work' },
  { id: 'sa', name: 'app', color: 'green', file: appFile },
  { id: 'sl', name: 'lib', color: 'orange', file: dir('lib.code-workspace') },
];
const stateFile = path.join(ud, 'state.json');
fs.writeFileSync(stateFile, JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'nested', folder: dir('api'), terminals: terms, groups, sections, activeTerminalId: 'a1', openFiles: [], layout }] }));
fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ terminalList: { showFolder: false, showBranch: false, showProgram: false } }));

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

let child;
let conn;
const start = async () => {
  child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: '/bin/zsh', ZDOTDIR: zdot }, stdio: 'ignore' });
  conn = await connect();
};
const send = (o) => conn.send(o);
const state = async () => (await send({ cmd: 'state' })).workspaces[0];
// A pointer move draws the window first, so the rows' places are those on screen now.
const drawn = async () => {
  await send({ cmd: 'mouse', kind: 'move', x: 600, y: 400 });
  return state();
};
const waitFor = async (pred) => {
  for (let i = 0; i < 60; i++) {
    const s = await state();
    if (pred(s)) break;
    await sleep(100);
  }
  return drawn();
};
const shot = async (name) => {
  await sleep(300);
  await send({ cmd: 'screenshot', path: path.join(shots, name) });
};
// The rows on screen as text: a section as "[name: what it holds]".
const list = (s) => {
  const out = [];
  for (const row of s.rail) {
    const section = row.kind === 'section' && s.sections.find((x) => x.name === row.name);
    if (section && !section.file) {
      out.push({ name: row.name, held: [] });
      continue;
    }
    const under = section ? section.section : s.projects.find((p) => p.name === row.name)?.section;
    const last = out[out.length - 1];
    if (under && last?.name === under && last.held) last.held.push(row.name);
    else out.push({ name: under ? `${row.name}@${under}` : row.name });
  }
  return out.map((b) => (b.held ? `[${b.name}: ${b.held.join(' ')}]` : b.name)).join(' ');
};
const rect = (s, name) => s.rail.find((r) => r.name === name);
const folders = (s, name) => s.projects.filter((p) => p.section === name).map((p) => p.name).join(' ');
const place = (s, name) => s.sections.findIndex((x) => x.name === name);
// Drag one row to just before, just after or onto another, or past the end of the list, and give what is listed then.
const drag = async (from, to, where, { across = false, hold = false } = {}) => {
  const s = await drawn();
  const at = (r, f) => (across ? { x: r.x + r.w * f, y: r.y + r.h / 2 } : { x: r.x + 40, y: r.y + r.h * f });
  const a = at(rect(s, from), 0.5);
  const last = s.rail[s.rail.length - 1];
  const past = across ? { x: last.x + last.w + 30, y: last.y + last.h / 2 } : { x: last.x + 40, y: last.y + last.h + 30 };
  const b = where === 'end' ? past : at(rect(s, to), { before: 0.2, after: 0.8, into: 0.5 }[where]);
  await send({ cmd: 'mouse', kind: 'drag', x: a.x, y: a.y, to_x: b.x, to_y: b.y, hold });
  return hold ? { s: await state(), drop: b } : drawn();
};
const project = (op, more) => send({ cmd: 'project', op, ...more });
// A section just made is named in its row; Enter keeps "New section".
const nameSection = async () => {
  await waitFor((s) => s.renaming === 'section');
  await send({ cmd: 'key', key: 'enter' });
  return waitFor((s) => s.renaming === '');
};

try {
  await start();
  let s = await waitFor((s) => s.rail.length === 5);
  check(list(s) === '[Work: api] app blog lib', `the list as saved (${list(s)})`);

  // Into a section by its header.
  const held = await drag('app', 'Work', 'into', { hold: true });
  await shot('wssec-1-into.png');
  check(list(held.s) === '[Work: api] app blog lib', 'nothing moves until the workspace is let go');
  await send({ cmd: 'mouse', kind: 'release', ...held.drop });
  s = await drawn();
  check(list(s) === '[Work: api app] blog lib', `a workspace dropped on a section goes into it (${list(s)})`);
  check(folders(s, 'app') === 'frontend backend' && folders(s, 'Work') === 'api', `with its folders still its own (${folders(s, 'app')}, ${folders(s, 'Work')})`);
  check(s.terminals.map((t) => t.id).join(' ') === 'a1 f1 k1 b1' && s.terminals.find((t) => t.active)?.id === 'a1', 'and its terminals with it, the one shown still shown');
  check(rect(s, 'app').x === rect(s, 'api').x && rect(s, 'app').w === rect(s, 'api').w, 'its row is in line with the projects there');
  await shot('wssec-2-inside.png');

  // Around inside it, and things dropped beside it there.
  s = await drag('app', 'api', 'before');
  check(list(s) === '[Work: app api] blog lib', `it is dragged before a project in the section (${list(s)})`);
  s = await drag('blog', 'app', 'after');
  check(list(s) === '[Work: app blog api] lib', `a project dropped beside it joins the section, not the workspace (${list(s)})`);
  s = await drag('lib', 'app', 'before');
  check(list(s) === '[Work: lib app blog api]', `and so does another workspace, one with no terminal (${list(s)})`);

  // Out again: past the end, and beside a project in no section.
  s = await drag('app', null, 'end');
  check(list(s) === '[Work: lib blog api] app', `dropped past the end of the list it is in no section (${list(s)})`);
  s = await drag('blog', 'app', 'before');
  check(list(s) === '[Work: lib api] blog app', `a project dropped beside a workspace in no section leaves its own (${list(s)})`);
  s = await drag('lib', 'blog', 'before');
  check(list(s) === '[Work: api] lib blog app', `as a workspace does beside a project in none (${list(s)})`);

  // A section goes beside a workspace in no section, and never into another section.
  s = await drag('Work', 'lib', 'after');
  check(list(s) === 'lib [Work: api] blog app', `a section is dragged after a workspace (${list(s)})`);
  await project('workspace_to_new_section', { section: place(s, 'app') });
  s = await nameSection();
  check(list(s) === 'lib [Work: api] blog [New section: app]', `"New section…" in a workspace's menu files it under one, which it is enough to keep (${list(s)})`);
  s = await drag('Work', 'app', 'before');
  check(list(s) === 'lib [Work: api] blog [New section: app]', `a section isn't dropped beside what another holds (${list(s)})`);
  s = await drag('New section', 'lib', 'before');
  check(list(s) === '[New section: app] lib [Work: api] blog', `a section with only a workspace is dragged with it (${list(s)})`);

  // Its menu: to another section, which leaves the first with nothing in it, and out.
  const app = rect(s, 'app');
  await send({ cmd: 'mouse', x: app.x + 40, y: app.y + app.h / 2, button: 'right' });
  await shot('wssec-3-menu.png');
  await send({ cmd: 'key', key: 'escape' });
  await project('workspace_to_section', { section: place(s, 'app'), value: place(s, 'Work') });
  s = await drawn();
  check(list(s) === 'lib [Work: api app] blog', `"Move to section" puts it at the section's end, and an empty section goes (${list(s)})`);
  await project('workspace_to_section', { section: place(s, 'app'), value: null });
  s = await drawn();
  check(list(s) === 'lib [Work: api] app blog', `"Remove from section" puts it just after the section (${list(s)})`);
  s = await drag('app', 'Work', 'into');
  // From above a section, which stays where it is.
  await drag('blog', 'lib', 'before');
  s = await drag('blog', 'Work', 'into');
  check(list(s) === 'lib [Work: api app blog]', `a project from further up goes into the section, which stays in its place (${list(s)})`);
  s = await drag('blog', null, 'end');

  // Folded away with the rest, and still shown by its keys' place in the list.
  const header = rect(s, 'Work');
  await send({ cmd: 'mouse', x: header.x + 60, y: header.y + header.h / 2 });
  s = await drawn();
  check(s.sections[place(s, 'Work')].collapsed && s.rail.map((r) => r.name).join() === 'lib,Work,blog', `a click on the section hides it too (${s.rail.map((r) => r.name)})`);
  await project('select_section', { section: place(s, 'app') });
  s = await waitFor((s) => s.workspace === 'app');
  check(s.workspace === 'app' && s.tabBar.length === 2, `it opens as it did, with every folder's terminal as a tab (${s.workspace}, ${JSON.stringify(s.tabBar)})`);
  // What an agent in one of its folders says shows on the folded section, as its own row isn't there to.
  await send({ cmd: 'type', text: `sh -c "printf '\\033]7501;state=working:app=claude-code\\007'; sleep 60"\n` });
  s = await waitFor((s) => s.sections[place(s, 'Work')].dots === '1 Working');
  check(s.sections[place(s, 'Work')].dots === '1 Working' && s.sections[place(s, 'lib')].dots === '', `the section's dots count its terminals (${JSON.stringify(s.sections.map((x) => [x.name, x.dots]))})`);
  await shot('wssec-4-folded.png');
  await project('toggle_section', { section: place(s, 'Work') });

  // Saved, and back after a restart.
  await sleep(1200);
  const saved = JSON.parse(fs.readFileSync(stateFile, 'utf8')).workspaces[0];
  check(saved.sections.find((x) => x.name === 'app')?.section === 's1' && !('section' in saved.sections.find((x) => x.name === 'lib')), `the section it is in is saved (${JSON.stringify(saved.sections.map((x) => [x.name, x.section]))})`);
  await send({ cmd: 'quit' });
  conn.close();
  await new Promise((r) => (child.exitCode === null ? child.once('exit', r) : r()));
  await start();
  s = await waitFor((s) => s.rail.length === 5 && s.workspace === 'app');
  check(list(s) === 'lib [Work: api app] blog' && s.workspace === 'app', `a restart brings it back where it was (${list(s)}, ${s.workspace})`);

  // A folder that leaves its file keeps its terminal as a project beside it, and joins it again when it is back.
  writeApp('frontend');
  await project('open_workspace', { path: appFile });
  s = await waitFor((s) => folders(s, 'app') === 'frontend');
  check(list(s) === 'lib [Work: api app backend] blog', `a folder its file no longer lists stays in the section (${list(s)})`);
  writeApp('frontend', 'backend');
  await project('open_workspace', { path: appFile });
  s = await waitFor((s) => folders(s, 'app') === 'frontend backend');
  check(list(s) === 'lib [Work: api app] blog', `and is the workspace's again once it does (${list(s)})`);

  // The bar on top holds the same and drags the same way.
  await send({ cmd: 'settings', op: 'projects', value: 'top' });
  s = await waitFor((s) => s.projectsOnTop && s.rail.length === 5);
  check(list(s) === 'lib [Work: api app] blog' && s.rail.every((r) => Math.abs(r.y - s.rail[0].y) < 1), `on top, it comes after its section's name (${list(s)})`);
  await shot('wssec-5-top.png');
  s = await drag('app', 'blog', 'after', { across: true });
  check(list(s) === 'lib [Work: api] blog app', `on top, it is dragged out (${list(s)})`);
  s = await drag('app', 'Work', 'into', { across: true });
  check(list(s) === 'lib [Work: api app] blog', `and in (${list(s)})`);
  await send({ cmd: 'settings', op: 'projects', value: 'left' });
  s = await waitFor((s) => !s.projectsOnTop);

  // Removing the section leaves it where it is; closing the last thing in a section takes the section too.
  await project('remove_section', { section: place(s, 'Work') });
  s = await drawn();
  check(list(s) === 'lib api app blog', `removing a section keeps its workspace (${list(s)})`);
  await project('workspace_to_new_section', { section: place(s, 'lib') });
  s = await nameSection();
  check(list(s) === '[New section: lib] api app blog', `a workspace with no terminal is filed too (${list(s)})`);
  await project('close_workspace', { section: place(s, 'lib') });
  s = await waitFor((s) => s.sections.length === 1);
  check(list(s) === 'api app blog' && s.sections.length === 1, `its section goes when it is closed (${list(s)}, ${s.sections.map((x) => x.name)})`);

  await send({ cmd: 'quit' });
  conn.close();

  // Terminals in no group become a project as they are filed under a new section.
  await new Promise((r) => (child.exitCode === null ? child.once('exit', r) : r()));
  fs.writeFileSync(stateFile, JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'loose', folder: dir('loose'), terminals: [{ id: 'l1', cwd: dir('loose') }], activeTerminalId: 'l1', openFiles: [], layout }] }));
  await start();
  s = await waitFor((s) => s.rail.length === 1);
  await project('new_section', { index: 0 });
  s = await nameSection();
  check(list(s) === '[New section: loose]', `a project of terminals in no group goes into a new section (${list(s)})`);
  await send({ cmd: 'quit' });
  conn.close();
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
