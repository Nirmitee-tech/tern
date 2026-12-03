import { parsePorcelainV2 } from '../shared/git.ts';
import type { GitStatus } from '../shared/types.ts';
import { run } from './exec.ts';

// Read-only git calls must not take the index lock, or they can break commits running in a terminal.
const env = () => ({ ...process.env, GIT_OPTIONAL_LOCKS: '0', LC_ALL: 'C' });

export async function gitRoot(cwd: string): Promise<string | null> {
  const r = await run('git', ['-C', cwd, 'rev-parse', '--show-toplevel'], { env: env(), timeoutMs: 5000 });
  return r.ok ? r.stdout.trim() || null : null;
}

/** Repository root and branch (or short commit when detached) for a folder, in one git call. */
export async function gitHead(cwd: string): Promise<{ root: string | null; branch: string | null }> {
  const r = await run('git', ['-C', cwd, 'rev-parse', '--show-toplevel', '--abbrev-ref', 'HEAD'], {
    env: env(),
    timeoutMs: 3000,
  });
  const lines = r.stdout.split('\n').map((l) => l.trim());
  const root = lines[0] && lines[0].startsWith('/') ? lines[0] : null;
  if (!root) return { root: null, branch: null };
  // A new repository has no HEAD yet, which makes rev-parse fail after printing the root.
  if (!r.ok) return { root, branch: null };
  const name = lines[1] ?? '';
  if (name && name !== 'HEAD') return { root, branch: name };
  const sha = await run('git', ['-C', cwd, 'rev-parse', '--short', 'HEAD'], { env: env(), timeoutMs: 3000 });
  return { root, branch: sha.ok ? sha.stdout.trim() : null };
}

export async function gitStatus(cwd: string): Promise<GitStatus | null> {
  const root = await gitRoot(cwd);
  if (!root) return null;
  const r = await run(
    'git',
    ['-C', root, 'status', '--porcelain=v2', '--branch', '-z', '--untracked-files=all'],
    { env: env(), timeoutMs: 20_000 },
  );
  if (!r.ok) return null;
  return parsePorcelainV2(r.stdout, root);
}

/**
 * Contents of `relPath` at a revision: 'HEAD' for the last commit, '' for the staged copy.
 * Returns null when the file does not exist there (for example, a newly added file).
 */
export async function gitShow(root: string, rev: string, relPath: string): Promise<string | null> {
  if (rev !== 'HEAD' && rev !== '') return null;
  const r = await run('git', ['-C', root, 'show', `${rev}:${relPath}`], {
    env: env(),
    timeoutMs: 10_000,
    maxBuffer: 64 * 1024 * 1024,
  });
  return r.ok ? r.stdout : null;
}
