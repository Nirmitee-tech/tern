import { execFile } from 'node:child_process';

export interface ExecResult {
  ok: boolean;
  stdout: string;
  stderr: string;
  code: number | null;
}

/** Run a program without a shell. Never rejects; check `ok`. */
export function run(
  file: string,
  args: string[],
  opts: { cwd?: string; timeoutMs?: number; maxBuffer?: number; env?: NodeJS.ProcessEnv } = {},
): Promise<ExecResult> {
  return new Promise((resolve) => {
    execFile(
      file,
      args,
      {
        cwd: opts.cwd,
        timeout: opts.timeoutMs ?? 10_000,
        maxBuffer: opts.maxBuffer ?? 32 * 1024 * 1024,
        env: opts.env ?? process.env,
        encoding: 'utf8',
      },
      (err, stdout, stderr) => {
        const errCode = (err as { code?: unknown } | null)?.code;
        const code = err ? (typeof errCode === 'number' ? errCode : null) : 0;
        resolve({ ok: !err, stdout: stdout ?? '', stderr: stderr ?? '', code });
      },
    );
  });
}

/**
 * Apps opened from Finder get a minimal PATH. Add the usual install locations so `git` from
 * Homebrew is found before the Xcode shim.
 */
export function widenPath() {
  const current = (process.env.PATH ?? '').split(':').filter(Boolean);
  const front = ['/opt/homebrew/bin', '/opt/homebrew/sbin', '/usr/local/bin'].filter((p) => !current.includes(p));
  const back = ['/usr/bin', '/bin', '/usr/sbin', '/sbin'].filter((p) => !current.includes(p));
  process.env.PATH = [...front, ...current, ...back].join(':');
}
