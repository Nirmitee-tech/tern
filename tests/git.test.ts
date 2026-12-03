import { test } from 'node:test';
import assert from 'node:assert/strict';
import { groupGitFiles, parsePorcelainV2 } from '../src/shared/git.ts';

const NUL = '\0';

test('parses branch headers', () => {
  const out = [
    '# branch.oid 1234567890abcdef',
    '# branch.head main',
    '# branch.upstream origin/main',
    '# branch.ab +2 -3',
    '',
  ].join(NUL);
  const s = parsePorcelainV2(out, '/repo');
  assert.equal(s.root, '/repo');
  assert.equal(s.branch, 'main');
  assert.equal(s.detached, false);
  assert.equal(s.commit, '1234567890abcdef');
  assert.equal(s.upstream, 'origin/main');
  assert.equal(s.ahead, 2);
  assert.equal(s.behind, 3);
  assert.deepEqual(s.files, []);
});

test('handles detached head and initial commit', () => {
  const s = parsePorcelainV2(['# branch.oid (initial)', '# branch.head (detached)', ''].join(NUL), '/r');
  assert.equal(s.commit, null);
  assert.equal(s.branch, null);
  assert.equal(s.detached, true);
});

test('parses ordinary, renamed, conflict and untracked entries, including spaces in paths', () => {
  const out = [
    '# branch.head main',
    '1 .M N... 100644 100644 100644 abc abc src/app file.ts',
    '1 A. N... 000000 100644 100644 000 abc new.txt',
    '2 R. N... 100644 100644 100644 abc abc R100 docs/new name.md',
    'docs/old name.md',
    'u UU N... 100644 100644 100644 100644 a b c conflicted.ts',
    '? untracked dir/file.txt',
    '! ignored.log',
    '',
  ].join(NUL);
  const s = parsePorcelainV2(out, '/r');
  assert.deepEqual(s.files, [
    { path: 'src/app file.ts', index: '.', worktree: 'M', kind: 'tracked' },
    { path: 'new.txt', index: 'A', worktree: '.', kind: 'tracked' },
    { path: 'docs/new name.md', origPath: 'docs/old name.md', index: 'R', worktree: '.', kind: 'tracked' },
    { path: 'conflicted.ts', index: 'U', worktree: 'U', kind: 'conflict' },
    { path: 'untracked dir/file.txt', index: '?', worktree: '?', kind: 'untracked' },
  ]);
});

test('groups files; a file staged and changed appears in both groups', () => {
  const s = parsePorcelainV2(
    [
      '1 MM N... 100644 100644 100644 a b both.ts',
      '1 .D N... 100644 100644 000000 a b gone.ts',
      '1 A. N... 000000 100644 100644 0 b added.ts',
      '? zz.txt',
      '? aa.txt',
      'u AA N... 1 1 1 1 a b c c.ts',
      '',
    ].join(NUL),
    '/r',
  );
  const g = groupGitFiles(s.files);
  assert.deepEqual(g.staged.map((f) => f.path), ['added.ts', 'both.ts']);
  assert.deepEqual(g.changes.map((f) => f.path), ['both.ts', 'gone.ts']);
  assert.deepEqual(g.untracked.map((f) => f.path), ['aa.txt', 'zz.txt']);
  assert.deepEqual(g.conflicts.map((f) => f.path), ['c.ts']);
});
