import fs from 'node:fs';
import os from 'node:os';
import type { WebContents } from 'electron';
import * as nodePty from 'node-pty';
import { basename, parseLsofCwd } from '../shared/paths.ts';
import type { PtyCreateResult, PtyInfo } from '../shared/types.ts';
import { newId } from '../shared/workspace.ts';
import { run } from './exec.ts';
import { gitHead } from './git.ts';

interface Session {
  id: string;
  pty: nodePty.IPty;
  owner: WebContents;
  shellName: string;
  info: PtyInfo;
  outBuf: string;
  flushTimer: NodeJS.Timeout | null;
  infoTimer: NodeJS.Timeout | null;
  lastInfoAt: number;
  checking: boolean;
  disposed: boolean;
}

const sessions = new Map<string, Session>();
let cliDir: string | null = null;
let appVersion = '0.0.0';

export function configurePty(opts: { cliDir: string | null; version: string }) {
  cliDir = opts.cliDir;
  appVersion = opts.version;
}

function defaultShell(): string {
  const candidates = [process.env.SHELL, safeUserShell(), '/bin/zsh', '/bin/bash'];
  for (const c of candidates) if (c && fs.existsSync(c)) return c;
  return '/bin/sh';
}

function safeUserShell(): string | undefined {
  try {
    return os.userInfo().shell ?? undefined;
  } catch {
    return undefined;
  }
}

function shellEnv(): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (v === undefined) continue;
    // Variables from npm, Electron or another editor's terminal would confuse tools run in the shell.
    if (/^(npm_|ELECTRON_|VSCODE_|INIT_CWD$|CHROME_DESKTOP$|ORIGINAL_XDG_CURRENT_DESKTOP$)/.test(k)) continue;
    env[k] = v;
  }
  env.TERM = 'xterm-256color';
  env.COLORTERM = 'truecolor';
  env.TERM_PROGRAM = 'Tern';
  env.TERM_PROGRAM_VERSION = appVersion;
  if (!env.LANG) env.LANG = 'en_US.UTF-8';
  if (cliDir) env.PATH = `${env.PATH ?? '/usr/bin:/bin'}:${cliDir}`;
  return env;
}

function send(s: Session, channel: string, ...args: unknown[]) {
  if (!s.owner.isDestroyed()) s.owner.send(channel, ...args);
}

function flush(s: Session) {
  if (s.flushTimer) {
    clearTimeout(s.flushTimer);
    s.flushTimer = null;
  }
  if (!s.outBuf) return;
  send(s, 'pty:data', s.id, s.outBuf);
  s.outBuf = '';
}

async function cwdOf(pid: number): Promise<string | null> {
  const r = await run('/usr/sbin/lsof', ['-a', '-p', String(pid), '-d', 'cwd', '-Fn'], { timeoutMs: 3000 });
  return r.ok ? parseLsofCwd(r.stdout) : null;
}

async function refreshInfo(s: Session) {
  if (s.checking || s.disposed) return;
  s.checking = true;
  s.lastInfoAt = Date.now();
  try {
    const cwd = (await cwdOf(s.pty.pid)) ?? s.info.cwd;
    let proc: string | null = null;
    try {
      const name = s.pty.process;
      const clean = name ? basename(name).replace(/^-/, '') : '';
      proc = clean && clean !== s.shellName ? clean : null;
    } catch {
      proc = null;
    }
    const { root, branch } = await gitHead(cwd);
    if (s.disposed) return;
    const next: PtyInfo = { id: s.id, cwd, process: proc, root, branch };
    const prev = s.info;
    s.info = next;
    if (prev.cwd !== next.cwd || prev.process !== next.process || prev.branch !== next.branch || prev.root !== next.root) {
      send(s, 'pty:info', next);
    }
  } finally {
    s.checking = false;
  }
}

/** Check the folder, running program and branch once output goes quiet, at most every 1.2s. */
function scheduleInfo(s: Session, delay = 300) {
  if (s.infoTimer) clearTimeout(s.infoTimer);
  const wait = Math.max(delay, 1200 - (Date.now() - s.lastInfoAt));
  s.infoTimer = setTimeout(() => {
    s.infoTimer = null;
    void refreshInfo(s);
  }, wait);
}

export function createPty(owner: WebContents, opts: { cwd: string; cols: number; rows: number }): PtyCreateResult {
  const shell = defaultShell();
  let cwd = opts.cwd;
  let missingCwd: string | undefined;
  try {
    if (!fs.statSync(cwd).isDirectory()) throw new Error('not a folder');
  } catch {
    missingCwd = cwd;
    cwd = os.homedir();
  }
  const cols = Math.max(2, Math.floor(opts.cols) || 80);
  const rows = Math.max(1, Math.floor(opts.rows) || 24);
  const p = nodePty.spawn(shell, ['-l'], { name: 'xterm-256color', cols, rows, cwd, env: shellEnv() });
  const id = newId();
  const s: Session = {
    id,
    pty: p,
    owner,
    shellName: basename(shell),
    info: { id, cwd, process: null, root: null, branch: null },
    outBuf: '',
    flushTimer: null,
    infoTimer: null,
    lastInfoAt: 0,
    checking: false,
    disposed: false,
  };
  sessions.set(id, s);
  p.onData((data) => {
    s.outBuf += data;
    if (s.outBuf.length > 128 * 1024) flush(s);
    else if (!s.flushTimer) s.flushTimer = setTimeout(() => flush(s), 4);
    scheduleInfo(s);
  });
  p.onExit(({ exitCode }) => {
    // A shell we ended on purpose (closing a tab, window or the app) is not reported, so the
    // renderer never drops it from the saved workspace by mistake.
    const endedByUs = s.disposed;
    flush(s);
    dispose(s);
    if (!endedByUs) send(s, 'pty:exit', id, exitCode);
  });
  scheduleInfo(s, 600);
  return { id, cwd, missingCwd, shell };
}

function dispose(s: Session) {
  if (s.disposed) return;
  s.disposed = true;
  if (s.flushTimer) clearTimeout(s.flushTimer);
  if (s.infoTimer) clearTimeout(s.infoTimer);
  sessions.delete(s.id);
}

function owned(owner: WebContents, id: string): Session | undefined {
  const s = sessions.get(id);
  return s && s.owner === owner ? s : undefined;
}

export function writePty(owner: WebContents, id: string, data: string) {
  owned(owner, id)?.pty.write(data);
}

export function resizePty(owner: WebContents, id: string, cols: number, rows: number) {
  const s = owned(owner, id);
  if (!s) return;
  try {
    s.pty.resize(Math.max(2, Math.floor(cols)), Math.max(1, Math.floor(rows)));
  } catch {
    /* the process may have just exited */
  }
}

export function killPty(owner: WebContents, id: string) {
  const s = owned(owner, id);
  if (!s) return;
  dispose(s);
  try {
    s.pty.kill();
  } catch {
    /* already gone */
  }
}

export async function ptyInfo(owner: WebContents, id: string): Promise<PtyInfo | null> {
  const s = owned(owner, id);
  if (!s) return null;
  await refreshInfo(s);
  return s.info;
}

export function killAllFor(owner: WebContents) {
  for (const s of [...sessions.values()]) if (s.owner === owner) killPty(owner, s.id);
}

export function killAll() {
  for (const s of [...sessions.values()]) killPty(s.owner, s.id);
}
