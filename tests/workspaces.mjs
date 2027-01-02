// Checks workspaces through the control socket (TERN_TEST=1): a .code-workspace file opened in a window, whose folders
// are projects that share one pane. Its name shows the workspace: every terminal of its projects as tabs, each
// project's folder as a row of the file tree, and each repository as a block of the Git panel with its own branch,
// changes and commit box. The title bar's branch button follows the shown tab's repository and the Git badge counts
// every repository's changes. Also: the workspace keeps the tab it showed last, its open files are saved with it,
// "Open a terminal here" on a folder adds the terminal to that folder's project, a change in one repository refreshes
// that repository, the workspace follows its file when that changes, is saved in Tern or goes, a file that is no
// workspace opens as text, its folders are its file's (drags, closing), and a section made by hand is only a heading.
// Then from outside: dropped on the Dock icon with no window open, over a restart with the file changed and a folder's
// drive not connected, and a workspace whose folders share a repository.
// Build first: cargo build --features test-support   Usage: node tests/workspaces.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-workspaces-'));
// Two repositories side by side in a folder that is not one, and a project of its own.
const deploy = path.join(work, 'NSDL_Deployment');
const argocd = path.join(deploy, 'raptorx-argocd-deployment');
const charts = path.join(deploy, 'RaptorXDeployment');
const tools = path.join(deploy, 'tools');
const site = path.join(work, 'site');
const ud = path.join(work, 'ud');
for (const d of [path.join(argocd, 'k8s'), path.join(charts, 'docs'), tools, site, ud]) fs.mkdirSync(d, { recursive: true });
const git = (repo, ...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@example.com', ...args], { encoding: 'utf8' }).trim();
for (const repo of [argocd, charts, tools, site]) {
  fs.writeFileSync(path.join(repo, 'README.md'), '# readme\n');
  git(repo, 'init', '-q', '-b', 'main');
  git(repo, 'add', '.');
  git(repo, 'commit', '-q', '-m', 'start');
}
// RaptorXDeployment has two changes; the other repositories none.
fs.writeFileSync(path.join(charts, 'README.md'), '# readme\nchanged\n');
fs.writeFileSync(path.join(charts, 'docs', 'rollout.md'), '# rollout\n');

const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
const terms = [{ id: 's1', cwd: site, group: 'gs' }];
const groups = [{ id: 'gs', name: 'site', color: 'blue' }];
// As VS Code writes them: comments, and commas after the last item. One of the folders isn't there.
const wsFile = path.join(deploy, 'NSDL_Deployment.code-workspace');
const wsText = (folders) => `{\n  // the deployment\n  "folders": [\n${folders.map((f) => `    ${JSON.stringify(f)},`).join('\n')}\n  ],\n  "settings": { "peacock.color": "#ff3d00", },\n}\n`;
fs.writeFileSync(wsFile, wsText([{ path: 'raptorx-argocd-deployment' }, { name: 'charts', path: 'RaptorXDeployment' }, { path: 'gone' }]));
const stateFile = path.join(ud, 'state.json');
fs.writeFileSync(stateFile, JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'RaptorX', folder: site, terminals: terms, groups, activeTerminalId: 's1', openFiles: [], layout }] }));
const settingsFile = path.join(ud, 'settings.json');
// Left by a version that had settings for workspaces.
fs.writeFileSync(settingsFile, JSON.stringify({ terminalList: { workspaces: true, workspaceNewTerminal: 'ask' }, checkForUpdates: false }));

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function connect(data = ud) {
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    try {
      const c = await new Promise((res, rej) => { const s = net.connect(path.join(data, 'tern.sock'), () => res(s)); s.once('error', rej); });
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
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 8000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (pred(s)) return s;
      await sleep(100);
    }
    return s;
  };
  const active = (s) => s.terminals.find((t) => t.active);
  const repos = (s) => s.repos.repos.map((r) => `${r.name}:${r.count}`).join(' ');
  const roots = (s) => s.files.filter((f) => f.startsWith('['));
  const shot = async (name) => {
    await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
    await sleep(400);
    await send({ cmd: 'screenshot', path: path.join(shots, name) });
  };
  const rect = (s, kind, name) => s.rail.find((r) => r.kind === kind && r.name === name);
  // Drag a row of the list onto another, or a tab onto a row, from middle to `at` of the way down it.
  const drag = async (from, to, at) => {
    await send({ cmd: 'mouse', kind: 'drag', x: from.x + Math.min(40, from.w / 2), y: from.y + from.h / 2, to_x: to.x + 40, to_y: to.y + to.h * at });
    await sleep(300);
    await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
    return state();
  };
  const tabIndex = (s, id) => s.terminals.findIndex((t) => t.id === id);

  const listed = (s) => s.projects.map((p) => `${p.name}:${p.count}${p.section ? `@${p.section}` : ''}`).join(' ');
  const group = (s, name) => s.groups.find((g) => g.name === name)?.id;

  // A file that says nothing about terminals: the first one's folder is asked for.
  const pick = async (send, waitFor, name) => {
    const asked = await waitFor((s) => s.palette?.mode === 'folder');
    await send({ cmd: 'palette', op: 'query', value: name });
    await waitFor((s) => s.palette?.items.length === 1);
    await send({ cmd: 'key', key: 'enter' });
    return asked;
  };

  let s = await waitFor((s) => s.terminals.length === 1 && s.terminals[0].branch);
  check(!('workspaces' in (await send({ cmd: 'state' })).settings.file.terminalList), 'there is no setting for workspaces');
  await send({ cmd: 'project', op: 'open_workspace', path: wsFile });
  s = await pick(send, waitFor, 'argocd');
  check(s.workspace === 'NSDL_Deployment' && s.terminals.length === 1 && JSON.stringify(s.palette?.items) === '["raptorx-argocd-deployment","charts"]', `opening it shows it and asks which folder its terminal starts in (${JSON.stringify(s.palette)})`);
  s = await waitFor((s) => s.workspace === 'NSDL_Deployment' && s.terminals.length === 2 && s.terminals[1].branch);
  check(listed(s) === 'site:1 raptorx-argocd-deployment:1@NSDL_Deployment charts:0@NSDL_Deployment', `the file's folders are the workspace's projects, the second by its name (${listed(s)})`);
  check(s.sections.length === 1 && s.sections[0].file === wsFile, `the workspace keeps its file (${JSON.stringify(s.sections)})`);
  const first = active(s);
  check(first?.cwd === argocd && first?.group === group(s, 'raptorx-argocd-deployment'), `one terminal starts in the folder picked (${first?.cwd})`);
  check(s.notice?.text === '1 folder of NSDL_Deployment.code-workspace was not found: gone' && s.notice.error, `a folder that is not there is named (${JSON.stringify(s.notice)})`);
  // The same file again, as `tern <file>` opens it, shows the workspace it already is.
  await send({ cmd: 'project', op: 'select', index: 0 });
  await waitFor((s) => s.workspace === null);
  await send({ cmd: 'open', path: wsFile });
  s = await waitFor((s) => s.workspace === 'NSDL_Deployment');
  await sleep(300);
  s = await state();
  check(s.workspace === 'NSDL_Deployment' && s.sections.length === 1 && s.projects.length === 3 && s.tabs.length === 0, `opening it again shows it and adds nothing (${listed(s)}, ${JSON.stringify(s.tabs)})`);
  // Two terminals in the second folder: its own New terminal, and one from a folder in Files.
  await send({ cmd: 'project', op: 'new_terminal', index: 2 });
  s = await waitFor((s) => s.terminals.length === 3 && s.terminals[2].branch);
  const second = active(s);
  check(second?.cwd === charts && second?.group === group(s, 'charts'), `a folder's New terminal opens in it (${second?.cwd})`);
  await send({ cmd: 'explorer', op: 'terminal', dir: path.join(charts, 'docs') });
  await waitFor((s) => s.terminals.length === 4 && s.terminals.every((t) => t.branch));
  await send({ cmd: 'action', name: `select_terminal:${tabIndex(s, first.id)}` });
  s = await waitFor((s) => active(s)?.id === first.id);
  check(JSON.stringify(s.tabBar) === '["raptorx-argocd-deployment","RaptorXDeployment","docs"]', `every terminal of its projects is a tab (${JSON.stringify(s.tabBar)})`);
  check(s.panes === 2, `its projects share one pane (${s.panes})`);

  await send({ cmd: 'action', name: 'toggle_files' });
  s = await waitFor((s) => roots(s).length === 2 && s.files.includes('  k8s') && s.files.includes('  docs'));
  check(JSON.stringify(roots(s)) === '["[raptorx-argocd-deployment]","[charts]"]', `Files shows each folder as a row, named as in the file (${JSON.stringify(roots(s))})`);
  check(s.files.includes('  k8s') && s.files.includes('  docs'), `with each folder's files under it (${JSON.stringify(s.files)})`);
  await shot('workspaces-1-files.png');

  // A search looks in every folder, and names the folder a file is in.
  await send({ cmd: 'explorer', op: 'search', text: 'README' });
  s = await waitFor((s) => s.files.includes('raptorx-argocd-deployment/README.md') && s.files.includes('charts/README.md'));
  check(s.files.includes('raptorx-argocd-deployment/README.md') && s.files.includes('charts/README.md'), `a search finds files in both folders (${JSON.stringify(s.files)})`);
  await send({ cmd: 'explorer', op: 'search', text: '' });

  await send({ cmd: 'action', name: 'toggle_git' });
  s = await waitFor((s) => s.repos.repos.length === 2 && s.repos.repos.every((r) => r.count !== null) && s.gitCount === 2);
  check(repos(s) === 'raptorx-argocd-deployment:0 charts:2', `Git shows each repository with its own changes (${repos(s)})`);
  check(s.gitCount === 2, `the Git badge counts every repository's changes (${s.gitCount})`);
  check(JSON.stringify(s.repos.repos[1].rows) === '["README.md","docs/rollout.md"]', `a block lists its repository's files (${JSON.stringify(s.repos.repos[1].rows)})`);
  s = await waitFor((s) => s.branch.repository === 'raptorx-argocd-deployment' && s.branch.repositories.length === 2);
  check(s.branch.repository === 'raptorx-argocd-deployment' && s.branch.label === 'main', `the title bar has the shown tab's repository and its branch (${JSON.stringify(s.branch)})`);
  await shot('workspaces-2-git.png');

  // Another tab of the workspace: the same pane, the branch button on its repository.
  await send({ cmd: 'action', name: `select_terminal:${tabIndex(s, second.id)}` });
  s = await waitFor((s) => s.branch.repository === 'charts');
  check(s.workspace === 'NSDL_Deployment' && s.panes === 2, `another tab keeps the workspace's pane (${s.workspace}, ${s.panes} panes)`);
  check(s.branch.repository === 'charts' && s.branch.label === 'main', `and the title bar follows its repository (${s.branch.repository}, ${s.branch.label})`);

  // A block folds, and shows its repository alone, at its history, until all repositories come back.
  await send({ cmd: 'git', repo: 0, op: 'fold' });
  s = await state();
  check(s.repos.repos[0].folded, 'a block folds away');
  await send({ cmd: 'git', repo: 0, op: 'fold' });
  await send({ cmd: 'git', repo: 1, op: 'alone' });
  s = await waitFor((s) => s.repos.alone === 'charts' && s.repos.repos[1].rows.some((r) => r.includes('start')));
  check(s.repos.alone === 'charts', `History shows one repository on its own (${s.repos.alone})`);
  check(s.repos.repos[1].rows.some((r) => r.includes('start')), `at its history (${JSON.stringify(s.repos.repos[1].rows)})`);
  await shot('workspaces-3-alone.png');
  await send({ cmd: 'git', op: 'alone' });
  s = await state();
  check(s.repos.alone === null, 'and "All repositories" goes back');
  await send({ cmd: 'git', repo: 1, op: 'tab', value: 'changes' });

  // Commit in one repository; the other is left alone.
  await send({ cmd: 'git', repo: 1, op: 'message', value: 'deploy notes' });
  await send({ cmd: 'git', repo: 1, op: 'commit_changes', value: false });
  s = await waitFor((s) => s.repos.repos[1].count === 0);
  check(s.repos.repos[1].count === 0 && git(charts, 'log', '-1', '--format=%s') === 'deploy notes', `a block commits its own repository (${git(charts, 'log', '-1', '--format=%s')})`);
  check(git(argocd, 'log', '-1', '--format=%s') === 'start', 'and not the other');

  // A change in one repository refreshes it.
  fs.writeFileSync(path.join(argocd, 'k8s', 'ingress.yaml'), 'kind: Ingress\n');
  s = await waitFor((s) => s.repos.repos[0].count === 1 && s.gitCount === 1);
  check(s.repos.repos[0].count === 1 && s.gitCount === 1, `a file written in one repository shows up in its block (${repos(s)}, badge ${s.gitCount})`);

  // "Open a terminal here" on a folder of the workspace: the terminal joins that folder's project.
  await send({ cmd: 'explorer', op: 'terminal', dir: path.join(argocd, 'k8s') });
  s = await waitFor((s) => s.terminals.length === 5);
  const added = active(s);
  check(added?.group === group(s, 'raptorx-argocd-deployment') && added?.cwd === path.join(argocd, 'k8s'), `a terminal opened from a folder joins its project (${added?.group} in ${added?.cwd})`);
  check(s.tabBar.length === 4 && s.workspace === 'NSDL_Deployment', `and is a tab of the workspace (${JSON.stringify(s.tabBar)})`);

  // Away and back: the workspace comes back at the tab it showed last.
  await send({ cmd: 'project', op: 'select', index: 0 });
  s = await waitFor((s) => active(s)?.id === 's1');
  check(s.workspace === null && JSON.stringify(s.tabBar) === '["site"]', `a project in no section is shown on its own (${JSON.stringify(s.tabBar)})`);
  check(s.branch.label === 'main' && s.branch.repository === null, `its branch button shows its branch at once, with no repository to pick (${JSON.stringify(s.branch)})`);
  await send({ cmd: 'project', op: 'select_section', section: 0 });
  s = await waitFor((s) => s.workspace === 'NSDL_Deployment');
  check(active(s)?.id === added.id, `the workspace's name shows it at its last tab (${active(s)?.id})`);

  // Its side panel is saved with it (a moment after a change).
  await send({ cmd: 'git_open', path: 'k8s/ingress.yaml' });
  s = await waitFor((s) => s.tabs.length === 1);
  let saved = {};
  const wsKey = `section:${s.sections[0].id}`;
  for (let i = 0; i < 30 && saved[wsKey]?.panel !== 'git'; i++) {
    await sleep(200);
    saved = JSON.parse(fs.readFileSync(stateFile, 'utf8')).workspaces[0].projects ?? {};
  }
  check(saved[wsKey]?.panel === 'git', `the workspace's side panel is saved with it (${JSON.stringify(saved)})`);

  // The file changes: a folder is added, and one with terminals taken out. The workspace follows when it comes on
  // screen again, with the folders in the file's order.
  const away = async () => {
    await send({ cmd: 'project', op: 'select', index: 0 });
    await waitFor((s) => s.workspace === null);
    await send({ cmd: 'project', op: 'select_section', section: 0 });
    return waitFor((s) => s.workspace !== null);
  };
  const inside = (s) => s.projects.filter((p) => p.section === 'NSDL_Deployment').map((p) => p.name).join(' ');
  await send({ cmd: 'action', name: 'toggle_files' });
  // First the folder that wasn't there is made (cloned, or its drive connected): the file is the same.
  fs.mkdirSync(path.join(deploy, 'gone'));
  await away();
  s = await waitFor((s) => inside(s).endsWith('gone'));
  check(inside(s) === 'raptorx-argocd-deployment charts gone', `a folder that was missing is added once it is there (${listed(s)}, ${JSON.stringify(s.notice)})`);
  fs.rmdirSync(path.join(deploy, 'gone'));
  fs.writeFileSync(wsFile, wsText([{ path: 'tools' }, { path: 'raptorx-argocd-deployment' }, { path: 'typo' }]));
  await away();
  s = await waitFor((s) => s.projects.some((p) => p.name === 'tools') && s.files.includes('[tools]'));
  check(inside(s) === 'tools raptorx-argocd-deployment', `the workspace follows its file (${listed(s)})`);
  check(s.notice?.text === '1 folder of NSDL_Deployment.code-workspace was not found: typo', `a folder added to it that is not there is named (${JSON.stringify(s.notice)})`);
  const left = s.projects.find((p) => p.name === 'charts');
  check(left && !left.section && left.count === 2 && s.terminals.length === 5, `a folder taken out keeps its terminals, as a project of its own (${listed(s)})`);
  check(JSON.stringify(roots(s)) === '["[tools]","[raptorx-argocd-deployment]"]', `and Files shows the folders listed now (${JSON.stringify(roots(s))})`);

  // Its file edited and saved in Tern: it follows at once.
  await send({ cmd: 'explorer', op: 'open_file', path: wsFile });
  s = await waitFor((s) => s.tabs.includes('NSDL_Deployment.code-workspace'));
  check(s.tabs.includes('NSDL_Deployment.code-workspace'), `the file opened from Files is text to edit (${JSON.stringify(s.tabs)})`);
  await send({ cmd: 'editor_set', text: wsText([{ path: 'raptorx-argocd-deployment' }, { path: 'tools' }]) });
  await send({ cmd: 'action', name: 'save' });
  s = await waitFor((s) => inside(s) === 'raptorx-argocd-deployment tools');
  check(inside(s) === 'raptorx-argocd-deployment tools', `saving it here changes the workspace at once (${listed(s)})`);
  await send({ cmd: 'action', name: 'close_tab' });

  // The file goes: the workspace stays as it was, and says so once.
  fs.rmSync(wsFile);
  await away();
  s = await waitFor((s) => s.notice?.error);
  check(s.notice?.text === 'Could not read NSDL_Deployment.code-workspace' && inside(s) === 'raptorx-argocd-deployment tools', `a workspace whose file is gone keeps its folders (${JSON.stringify(s.notice)}, ${inside(s)})`);
  await waitFor((s) => s.notice === null, 12000); // an error's notice stays ten seconds
  await away();
  await sleep(500);
  check((await state()).notice === null, 'and it is not said again on the next switch');

  // A file that is no workspace opens as text, with the reason.
  const broken = path.join(deploy, 'broken.code-workspace');
  fs.writeFileSync(broken, '{ nope');
  await send({ cmd: 'project', op: 'open_workspace', path: broken });
  s = await waitFor((s) => s.tabs.includes('broken.code-workspace'));
  check(s.notice?.text === 'broken.code-workspace is not a workspace file' && s.notice.error && s.sections.length === 1, `a broken file is shown, not added (${JSON.stringify(s.notice)})`);

  // Its folders are the file's: a project isn't dragged into it, and a folder whose only terminal is dragged away stays.
  await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
  s = await state();
  const inRail = (s) => s.rail.map((r) => `${r.kind}:${r.name}`).sort().join(' ');
  check(inRail(s) === 'project:charts project:site section:NSDL_Deployment', `the workspace is one row, with none for its folders (${inRail(s)})`);
  s = await drag(rect(s, 'project', 'site'), rect(s, 'section', 'NSDL_Deployment'), 0.3);
  check(!s.projects.find((p) => p.name === 'site').section, `a project dropped on a workspace stays out of it (${listed(s)})`);
  s = await drag(rect(s, 'project', 'site'), rect(s, 'section', 'NSDL_Deployment'), 0.8);
  const at = (s, name) => s.rail.findIndex((r) => r.name === name);
  check(!s.projects.find((p) => p.name === 'site').section && at(s, 'site') === at(s, 'NSDL_Deployment') + 1, `and goes after it from its lower half (${inRail(s)}, ${listed(s)})`);
  check(inside(s) === 'raptorx-argocd-deployment tools', `its folders stay in it (${listed(s)})`);
  const toolsIndex = s.projects.findIndex((p) => p.name === 'tools');
  await send({ cmd: 'project', op: 'new_terminal', index: toolsIndex });
  await waitFor((s) => s.projects[toolsIndex].count === 1 && s.terminals.some((t) => t.active && t.cwd === tools));
  await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
  s = await state();
  s = await drag(s.tabRects[s.tabRects.length - 1], rect(s, 'project', 'site'), 0.5);
  check(s.projects.find((p) => p.name === 'tools')?.count === 0 && s.projects.find((p) => p.name === 'site').count === 2 && inside(s) === 'raptorx-argocd-deployment tools',
    `a folder whose tab is dragged to another project stays, empty (${listed(s)})`);
  // Dropped on the workspace it goes back to its folder there; closed, the folder stays.
  await send({ cmd: 'action', name: `select_terminal:${tabIndex(s, s.terminals.find((t) => t.cwd === tools).id)}` });
  await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
  s = await waitFor((s) => s.tabRects.length === 2 && s.projects.find((p) => p.name === 'site').active);
  s = await drag(s.tabRects[1], rect(s, 'section', 'NSDL_Deployment'), 0.5);
  check(s.projects.find((p) => p.name === 'tools')?.count === 1 && s.projects.find((p) => p.name === 'site').count === 1, `a tab dropped on a workspace goes to the folder it is in (${listed(s)})`);
  await send({ cmd: 'action', name: 'close_terminal' });
  await waitFor((s) => s.projects.find((p) => p.name === 'tools')?.count === 0);
  // One in none of its folders is the workspace's own, and its folders are shown as before.
  await send({ cmd: 'project', op: 'new', path: charts });
  await waitFor((s) => s.terminals.some((t) => t.active && t.cwd === charts && t.branch) && s.tabBar.length === 1);
  await send({ cmd: 'mouse', kind: 'move', x: 700, y: 400 });
  s = await state();
  s = await drag(s.tabRects[0], rect(s, 'section', 'NSDL_Deployment'), 0.5);
  check(s.terminals.find((t) => t.active)?.group === s.sections[0].id && s.workspace === 'NSDL_Deployment', `a tab of another folder is the workspace's own (${listed(s)})`);
  await send({ cmd: 'action', name: 'close_terminal' });
  s = await waitFor((s) => !s.projects.some((p) => p.group === s.sections[0].id) && roots(s).length === 2);
  check(JSON.stringify(roots(s)) === '["[raptorx-argocd-deployment]","[tools]"]', `which still shows its folders once that is closed (${JSON.stringify(roots(s))}, ${listed(s)})`);
  s = await drag(rect(s, 'section', 'NSDL_Deployment'), rect(s, 'project', 'site'), 0.2);
  check(s.sections[0].name === 'NSDL_Deployment' && s.projects[0].section === 'NSDL_Deployment' && inside(s) === 'raptorx-argocd-deployment tools', `the workspace itself is dragged like a section (${listed(s)})`);

  // Close workspace: it asks, then its folders and their terminals go. What left it stays.
  const names = s.terminals.filter((t) => s.projects.some((p) => p.section === 'NSDL_Deployment' && p.group === t.group)).length;
  const others = s.terminals.length - names;
  await send({ cmd: 'project', op: 'select_section', section: 0 });
  await waitFor((s) => s.workspace === 'NSDL_Deployment');
  await send({ cmd: 'project', op: 'close_workspace', section: 0 });
  const asked = (await send({ cmd: 'state' })).prompt;
  check(asked?.message === `Close NSDL_Deployment and its ${names === 1 ? 'terminal' : `${names} terminals`}?`, `closing a workspace asks first (${JSON.stringify(asked)})`);
  await send({ cmd: 'prompt', answer: 'Close' });
  s = await waitFor((s) => s.sections.length === 0);
  check(listed(s) === 'charts:2 site:1' || listed(s) === 'site:1 charts:2', `the workspace is gone, the other projects stay (${listed(s)})`);
  check(s.terminals.length === others && s.terminals.some((t) => t.active) && s.workspace === null, `with their terminals, one of them on screen (${s.terminals.length})`);
  // One with no terminal goes without a question.
  fs.writeFileSync(wsFile, wsText([{ path: 'tools' }]));
  await send({ cmd: 'project', op: 'open_workspace', path: wsFile });
  await waitFor((s) => s.workspace === 'NSDL_Deployment' && s.tabBar.length === 1);
  await send({ cmd: 'action', name: 'close_terminal' });
  s = await waitFor((s) => s.emptyScreen !== null);
  check(s.emptyScreen === 'No terminal open in NSDL_Deployment.', `a workspace with no terminal says so (${s.emptyScreen})`);
  await send({ cmd: 'project', op: 'close_workspace', section: 0 });
  s = await waitFor((s) => s.sections.length === 0);
  check(s.sections.length === 0 && s.projects.length === 2 && (await send({ cmd: 'state' })).prompt == null, `and closes without a question (${listed(s)})`);

  // A section made by hand is a heading: its projects are shown one at a time.
  const siteIndex = s.projects.findIndex((p) => p.name === 'site');
  await send({ cmd: 'project', op: 'new_section', index: siteIndex });
  await send({ cmd: 'project', op: 'select', index: siteIndex });
  s = await waitFor((s) => s.sections.length === 1 && s.projects.find((p) => p.name === 'site').active);
  check(s.workspace === null && s.tabBar.length === 1 && s.sections[0].file == null, `a section with no file is only a heading (${JSON.stringify(s.tabBar)})`);

  await send({ cmd: 'quit' });
  close();

  // Another Tern, started with no window open.
  const start = async (data, env = {}) => {
    const child = spawn(bin, [], { env: { ...process.env, ...env, TERN_USER_DATA: data, TERN_TEST: '1' }, stdio: 'ignore' });
    const { send } = await connect(data);
    const state = async () => (await send({ cmd: 'state' })).workspaces[0];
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
    const quit = async () => {
      await sleep(1000); // saved a moment after a change
      await send({ cmd: 'quit' });
      await sleep(600);
      child.kill();
      fs.rmSync(path.join(data, 'tern.sock'), { force: true });
    };
    return { send, state, waitFor, quit };
  };
  const ud2 = path.join(work, 'ud2');
  fs.mkdirSync(ud2);
  fs.writeFileSync(path.join(ud2, 'settings.json'), JSON.stringify({ checkForUpdates: false }));
  const url = `file://${wsFile}`;

  // A workspace file dropped on the Dock icon opens a window of its own, in place of the welcome window.
  fs.writeFileSync(wsFile, wsText([{ path: 'raptorx-argocd-deployment' }, { path: 'RaptorXDeployment' }, { path: 'gone' }]));
  let t = await start(ud2);
  try {
    check((await t.send({ cmd: 'state' })).workspaces.length === 0, 'Tern starts with only its welcome window');
    await t.send({ cmd: 'open_urls', urls: [url] });
    await pick(t.send, t.waitFor, 'argocd');
    s = await t.waitFor((s) => s.workspace === 'NSDL_Deployment' && s.terminals.length === 1);
    check(s?.name === 'NSDL_Deployment' && listed(s) === 'raptorx-argocd-deployment:1@NSDL_Deployment RaptorXDeployment:0@NSDL_Deployment', `the window is the workspace's (${s?.name}: ${s && listed(s)})`);
    check((await t.send({ cmd: 'windows' })).open === 1, 'in place of the welcome window');
    check(s?.notice?.text.endsWith('was not found: gone'), `a folder that is not there is named there too (${JSON.stringify(s?.notice)})`);
    await t.send({ cmd: 'open_urls', urls: [url] });
    await sleep(600);
    s = await t.state();
    check((await t.send({ cmd: 'windows' })).open === 1 && s.sections.length === 1 && s.tabs.length === 0, `the same file again changes nothing (${s && listed(s)})`);
  } finally {
    await t.quit();
  }

  // Started again: the workspace is back and has followed its file, changed while Tern was closed. A folder the file
  // lists on a drive that isn't connected now keeps its place in the workspace, and its terminal's path.
  fs.writeFileSync(wsFile, wsText([{ path: 'raptorx-argocd-deployment' }, { path: 'RaptorXDeployment' }, { path: 'tools' }]));
  fs.renameSync(argocd, `${argocd}-unplugged`);
  t = await start(ud2);
  try {
    s = await t.waitFor((s) => s.projects.length === 3);
    await sleep(300);
    s = await t.state();
    const sorted = s.projects.map((p) => `${p.name}:${p.count}@${p.section}`).sort().join(' ');
    check(sorted === 'RaptorXDeployment:0@NSDL_Deployment raptorx-argocd-deployment:1@NSDL_Deployment tools:0@NSDL_Deployment', `after a restart it has the folders listed now, the missing one kept (${listed(s)})`);
    check((await t.send({ cmd: 'windows' })).open === 1, 'in its one window');
  } finally {
    await t.quit();
    fs.renameSync(`${argocd}-unplugged`, argocd);
  }
  t = await start(ud2);
  try {
    s = await t.waitFor((s) => s.projects.length === 3 && s.projects[0].name === 'raptorx-argocd-deployment');
    check(s.projects[0].name === 'raptorx-argocd-deployment' && s.terminals[0]?.cwd === argocd, `with the drive back its folder is first again, its terminal in it (${listed(s)}, ${s.terminals[0]?.cwd})`);
  } finally {
    await t.quit();
  }

  // Open in a window that is not in front, a file is shown there rather than added to the one that is. And a workspace
  // closed while its file is read stays closed: its folder is on a slow drive (tests/fixtures/slow-disk.c, 3 seconds
  // for each look at a path in slow-drive).
  const slowDisk = path.join(work, 'slow-disk.dylib');
  execFileSync('clang', ['-dynamiclib', '-o', slowDisk, path.join(root, 'tests/fixtures/slow-disk.c')]);
  const slow = path.join(work, 'slow-drive', 'infra');
  fs.mkdirSync(slow, { recursive: true });
  git(slow, 'init', '-q', '-b', 'main');
  const slowFile = path.join(work, 'slow.code-workspace');
  fs.writeFileSync(slowFile, '{"folders":[{"path":"slow-drive/infra"}]}');
  const ud4 = path.join(work, 'ud4');
  fs.mkdirSync(ud4);
  fs.writeFileSync(path.join(ud4, 'settings.json'), JSON.stringify({ checkForUpdates: false }));
  const one = (id, more) => ({ id, name: id, folder: site, terminals: [{ id: `${id}1`, cwd: site, group: 'gs' }], activeTerminalId: `${id}1`, openFiles: [], layout, groups, ...more });
  fs.writeFileSync(path.join(ud4, 'state.json'), JSON.stringify({ version: 1, openWindows: ['holds', 'front'], workspaces: [
    one('holds', { groups: [...groups, { id: 'gi', name: 'infra', folder: slow, section: 'sx' }], sections: [{ id: 'sx', name: 'slow', file: slowFile }] }), one('front', {})] }));
  t = await start(ud4, { DYLD_INSERT_LIBRARIES: slowDisk });
  try {
    const windows = async () => Object.fromEntries((await t.send({ cmd: 'state' })).workspaces.map((w) => [w.id, w]));
    await sleep(8000); // its file is read as its window opens
    await t.send({ cmd: 'open_urls', urls: [`file://${slowFile}`] });
    await sleep(8000);
    let w = await windows();
    check(w.front?.sections.length === 0 && w.holds?.workspace === 'slow', `it is shown in the window that has it (${w.holds?.workspace}, ${w.front && listed(w.front)})`);
    fs.writeFileSync(slowFile, '{"folders":[{"path":"slow-drive/infra"},{"path":"site"}]}');
    await t.send({ cmd: 'project', op: 'select', index: 0 });
    await t.send({ cmd: 'project', op: 'select_section', section: 0 });
    await t.send({ cmd: 'project', op: 'close_workspace', section: 0 });
    await sleep(8000);
    w = await windows();
    check(w.holds && listed(w.holds) === 'site:1' && w.holds.sections.length === 0, `closed while its file was read, it stays closed (${w.holds && listed(w.holds)})`);
  } finally {
    await t.quit();
  }

  // A repository with several of the folders, as a monorepo's workspace has: each folder is a project, the repository
  // is shown once, and a terminal opened from a folder in Files is that folder's.
  const mono = path.join(work, 'mono');
  for (const d of ['web', 'api/src']) fs.mkdirSync(path.join(mono, d), { recursive: true });
  fs.writeFileSync(path.join(mono, 'README.md'), '# mono\n');
  git(mono, 'init', '-q', '-b', 'main');
  const monoFile = path.join(work, 'mono.code-workspace');
  fs.writeFileSync(monoFile, '{"folders":[{"path":"mono/web"},{"path":"mono/api"}]}');
  const ud3 = path.join(work, 'ud3');
  fs.mkdirSync(ud3);
  fs.writeFileSync(path.join(ud3, 'settings.json'), JSON.stringify({ checkForUpdates: false }));
  t = await start(ud3);
  try {
    await t.send({ cmd: 'open_urls', urls: [`file://${monoFile}`] });
    await pick(t.send, t.waitFor, 'web');
    await t.waitFor((s) => s.workspace === 'mono' && s.terminals.length === 1 && s.terminals[0].branch);
    await t.send({ cmd: 'action', name: 'toggle_files' });
    s = await t.waitFor((s) => roots(s).length === 1 && s.repos.repos.length === 1);
    check(listed(s) === 'web:1@mono api:0@mono' && JSON.stringify(roots(s)) === '["[mono]"]' && s.repos.repos.length === 1, `each folder is a project, their repository shown once (${listed(s)}, ${JSON.stringify(roots(s))}, ${repos(s)})`);
    check(active(s)?.cwd === path.join(mono, 'web'), `its terminal starts in the folder, not the repository (${active(s)?.cwd})`);
    await t.send({ cmd: 'explorer', op: 'terminal', dir: path.join(mono, 'api', 'src') });
    s = await t.waitFor((s) => s.terminals.length === 2 && s.terminals.every((x) => x.branch));
    check(listed(s) === 'web:1@mono api:1@mono', `a terminal opened in a folder is that folder's (${listed(s)})`);
    await t.send({ cmd: 'tab', index: 0, op: 'group_project' });
    await sleep(300);
    s = await t.state();
    check(listed(s) === 'web:1@mono api:1@mono', `making a folder's terminals a project doesn't mix them (${listed(s)})`);
  } finally {
    await t.quit();
  }
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
