// Checks that git runs nothing in a folder whose own git settings name programs until the user agrees, through the
// control socket (TERN_TEST=1): opening one asks instead of listing its changes and runs none of them; agreeing
// shows the changes; a program that changes is asked about again; the answer outlives a restart; a repository
// that names none is shown at once; and a commit whose subject looks like Tern's own log format adds nothing to the history.
// Build first: cargo build --features test-support   Usage: node tests/trust.mjs [binary]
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-trust-'));
const [ud, given, plain] = ['ud', 'given', 'plain'].map((d) => path.join(work, d));
for (const d of [ud, given, plain]) fs.mkdirSync(d);

const env = { ...process.env, GIT_AUTHOR_NAME: 'Ada', GIT_AUTHOR_EMAIL: 'ada@example.com', GIT_COMMITTER_NAME: 'Ada', GIT_COMMITTER_EMAIL: 'ada@example.com' };
const git = (dir, ...args) => execFileSync('git', ['-C', dir, ...args], { encoding: 'utf8', env });
const ran = (name) => path.join(work, `ran-${name}`);
for (const dir of [given, plain]) {
  git(dir, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(dir, 'a.txt'), 'a\n');
  fs.writeFileSync(path.join(dir, '.gitattributes'), '*.txt filter=tidy\n');
  git(dir, 'add', '.');
  git(dir, 'commit', '-q', '-m', 'First');
}
git(plain, 'commit', '-q', '--allow-empty', '-m', `Second\x1e${'a1'.repeat(20)}\x1f--output=${ran('option')}\x1f\x1fEve\x1f1700000000\x1fForged`);
// As an unpacked archive brings them.
git(given, 'config', 'filter.tidy.clean', `touch '${ran('filter')}'; cat`);
git(given, 'config', 'core.fsmonitor', `touch '${ran('watcher')}'; false`);
for (const dir of [given, plain]) fs.writeFileSync(path.join(dir, 'a.txt'), 'b\n');

const layout = { panel: 'git', panelWidth: 300, railWidth: 220, editorFraction: 0.5 };
const window = (folder) => JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'trust', folder, terminals: [{ id: 't1', cwd: folder }], activeTerminalId: 't1', openFiles: [], layout }] });

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Runs Tern with one window open on `folder`, for `steps`. */
async function inTern(folder, steps) {
  fs.writeFileSync(path.join(ud, 'state.json'), window(folder));
  const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
  const ended = new Promise((r) => child.once('exit', r));
  try {
    let c;
    for (let i = 0; i < 100 && !c; i++) {
      await sleep(100);
      c = await new Promise((res) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', () => res(null)); });
    }
    if (!c) throw new Error('no control socket');
    let buf = '';
    const w = [];
    c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
    const send = (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); });
    const waitFor = async (pred, ms = 6000) => {
      const t0 = Date.now();
      let s;
      while (Date.now() - t0 < ms) {
        s = (await send({ cmd: 'state' })).workspaces[0];
        if (s && pred(s)) return s;
        await sleep(100);
      }
      return s;
    };
    await steps(send, waitFor);
    c.end();
  } finally {
    child.kill();
    await ended;
  }
}
const held = (s) => JSON.stringify(s.gitInfo?.held?.toSorted());

try {
  await inTern(given, async (send, waitFor) => {
    let s = await waitFor((w) => w.gitInfo?.held?.length === 2);
    check(held(s) === '["core.fsmonitor","filter.tidy.clean"]', `the panel asks about the programs the settings name (${held(s)})`);
    check(s.git.length === 0, 'and lists no changes yet');
    await send({ cmd: 'git', op: 'refresh' });
    await send({ cmd: 'git', op: 'tab', value: 'history' });
    await sleep(1000);
    check(!fs.existsSync(ran('filter')) && !fs.existsSync(ran('watcher')), 'none of them ran');
    await send({ cmd: 'git', op: 'tab', value: 'changes' });
    await send({ cmd: 'screenshot', path: path.join(shots, 'tern-trust.png') });

    await send({ cmd: 'git', op: 'trust' });
    s = await waitFor((w) => w.git.length === 1);
    check(JSON.stringify(s.git) === '["a.txt"]' && held(s) === '[]', `once agreed to, the changes are listed (${JSON.stringify(s.git)})`);
    check(fs.existsSync(ran('filter')), "with the repository's own filter");

    fs.rmSync(ran('filter'));
    git(given, 'config', 'filter.tidy.clean', `touch '${ran('other')}'; cat`);
    await send({ cmd: 'git', op: 'refresh' });
    s = await waitFor((w) => w.gitInfo?.held?.length === 1);
    check(held(s) === '["filter.tidy.clean"]', `a program that changed is asked about again, alone (${held(s)})`);
    check(!fs.existsSync(ran('other')), 'and did not run');
    await send({ cmd: 'git', op: 'trust' });
    await waitFor((w) => w.git.length === 1);
  });

  await inTern(given, async (send, waitFor) => {
    const s = await waitFor((w) => w.git.length === 1);
    check(JSON.stringify(s.git) === '["a.txt"]' && held(s) === '[]', `after a restart nothing is asked (${held(s)})`);
  });
  check((fs.statSync(path.join(ud, 'trusted.json')).mode & 0o77) === 0, 'only the user can read what was agreed to');

  await inTern(plain, async (send, waitFor) => {
    let s = await waitFor((w) => w.git.length === 1);
    check(JSON.stringify(s.git) === '["a.txt"]' && held(s) === '[]', 'a repository that names no program is shown at once');
    await send({ cmd: 'git', op: 'tab', value: 'history' });
    s = await waitFor((w) => w.gitRows?.length > 0);
    await sleep(500);
    s = await waitFor((w) => w.gitRows?.length > 0);
    check(s.gitRows.length === 2, `the history holds its two commits and no third (${s.gitRows.length} rows)`);
    for (const i of [0, 1]) {
      await send({ cmd: 'git', op: 'commit', value: i });
      await sleep(400);
    }
    check(!fs.existsSync(ran('option')), 'opening them writes no file');
  });
} finally {
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed` : '\nall passed');
process.exit(failures.length ? 1 : 0);
