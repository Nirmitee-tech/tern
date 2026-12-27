#!/usr/bin/env node
// Installs Tern's commit hook in your clone, once:
//
//   node scripts/install-hooks.mjs
//
// It copies .githooks/commit-msg and the scripts it uses into the clone's own .git/hooks. Pointing git at .githooks
// instead (core.hooksPath, the setup before) had git run whatever hooks the checked-out branch holds, so looking at a
// pull request could run its author's code; that setting is taken out here. Run it again when the hook changed.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const git = (...args) => {
  try {
    return execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  } catch {
    return '';
  }
};
const stop = (text) => {
  console.error(text);
  process.exit(1);
};

const shared = git('rev-parse', '--git-common-dir');
if (!shared) stop('This is not a git clone of Tern.');
const hooks = path.resolve(root, shared, 'hooks');

// The old setup, in this clone's settings: relative, or the whole path to a checkout's folder.
if (path.basename(git('config', '--local', 'core.hooksPath')) === '.githooks') git('config', '--local', '--unset-all', 'core.hooksPath');
const elsewhere = git('config', 'core.hooksPath');
if (elsewhere) stop(`Your git takes hooks from ${elsewhere} (core.hooksPath), so one in this clone wouldn't run. Nothing was installed.`);

const hook = path.join(hooks, 'commit-msg');
const ours = path.join(hooks, 'tern');
if (fs.existsSync(hook) && !fs.existsSync(ours)) stop(`${hook} is a hook of your own, so it was left as it is. Nothing was installed.`);

fs.mkdirSync(ours, { recursive: true });
for (const script of ['check-commits.mjs', 'ai-attribution.mjs']) fs.copyFileSync(path.join(root, 'scripts', script), path.join(ours, script));
fs.copyFileSync(path.join(root, '.githooks/commit-msg'), hook);
fs.chmodSync(hook, 0o755);
console.log(`Installed ${hook}: it removes AI attribution from your commits.`);
