// Compares Tern with VS Code and the AI editors built on it (Cursor, Antigravity) on the work an AI coding agent
// leaves you with: three projects open at once, each in its own window with a terminal running Claude Code.
//
// Each editor starts with a fresh profile (no extensions, signed out, telemetry and update checks off, workspace
// trust off so the terminal can start by itself), so the numbers are the least it uses; your own profile is not
// touched. Some editors also start the MCP servers in your home folder's settings (~/.cursor/mcp.json, Antigravity's
// mcp_config.json): those are yours, not the editor's, so they are left out of its figure and listed apart. A task that runs on folder open starts Claude Code in each project's terminal. Tern opens the same three
// folders in three windows, with Claude Code started in each terminal.
//
// Memory is the physical footprint (what Activity Monitor shows) of the app: every process inside its bundle, and
// every helper it started from elsewhere (language servers, agents), but not the three Claude Code sessions and
// their shells, which are the same in every app and reported apart. CPU is the share of one core while everything
// sits idle. Each app is measured alone, after a minute to settle.
//
// Usage: node tests/compare-ide.mjs <folder1> <folder2> <folder3> [--tern target/release/tern]
//          [--cursor /Applications/Cursor.app] [--antigravity "/Applications/Antigravity IDE.app"]
//          [--vscode "/Applications/Visual Studio Code.app"] [--only tern,cursor,...] [--runs 2]
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(name);
  return i >= 0 ? args.splice(i, 2)[1] : def;
};
const ternBin = path.resolve(opt('--tern', path.join(root, 'target/release/tern')));
const editors = {
  vscode: { name: 'VS Code', app: opt('--vscode', '/Applications/Visual Studio Code.app'), cli: 'code' },
  cursor: { name: 'Cursor', app: opt('--cursor', '/Applications/Cursor.app'), cli: 'cursor' },
  antigravity: { name: 'Antigravity', app: opt('--antigravity', '/Applications/Antigravity IDE.app'), cli: 'antigravity-ide' },
};
const only = opt('--only', 'tern,vscode,cursor,antigravity').split(',');
const runs = Number(opt('--runs', '1'));
const dirs = args.map((d) => fs.realpathSync(path.resolve(d)));
if (dirs.length !== 3) {
  console.error('Give three project folders.');
  process.exit(2);
}
// A short folder: the editors' sockets live in their profile, and macOS caps a socket's path at 103 bytes.
const work = fs.mkdtempSync('/tmp/tci-');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const run = (cmd, a, o = {}) => execFileSync(cmd, a, { encoding: 'utf8', ...o });
const SETTLE = 60000;
const SAMPLE = 30000;

// ---------- measuring ----------

const procs = () => {
  const args = new Map(run('ps', ['-axo', 'pid=,args=']).split('\n').filter(Boolean).map((l) => {
    const m = /^\s*(\d+)\s+(.*)$/.exec(l);
    return [+m[1], m[2]];
  }));
  return run('ps', ['-axo', 'pid=,ppid=,comm=']).split('\n').filter(Boolean).map((l) => {
    const m = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(l);
    return { pid: +m[1], ppid: +m[2], comm: m[3], args: args.get(+m[1]) ?? m[3] };
  });
};
const footprintMB = (pids) =>
  pids.reduce((sum, pid) => {
    try {
      const m = /Footprint:\s*([\d.]+)\s*([KMG])B/.exec(run('footprint', ['-p', String(pid)], { stdio: ['ignore', 'pipe', 'ignore'] }));
      return sum + (m ? Number(m[1]) * (m[2] === 'G' ? 1024 : m[2] === 'K' ? 1 / 1024 : 1) : 0);
    } catch {
      return sum;
    }
  }, 0);
const cpuSeconds = (pids) => {
  if (!pids.length) return 0;
  try {
    return run('ps', ['-o', 'time=', '-p', pids.join(',')])
      .split('\n')
      .filter(Boolean)
      .reduce((sum, t) => sum + t.trim().split(':').map(Number).reduce((a, n) => a * 60 + n, 0), 0);
  } catch {
    return 0;
  }
};
/** The app's own processes (its executable is inside `bundle`), and what runs under them (shells, Claude Code). */
function processes(bundle) {
  const all = procs();
  const own = all.filter((p) => p.comm.startsWith(bundle));
  const ownIds = new Set(own.map((p) => p.pid));
  const children = [];
  const walk = (pid) => all.filter((x) => x.ppid === pid && !ownIds.has(x.pid)).forEach((x) => { children.push(x); walk(x.pid); });
  own.forEach((p) => walk(p.pid));
  return { own, children };
}
const isClaude = (p) => /(^|\/)claude$/.test(p.comm);
const claudeCount = (children) => children.filter(isClaude).length;
/** The Claude Code sessions: each claude process, everything it started, and the shell it runs in. */
function sessionPids(children) {
  const ids = new Set();
  const byPid = new Map(children.map((p) => [p.pid, p]));
  const under = (pid) => children.filter((x) => x.ppid === pid).forEach((x) => { ids.add(x.pid); under(x.pid); });
  for (const c of children.filter(isClaude)) {
    ids.add(c.pid);
    under(c.pid);
    const shell = byPid.get(c.ppid);
    if (shell && /(^|\/)-?(zsh|bash|sh|fish|login)$/.test(shell.comm)) ids.add(shell.pid);
  }
  return ids;
}

async function measure(label, bundle, windowsReady) {
  // Wait for the three Claude Code sessions, then let everything settle.
  const t0 = Date.now();
  let p = processes(bundle);
  while (claudeCount(p.children) < 3 && Date.now() - t0 < 180000) {
    await sleep(1000);
    p = processes(bundle);
  }
  const sessions = claudeCount(p.children);
  if (windowsReady) await windowsReady();
  await sleep(SETTLE);
  p = processes(bundle);
  const sessions_ = sessionPids(p.children);
  // MCP servers from your own settings, and whatever they start.
  const mcp = new Set();
  const all = [...p.own, ...p.children];
  const addTree = (pid) => { mcp.add(pid); all.filter((x) => x.ppid === pid).forEach((x) => addTree(x.pid)); };
  all.filter((x) => /\bmcp\b|mcp[-_@]|[-_]mcp/i.test(x.args)).forEach((x) => addTree(x.pid));
  const helpers = p.children.filter((x) => !sessions_.has(x.pid) && !mcp.has(x.pid) && !/(^|\/)-?(zsh|bash|sh|fish|login)$/.test(x.comm));
  const pids = [...p.own.filter((x) => !mcp.has(x.pid)).map((x) => x.pid), ...helpers.map((x) => x.pid)];
  const c0 = cpuSeconds(pids);
  const s0 = Date.now();
  const mem = [];
  while (Date.now() - s0 < SAMPLE) {
    mem.push(footprintMB(pids));
    await sleep(2000);
  }
  const cpu = ((cpuSeconds(pids) - c0) / ((Date.now() - s0) / 1000)) * 100;
  const shot = path.join(process.env.TERN_SHOTS ?? work, `compare-ide-${label.toLowerCase().replace(/\W+/g, '-')}.png`);
  try {
    run('screencapture', ['-x', shot]);
  } catch {}
  return {
    app: label,
    processes: pids.length,
    memMB: Math.round(mem.reduce((a, b) => a + b, 0) / mem.length),
    peakMB: Math.round(Math.max(...mem)),
    idleCpu: Math.round(cpu * 10) / 10,
    claudeSessions: sessions,
    sessionsMB: Math.round(footprintMB([...sessions_])),
    yourMcpMB: Math.round(footprintMB([...mcp])),
    yourMcp: all.filter((x) => mcp.has(x.pid)).map((x) => `${Math.round(footprintMB([x.pid]))} MB  ${x.args.slice(0, 120)}`),
    helpers: helpers.map((x) => `${Math.round(footprintMB([x.pid]))} MB  ${x.args.slice(0, 160)}`),
    screenshot: shot,
  };
}

function stop(bundle) {
  for (let i = 0; i < 20; i++) {
    const p = processes(bundle);
    const all = [...p.children, ...p.own];
    if (!all.length) return;
    for (const x of all) {
      try {
        process.kill(x.pid, i < 10 ? 'SIGTERM' : 'SIGKILL');
      } catch {}
    }
    execFileSync('sleep', ['0.5']);
  }
}

// ---------- the editors ----------

async function editor(key) {
  const e = editors[key];
  if (!fs.existsSync(e.app)) {
    console.log(`${e.name}: not found at ${e.app}, skipped`);
    return null;
  }
  const bundle = fs.realpathSync(e.app);
  if (processes(bundle).own.length) {
    console.log(`${e.name} is running: quit it first so it can be measured alone. Skipped.`);
    return null;
  }
  const profile = path.join(work, key);
  const user = path.join(profile, 'data', 'User');
  fs.mkdirSync(user, { recursive: true });
  fs.mkdirSync(path.join(profile, 'extensions'), { recursive: true });
  fs.writeFileSync(path.join(user, 'settings.json'), JSON.stringify({
    'security.workspace.trust.enabled': false,
    'task.allowAutomaticTasks': 'on',
    'window.newWindowDimensions': 'maximized',
    'window.restoreWindows': 'none',
    'workbench.startupEditor': 'none',
    'telemetry.telemetryLevel': 'off',
    'update.mode': 'none',
    'extensions.autoCheckUpdates': false,
    'extensions.autoUpdate': false,
  }, null, 2));
  const cli = path.join(bundle, 'Contents/Resources/app/bin', e.cli);
  const flags = [`--user-data-dir=${path.join(profile, 'data')}`, `--extensions-dir=${path.join(profile, 'extensions')}`, '--new-window'];
  for (const dir of dirs) {
    spawn(cli, [...flags, dir], { stdio: 'ignore', detached: true }).unref();
    await sleep(6000);
  }
  const r = await measure(e.name, bundle);
  r.version = run('plutil', ['-extract', 'CFBundleShortVersionString', 'raw', '-o', '-', path.join(bundle, 'Contents/Info.plist')]).trim();
  stop(bundle);
  return r;
}

// A task in each project starts Claude Code in its terminal when the folder opens. Kept out of git's view.
for (const dir of dirs) {
  fs.mkdirSync(path.join(dir, '.vscode'), { recursive: true });
  fs.writeFileSync(path.join(dir, '.vscode/tasks.json'), JSON.stringify({
    version: '2.0.0',
    tasks: [{ label: 'Claude Code', type: 'shell', command: 'claude', isBackground: true, problemMatcher: [], runOptions: { runOn: 'folderOpen' }, presentation: { reveal: 'always', panel: 'dedicated', focus: true } }],
  }, null, 2));
  const exclude = path.join(dir, '.git/info/exclude');
  if (fs.existsSync(path.dirname(exclude)) && !fs.readFileSync(exclude, 'utf8').includes('.vscode/')) fs.appendFileSync(exclude, '\n.vscode/\n');
}

// ---------- Tern ----------

async function tern() {
  const ud = path.join(work, 'tern');
  const zdot = path.join(work, 'zdot');
  fs.mkdirSync(ud, { recursive: true });
  fs.mkdirSync(zdot, { recursive: true });
  // Every terminal starts Claude Code, as the editors' tasks do.
  fs.writeFileSync(path.join(zdot, '.zshrc'), 'exec claude\n');
  const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
  const bounds = { x: 0, y: 33, width: 1512, height: 949 };
  const workspaces = dirs.map((d, i) => ({ id: `w${i}`, name: path.basename(d), folder: d, terminals: [{ id: `t${i}`, cwd: d }], activeTerminalId: `t${i}`, openFiles: [], layout, bounds }));
  fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: workspaces.map((w) => w.id), workspaces }));
  const child = spawn(ternBin, [], { env: { ...process.env, TERN_USER_DATA: ud, ZDOTDIR: zdot, SHELL: '/bin/zsh' }, stdio: 'ignore' });
  const bundle = ternBin;
  const r = await measure('Tern', bundle);
  r.version = /^version = "(.*)"/m.exec(fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8'))?.[1] ?? '';
  child.kill();
  stop(bundle);
  return r;
}

const results = [];
for (let n = 0; n < runs; n++) {
  for (const key of only) {
    const r = key === 'tern' ? await tern().catch((e) => ({ app: 'Tern', error: String(e) })) : await editor(key);
    if (r) {
      console.log(JSON.stringify(r));
      results.push(r);
    }
    await sleep(5000);
  }
}

console.log('\n| Three projects, Claude Code in each | Memory | Peak | CPU when idle | Processes |');
console.log('| --- | --- | --- | --- | --- |');
for (const r of results.filter((r) => !r.error)) console.log(`| ${r.app} ${r.version ?? ''} | ${r.memMB} MB | ${r.peakMB} MB | ${r.idleCpu}% | ${r.processes} |`);
fs.writeFileSync(path.join(work, 'results.json'), JSON.stringify(results, null, 2));
console.log(`\nResults and screenshots: ${work}`);
