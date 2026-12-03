import type { GitCode, GitFile, GitStatus } from './types.ts';

const CODES = new Set(['.', 'M', 'T', 'A', 'D', 'R', 'C', 'U', '?']);

function code(ch: string | undefined): GitCode {
  return ch && CODES.has(ch) ? (ch as GitCode) : '.';
}

/** Join the space-separated fields from `start` on, since paths may contain spaces. */
function rest(fields: string[], start: number): string {
  return fields.slice(start).join(' ');
}

/**
 * Parse `git status --porcelain=v2 --branch -z` output.
 * Records are NUL-separated; a rename/copy record ('2') is followed by its original path.
 */
export function parsePorcelainV2(output: string, root: string): GitStatus {
  const status: GitStatus = {
    root,
    branch: null,
    detached: false,
    commit: null,
    upstream: null,
    ahead: 0,
    behind: 0,
    files: [],
  };
  const records = output.split('\0');
  for (let i = 0; i < records.length; i++) {
    const rec = records[i];
    if (!rec) continue;
    if (rec.startsWith('# ')) {
      const [, key, ...vals] = rec.split(' ');
      const val = vals.join(' ');
      if (key === 'branch.oid') status.commit = val === '(initial)' ? null : val;
      else if (key === 'branch.head') {
        if (val === '(detached)') status.detached = true;
        else status.branch = val;
      } else if (key === 'branch.upstream') status.upstream = val;
      else if (key === 'branch.ab') {
        const m = /^\+(\d+) -(\d+)$/.exec(val);
        if (m) {
          status.ahead = Number(m[1]);
          status.behind = Number(m[2]);
        }
      }
      continue;
    }
    const fields = rec.split(' ');
    switch (rec[0]) {
      case '1': {
        const xy = fields[1] ?? '..';
        status.files.push({ path: rest(fields, 8), index: code(xy[0]), worktree: code(xy[1]), kind: 'tracked' });
        break;
      }
      case '2': {
        const xy = fields[1] ?? '..';
        const origPath = records[i + 1];
        i++;
        status.files.push({
          path: rest(fields, 9),
          origPath,
          index: code(xy[0]),
          worktree: code(xy[1]),
          kind: 'tracked',
        });
        break;
      }
      case 'u': {
        const xy = fields[1] ?? 'UU';
        status.files.push({ path: rest(fields, 10), index: code(xy[0]), worktree: code(xy[1]), kind: 'conflict' });
        break;
      }
      case '?':
        status.files.push({ path: rec.slice(2), index: '?', worktree: '?', kind: 'untracked' });
        break;
      default:
        // '!' (ignored) and anything unknown are skipped.
        break;
    }
  }
  return status;
}

export interface GitGroups {
  conflicts: GitFile[];
  staged: GitFile[];
  changes: GitFile[];
  untracked: GitFile[];
}

/** Split files into the sections shown in the git panel. A file can be both staged and changed. */
export function groupGitFiles(files: GitFile[]): GitGroups {
  const groups: GitGroups = { conflicts: [], staged: [], changes: [], untracked: [] };
  const byPath = (a: GitFile, b: GitFile) => a.path.localeCompare(b.path);
  for (const f of files) {
    if (f.kind === 'conflict') groups.conflicts.push(f);
    else if (f.kind === 'untracked') groups.untracked.push(f);
    else {
      if (f.index !== '.') groups.staged.push(f);
      if (f.worktree !== '.') groups.changes.push(f);
    }
  }
  groups.conflicts.sort(byPath);
  groups.staged.sort(byPath);
  groups.changes.sort(byPath);
  groups.untracked.sort(byPath);
  return groups;
}

export function describeCode(c: GitCode): string {
  switch (c) {
    case 'M':
      return 'Modified';
    case 'T':
      return 'Type changed';
    case 'A':
      return 'Added';
    case 'D':
      return 'Deleted';
    case 'R':
      return 'Renamed';
    case 'C':
      return 'Copied';
    case 'U':
      return 'Conflict';
    case '?':
      return 'Untracked';
    default:
      return 'Unchanged';
  }
}
