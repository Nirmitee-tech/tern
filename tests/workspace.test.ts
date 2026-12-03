import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createWorkspace, normalizeState, normalizeWorkspace, sortRecent, timeAgo } from '../src/shared/workspace.ts';

test('createWorkspace starts with one terminal in the folder, named after it', () => {
  const w = createWorkspace('/Users/me/code/api', 1000);
  assert.equal(w.name, 'api');
  assert.equal(w.folder, '/Users/me/code/api');
  assert.equal(w.terminals.length, 1);
  assert.equal(w.terminals[0].cwd, '/Users/me/code/api');
  assert.equal(w.activeTerminalId, w.terminals[0].id);
  assert.equal(w.lastOpenedAt, 1000);
});

test('normalizeWorkspace repairs bad fields', () => {
  const w = normalizeWorkspace({
    id: 'w1',
    name: '  ',
    terminals: [{ id: 't1', cwd: '/x/proj' }, { id: 5 }, null, { id: 't2', cwd: '/y', title: '' }],
    activeTerminalId: 'nope',
    openFiles: ['/x/proj/a.ts', 7],
    activeFile: '/other',
    layout: { panel: 'weird', panelWidth: 99999, railWidth: 'x', editorFraction: 0.5 },
    bounds: { x: 1, y: 2, width: 'w' },
  });
  assert.ok(w);
  assert.equal(w.name, 'proj');
  assert.equal(w.folder, '/x/proj', 'older saves without a folder use the first terminal');
  assert.deepEqual(w.terminals, [
    { id: 't1', cwd: '/x/proj' },
    { id: 't2', cwd: '/y' },
  ]);
  assert.equal(w.activeTerminalId, 't1');
  assert.deepEqual(w.openFiles, ['/x/proj/a.ts']);
  assert.equal(w.activeFile, '/x/proj/a.ts');
  assert.equal(w.layout.panel, null);
  assert.equal(w.layout.panelWidth, 700);
  assert.equal(w.layout.railWidth, 220);
  assert.equal(w.bounds, undefined);
});

test('normalizeWorkspace rejects entries without an id', () => {
  assert.equal(normalizeWorkspace({ name: 'x' }), null);
  assert.equal(normalizeWorkspace('x'), null);
});

test('normalizeState drops open windows for unknown workspaces', () => {
  const s = normalizeState({ workspaces: [{ id: 'a', terminals: [] }], openWindows: ['a', 'b', 3] });
  assert.deepEqual(s.openWindows, ['a']);
  assert.equal(normalizeState(null).workspaces.length, 0);
});

test('sortRecent puts the most recently opened first', () => {
  const a = { ...createWorkspace('/a'), lastOpenedAt: 1 };
  const b = { ...createWorkspace('/b'), lastOpenedAt: 3 };
  const c = { ...createWorkspace('/c'), lastOpenedAt: 2 };
  assert.deepEqual(sortRecent([a, b, c]).map((w) => w.name), ['b', 'c', 'a']);
});

test('timeAgo', () => {
  const now = 1_000_000_000_000;
  assert.equal(timeAgo(now - 10_000, now), 'just now');
  assert.equal(timeAgo(now - 60_000, now), '1 minute ago');
  assert.equal(timeAgo(now - 5 * 60_000, now), '5 minutes ago');
  assert.equal(timeAgo(now - 3 * 3600_000, now), '3 hours ago');
  assert.equal(timeAgo(now - 26 * 3600_000, now), 'yesterday');
  assert.equal(timeAgo(now - 5 * 86400_000, now), '5 days ago');
});

test('normalizeWorkspace keeps the folder when no terminals are left', () => {
  const w = normalizeWorkspace({ id: 'w', name: 'api', folder: '/code/api', terminals: [] });
  assert.ok(w);
  assert.equal(w.folder, '/code/api');
  assert.deepEqual(w.terminals, []);
});
