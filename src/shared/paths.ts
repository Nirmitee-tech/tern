// Path helpers that work on POSIX-style absolute paths. No Node imports, so the renderer can use them.

export function basename(p: string): string {
  const trimmed = p.length > 1 ? p.replace(/\/+$/, '') : p;
  if (trimmed === '/') return '/';
  const i = trimmed.lastIndexOf('/');
  return i === -1 ? trimmed : trimmed.slice(i + 1);
}

export function dirname(p: string): string {
  const trimmed = p.length > 1 ? p.replace(/\/+$/, '') : p;
  const i = trimmed.lastIndexOf('/');
  if (i <= 0) return '/';
  return trimmed.slice(0, i);
}

/** Replace the home folder prefix with `~`. */
export function tildify(p: string, home: string): string {
  if (!home) return p;
  if (p === home) return '~';
  if (p.startsWith(home + '/')) return '~' + p.slice(home.length);
  return p;
}

/** Shorten every folder except the last two to its first letter: ~/D/C/terminal/src. */
export function abbreviatePath(p: string, home: string, keep = 2): string {
  const t = tildify(p, home);
  const parts = t.split('/');
  if (parts.length <= keep + 1) return t;
  const head = parts.slice(0, parts.length - keep).map((s, i) => {
    if (i === 0 && (s === '~' || s === '')) return s;
    return s.startsWith('.') ? s.slice(0, 2) : s.slice(0, 1);
  });
  return [...head, ...parts.slice(parts.length - keep)].join('/');
}

/** Resolve `target` against `base`, handling `~`, `.` and `..`. */
export function resolvePath(base: string, target: string, home: string): string {
  let p = target;
  if (p === '~') p = home;
  else if (p.startsWith('~/')) p = home + p.slice(1);
  else if (!p.startsWith('/')) p = (base.endsWith('/') ? base : base + '/') + p;
  const out: string[] = [];
  for (const seg of p.split('/')) {
    if (seg === '' || seg === '.') continue;
    if (seg === '..') out.pop();
    else out.push(seg);
  }
  return '/' + out.join('/');
}

/** Path of `p` relative to `root`, or null when `p` is outside `root`. */
export function relativeTo(root: string, p: string): string | null {
  if (p === root) return '';
  const prefix = root.endsWith('/') ? root : root + '/';
  return p.startsWith(prefix) ? p.slice(prefix.length) : null;
}

/** Parse the `n<path>` line from `lsof -Fn` output. */
export function parseLsofCwd(output: string): string | null {
  for (const line of output.split('\n')) {
    if (line.startsWith('n')) return line.slice(1);
  }
  return null;
}

export interface PathLinkMatch {
  text: string;
  path: string;
  line?: number;
  column?: number;
  start: number;
}

const TOKEN = /[^\s'"`<>|;]+/g;
const POSITION = /:(\d+)(?::(\d+))?:?$|\((\d+),\s?(\d+)\)$/;

/** Find tokens in a terminal line that may be file paths. Existence is checked by the caller. */
export function findPathCandidates(line: string): PathLinkMatch[] {
  const out: PathLinkMatch[] = [];
  TOKEN.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = TOKEN.exec(line))) {
    let text = m[0];
    let start = m.index;
    if (text.includes('://')) continue; // URLs are handled by the web links addon.
    // Strip wrapping punctuation, keeping a trailing "(line,col)" position.
    while (text.length && '([{'.includes(text[0])) {
      text = text.slice(1);
      start++;
    }
    while (text.length && /[,.:;)\]}]$/.test(text) && !/\(\d+,\s?\d+\)$/.test(text)) text = text.slice(0, -1);
    if (!text) continue;
    let pathPart = text;
    let lineNo: number | undefined;
    let col: number | undefined;
    const pos = POSITION.exec(text);
    if (pos) {
      pathPart = text.slice(0, pos.index);
      lineNo = Number(pos[1] ?? pos[3]);
      const c = pos[2] ?? pos[4];
      col = c ? Number(c) : undefined;
    }
    const hasSlash = pathPart.includes('/');
    const hasExt = /[^./]\.[A-Za-z][A-Za-z0-9_-]*$/.test(pathPart);
    if (!hasSlash && !hasExt) continue;
    if (pathPart.length < 2 || /^[./~]+$/.test(pathPart)) continue;
    out.push({ text, path: pathPart, line: lineNo, column: col, start });
  }
  return out;
}
