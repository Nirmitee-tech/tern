import fs from 'node:fs/promises';
import path from 'node:path';
import type { DirEntry, FileContent, WriteResult } from '../shared/types.ts';

const HIDDEN = new Set(['.git', '.DS_Store']);
const MAX_TEXT = 10 * 1024 * 1024;
const MAX_IMAGE = 25 * 1024 * 1024;
const IMAGE_TYPES: Record<string, string> = {
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
  '.ico': 'image/x-icon',
  '.bmp': 'image/bmp',
  '.avif': 'image/avif',
};

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

export async function readDir(dir: string): Promise<DirEntry[]> {
  const entries = await fs.readdir(dir, { withFileTypes: true });
  const out: DirEntry[] = [];
  await Promise.all(
    entries.map(async (e) => {
      if (HIDDEN.has(e.name)) return;
      const full = path.join(dir, e.name);
      let isDir = e.isDirectory();
      const isSymlink = e.isSymbolicLink();
      if (isSymlink) {
        try {
          isDir = (await fs.stat(full)).isDirectory();
        } catch {
          isDir = false; // broken link
        }
      }
      out.push({ name: e.name, path: full, isDir, isSymlink });
    }),
  );
  out.sort((a, b) => (a.isDir === b.isDir ? collator.compare(a.name, b.name) : a.isDir ? -1 : 1));
  return out;
}

function looksBinary(buf: Buffer): boolean {
  const n = Math.min(buf.length, 8000);
  for (let i = 0; i < n; i++) if (buf[i] === 0) return true;
  return false;
}

export async function readFile(file: string): Promise<FileContent> {
  let st;
  try {
    st = await fs.stat(file);
  } catch {
    return { kind: 'missing' };
  }
  if (!st.isFile()) return { kind: 'missing' };
  const ext = path.extname(file).toLowerCase();
  const mime = IMAGE_TYPES[ext];
  if (mime) {
    if (st.size > MAX_IMAGE) return { kind: 'tooLarge', size: st.size, mtimeMs: st.mtimeMs };
    const buf = await fs.readFile(file);
    return { kind: 'image', dataUrl: `data:${mime};base64,${buf.toString('base64')}`, size: st.size, mtimeMs: st.mtimeMs };
  }
  if (st.size > MAX_TEXT) return { kind: 'tooLarge', size: st.size, mtimeMs: st.mtimeMs };
  const buf = await fs.readFile(file);
  if (looksBinary(buf)) return { kind: 'binary', size: st.size, mtimeMs: st.mtimeMs };
  let content: string;
  try {
    // Strict decoding: a file in another encoding would be damaged if it were edited and saved as UTF-8.
    // ignoreBOM keeps a leading byte-order mark in the text, so saving writes it back.
    content = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(buf);
  } catch {
    return { kind: 'notUtf8', size: st.size, mtimeMs: st.mtimeMs };
  }
  return { kind: 'text', content, size: st.size, mtimeMs: st.mtimeMs };
}

/**
 * Save a file. Unless `force` is set, nothing is written when the file changed on disk since it
 * was read (`expected` is the modification time then), or when `expected` is 'absent' and the
 * file has since been created by something else.
 */
export async function writeFile(
  file: string,
  content: string,
  expected: number | 'absent' | null,
  force: boolean,
): Promise<WriteResult> {
  try {
    if (!force && expected === 'absent') {
      try {
        await fs.writeFile(file, content, { encoding: 'utf8', flag: 'wx' });
      } catch (err) {
        if ((err as NodeJS.ErrnoException).code !== 'EEXIST') throw err;
        const st = await fs.stat(file);
        return { ok: false, reason: 'changedOnDisk', mtimeMs: st.mtimeMs };
      }
      return { ok: true, mtimeMs: (await fs.stat(file)).mtimeMs };
    }
    const expectedMtimeMs = typeof expected === 'number' ? expected : null;
    if (!force && expectedMtimeMs !== null) {
      try {
        const st = await fs.stat(file);
        if (Math.abs(st.mtimeMs - expectedMtimeMs) > 1) {
          return { ok: false, reason: 'changedOnDisk', mtimeMs: st.mtimeMs };
        }
      } catch {
        /* deleted on disk: writing recreates it */
      }
    }
    await fs.writeFile(file, content, 'utf8');
    const st = await fs.stat(file);
    return { ok: true, mtimeMs: st.mtimeMs };
  } catch (err) {
    return { ok: false, reason: 'error', message: (err as Error).message };
  }
}

export async function statMany(files: string[]): Promise<Record<string, number | null>> {
  const out: Record<string, number | null> = {};
  await Promise.all(
    files.map(async (f) => {
      try {
        const st = await fs.stat(f);
        out[f] = st.isFile() ? st.mtimeMs : null;
      } catch {
        out[f] = null;
      }
    }),
  );
  return out;
}

/** Which of `paths` exist, and whether each is a folder. */
export async function existsMany(paths: string[]): Promise<Record<string, 'file' | 'dir' | null>> {
  const out: Record<string, 'file' | 'dir' | null> = {};
  await Promise.all(
    paths.slice(0, 200).map(async (p) => {
      try {
        const st = await fs.stat(p);
        out[p] = st.isDirectory() ? 'dir' : 'file';
      } catch {
        out[p] = null;
      }
    }),
  );
  return out;
}
