import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { readFile, writeFile } from '../src/main/files.ts';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tern-files-'));
const p = (name: string) => path.join(dir, name);

test('reads UTF-8 text and keeps a byte-order mark so saving writes it back', async () => {
  fs.writeFileSync(p('bom.txt'), Buffer.from([0xef, 0xbb, 0xbf, 0x68, 0x69]));
  const c = await readFile(p('bom.txt'));
  assert.equal(c.kind, 'text');
  if (c.kind !== 'text') return;
  assert.equal(c.content, '﻿hi');
  const r = await writeFile(p('bom.txt'), c.content, c.mtimeMs, false);
  assert.equal(r.ok, true);
  assert.deepEqual([...fs.readFileSync(p('bom.txt'))], [0xef, 0xbb, 0xbf, 0x68, 0x69]);
});

test('refuses to open text in other encodings for editing', async () => {
  fs.writeFileSync(p('latin1.txt'), Buffer.from([0x63, 0x61, 0x66, 0xe9])); // "café" in Latin-1
  assert.equal((await readFile(p('latin1.txt'))).kind, 'notUtf8');
});

test('detects binary files and missing files', async () => {
  fs.writeFileSync(p('bin.dat'), Buffer.from([1, 0, 2, 3]));
  assert.equal((await readFile(p('bin.dat'))).kind, 'binary');
  assert.equal((await readFile(p('nope.txt'))).kind, 'missing');
});

test('does not overwrite a file changed on disk since it was read, unless forced', async () => {
  fs.writeFileSync(p('a.txt'), 'one');
  const c = await readFile(p('a.txt'));
  assert.equal(c.kind, 'text');
  if (c.kind !== 'text') return;
  const later = new Date(Date.now() + 5000);
  fs.writeFileSync(p('a.txt'), 'two');
  fs.utimesSync(p('a.txt'), later, later);
  const r = await writeFile(p('a.txt'), 'mine', c.mtimeMs, false);
  assert.equal(r.ok, false);
  assert.equal(fs.readFileSync(p('a.txt'), 'utf8'), 'two');
  assert.equal((await writeFile(p('a.txt'), 'mine', c.mtimeMs, true)).ok, true);
  assert.equal(fs.readFileSync(p('a.txt'), 'utf8'), 'mine');
});

test('a new file is created, but never replaces one that appeared meanwhile', async () => {
  assert.equal((await writeFile(p('new.txt'), 'hello', 'absent', false)).ok, true);
  assert.equal(fs.readFileSync(p('new.txt'), 'utf8'), 'hello');
  const r = await writeFile(p('new.txt'), 'other', 'absent', false);
  assert.equal(r.ok, false);
  assert.equal(fs.readFileSync(p('new.txt'), 'utf8'), 'hello');
});

test.after(() => fs.rmSync(dir, { recursive: true, force: true }));
