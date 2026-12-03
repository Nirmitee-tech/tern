import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  abbreviatePath,
  basename,
  dirname,
  findPathCandidates,
  parseLsofCwd,
  relativeTo,
  resolvePath,
  tildify,
} from '../src/shared/paths.ts';

const HOME = '/Users/me';

test('basename and dirname', () => {
  assert.equal(basename('/a/b/c'), 'c');
  assert.equal(basename('/a/b/c/'), 'c');
  assert.equal(basename('/'), '/');
  assert.equal(dirname('/a/b/c'), '/a/b');
  assert.equal(dirname('/a'), '/');
});

test('tildify', () => {
  assert.equal(tildify('/Users/me', HOME), '~');
  assert.equal(tildify('/Users/me/code', HOME), '~/code');
  assert.equal(tildify('/Users/meow', HOME), '/Users/meow');
  assert.equal(tildify('/tmp', HOME), '/tmp');
});

test('abbreviatePath keeps the last two folders whole', () => {
  assert.equal(abbreviatePath('/Users/me/Developer/Contribute/terminal/src', HOME), '~/D/C/terminal/src');
  assert.equal(abbreviatePath('/Users/me/code', HOME), '~/code');
  assert.equal(abbreviatePath('/Users/me/.config/nvim/lua', HOME), '~/.c/nvim/lua');
  assert.equal(abbreviatePath('/usr/local/lib/node', HOME), '/u/l/lib/node');
});

test('resolvePath', () => {
  assert.equal(resolvePath('/a/b', 'c.txt', HOME), '/a/b/c.txt');
  assert.equal(resolvePath('/a/b', './c.txt', HOME), '/a/b/c.txt');
  assert.equal(resolvePath('/a/b', '../c.txt', HOME), '/a/c.txt');
  assert.equal(resolvePath('/a/b', '/x/y', HOME), '/x/y');
  assert.equal(resolvePath('/a/b', '~/x', HOME), '/Users/me/x');
  assert.equal(resolvePath('/a/b', '~', HOME), '/Users/me');
});

test('relativeTo', () => {
  assert.equal(relativeTo('/r', '/r/a/b'), 'a/b');
  assert.equal(relativeTo('/r', '/r'), '');
  assert.equal(relativeTo('/r', '/rr/a'), null);
});

test('parseLsofCwd', () => {
  assert.equal(parseLsofCwd('p123\nfcwd\nn/Users/me/my project\n'), '/Users/me/my project');
  assert.equal(parseLsofCwd(''), null);
});

test('findPathCandidates finds paths with line and column', () => {
  const found = findPathCandidates('error in src/app.ts:12:5 and ./lib/util.js(3,4) see README.md.');
  assert.deepEqual(
    found.map((f) => [f.path, f.line, f.column]),
    [
      ['src/app.ts', 12, 5],
      ['./lib/util.js', 3, 4],
      ['README.md', undefined, undefined],
    ],
  );
});

test('findPathCandidates finds absolute and home paths', () => {
  const found = findPathCandidates('open /etc/hosts or ~/notes/todo.md');
  assert.deepEqual(
    found.map((f) => f.path),
    ['/etc/hosts', '~/notes/todo.md'],
  );
});

test('findPathCandidates skips plain words, version numbers and URLs', () => {
  const found = findPathCandidates('hello world v1.2.3 1.2.3 https://example.com/a/b.html done');
  assert.deepEqual(found.map((f) => f.path), []);
});

test('findPathCandidates reports correct start offsets', () => {
  const line = 'M  src/x.ts';
  const [f] = findPathCandidates(line);
  assert.equal(line.slice(f.start, f.start + f.text.length), 'src/x.ts');
});
