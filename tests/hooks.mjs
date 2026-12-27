// Checks the commit hook that scripts/install-hooks.mjs sets up, in a throwaway repository with this checkout's scripts:
// it removes AI attribution from a commit, here and in a linked worktree; it is a copy, so a branch that brings hooks
// or scripts of its own runs none of them when it is checked out or committed to; a clone set up the old way
// (core.hooksPath .githooks) is moved over; and a hook of the user's own is never replaced.
// It needs no build of Tern.   Usage: node tests/hooks.mjs
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { cleanUp } from './fixtures/cleanup.mjs';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-hooks-'));
const ran = path.join(work, 'ran');
// Only the settings made here count, not those of whoever runs this.
const env = {
  ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_SYSTEM: '/dev/null',
  GIT_AUTHOR_NAME: 'Ada', GIT_AUTHOR_EMAIL: 'ada@example.com', GIT_COMMITTER_NAME: 'Ada', GIT_COMMITTER_EMAIL: 'ada@example.com',
};
const git = (dir, ...args) => execFileSync('git', ['-C', dir, ...args], { encoding: 'utf8', env, stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const install = (dir) => spawnSync('node', ['scripts/install-hooks.mjs'], { cwd: dir, env, encoding: 'utf8' });
const setting = (dir) => spawnSync('git', ['-C', dir, 'config', '--local', 'core.hooksPath'], { env, encoding: 'utf8' }).stdout.trim();
const commit = (dir) => {
  git(dir, 'commit', '-q', '--allow-empty', '-m', 'Change a thing\n\nCo-authored-by: Claude <noreply@anthropic.com>');
  return git(dir, 'log', '-1', '--format=%B');
};

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};

/** A repository with this checkout's hook and scripts on `main`, and a branch whose every hook and script leaves a mark. */
function repository(name) {
  const dir = path.join(work, name);
  fs.mkdirSync(dir);
  git(dir, 'init', '-q', '-b', 'main');
  for (const d of ['.githooks', 'scripts']) fs.cpSync(path.join(root, d), path.join(dir, d), { recursive: true });
  git(dir, 'add', '.');
  git(dir, 'commit', '-q', '-m', 'First');
  git(dir, 'switch', '-q', '-c', 'theirs');
  for (const hook of ['post-checkout', 'commit-msg', 'pre-commit', 'reference-transaction']) {
    fs.writeFileSync(path.join(dir, '.githooks', hook), `#!/bin/sh\necho ${hook} >> '${ran}'\n`, { mode: 0o755 });
  }
  for (const script of ['check-commits.mjs', 'ai-attribution.mjs']) {
    fs.writeFileSync(path.join(dir, 'scripts', script), `import fs from 'node:fs';\nfs.appendFileSync(${JSON.stringify(ran)}, '${script}\\n');\n`);
  }
  git(dir, 'add', '.');
  git(dir, 'commit', '-q', '-m', 'Theirs');
  git(dir, 'switch', '-q', 'main');
  return dir;
}

try {
  const dir = repository('new');
  const said = install(dir);
  check(said.status === 0 && setting(dir) === '', `it installs, and leaves git's hooks folder where it is (${(said.stdout + said.stderr).trim()})`);
  check(commit(dir) === 'Change a thing', 'a commit loses its AI attribution');
  git(dir, 'worktree', 'add', '-q', '-b', 'other', path.join(work, 'linked'));
  check(commit(path.join(work, 'linked')) === 'Change a thing', 'and one in a linked worktree');
  git(dir, 'switch', '-q', 'theirs');
  const message = commit(dir);
  check(!fs.existsSync(ran), `a branch's own hooks and scripts don't run (${fs.existsSync(ran) ? fs.readFileSync(ran, 'utf8').trim().split('\n').join(', ') : 'none'})`);
  check(message === 'Change a thing', 'while the installed one still does');
  git(dir, 'switch', '-q', 'main');
  check(install(dir).status === 0, 'installing again brings it up to date');

  const old = repository('old');
  git(old, 'config', 'core.hooksPath', '.githooks');
  const told = spawnSync('git', ['-C', old, 'commit', '-q', '--allow-empty', '-m', 'With the old setup'], { env, encoding: 'utf8' });
  check(told.status === 0 && told.stderr.includes('install-hooks.mjs'), `a clone set up the old way says what to run (${told.stderr.trim()})`);
  check(install(old).status === 0 && setting(old) === '', 'which takes the old setting out');
  git(old, 'config', 'core.hooksPath', path.join(old, '.githooks'));
  check(install(old).status === 0 && setting(old) === '', 'also with the whole path in it');
  git(old, 'switch', '-q', 'theirs');
  check(!fs.existsSync(ran), "then a branch's hooks don't run there either");

  const own = repository('own');
  const hook = path.join(own, '.git/hooks/commit-msg');
  fs.mkdirSync(path.dirname(hook), { recursive: true });
  fs.writeFileSync(hook, '#!/bin/sh\n# mine\n', { mode: 0o755 });
  check(install(own).status !== 0 && fs.readFileSync(hook, 'utf8').includes('# mine'), "a commit-msg hook of the user's own stays");
  fs.rmSync(hook);
  git(own, 'config', 'core.hooksPath', '/somewhere/else');
  check(install(own).status !== 0 && setting(own) === '/somewhere/else', 'and so does a hooks folder of their own, with a word about it');
} finally {
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed` : '\nall passed');
process.exit(failures.length ? 1 : 0);
