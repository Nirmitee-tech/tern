import { describeCode, groupGitFiles } from '../shared/git.ts';
import { basename, dirname } from '../shared/paths.ts';
import type { GitCode, GitFile, GitStatus } from '../shared/types.ts';
import { api, h, icon } from './dom.ts';

export type DiffSide = 'staged' | 'changes';

export interface GitPanelCallbacks {
  openDiff(status: GitStatus, file: GitFile, side: DiffSide): void;
  openFile(path: string): void;
  countChanged(count: number | null): void;
}

const CODE_CLASS: Record<GitCode, string> = {
  '.': '',
  M: 'mod',
  T: 'mod',
  A: 'add',
  D: 'del',
  R: 'ren',
  C: 'ren',
  U: 'conflict',
  '?': 'add',
};

/** Changed files in the active terminal's repository. Click a file to see its changes. */
export class GitPanel {
  readonly el: HTMLElement;
  private readonly title: HTMLElement;
  private readonly sub: HTMLElement;
  private readonly body: HTMLElement;
  private cwd: string | null = null;
  private status: GitStatus | null = null;
  private seq = 0;
  private visible = false;

  constructor(private readonly cb: GitPanelCallbacks) {
    this.title = h('div', { class: 'panel-title' });
    this.sub = h('div', { class: 'git-sync' });
    const refresh = h('button', { class: 'icon-btn', title: 'Refresh', 'aria-label': 'Refresh', onclick: () => void this.refresh() });
    refresh.append(icon('refresh'));
    const header = h('div', { class: 'panel-header' }, h('div', { class: 'git-head' }, this.title, this.sub), h('div', { class: 'panel-actions' }, refresh));
    this.body = h('div', { class: 'git-body' });
    this.body.addEventListener('click', (e) => this.onClick(e));
    this.el = h('div', { class: 'panel-view git' }, header, this.body);
  }

  setVisible(v: boolean) {
    this.visible = v;
    if (v) this.renderStatus();
  }

  setCwd(cwd: string) {
    if (cwd === this.cwd) return;
    this.cwd = cwd;
    void this.refresh();
  }

  async refresh() {
    const cwd = this.cwd;
    if (!cwd) return;
    const seq = ++this.seq;
    const status = await api.git.status(cwd);
    if (seq !== this.seq) return;
    this.status = status;
    this.cb.countChanged(status ? status.files.length : null);
    if (this.visible) this.renderStatus();
  }

  private renderStatus() {
    const s = this.status;
    if (!s) {
      this.title.textContent = 'Git';
      this.sub.textContent = '';
      this.body.replaceChildren(
        h('div', { class: 'empty-note' }, h('p', { text: 'This folder is not in a git repository.' }), h('p', { class: 'faint', text: 'Run git init in the terminal to start one.' })),
      );
      return;
    }
    this.title.replaceChildren(icon('git', 'branch-icon'), h('span', { text: s.branch ?? (s.commit ? `Detached at ${s.commit.slice(0, 7)}` : 'No commits yet') }));
    const sync: string[] = [];
    if (s.ahead) sync.push(`${s.ahead} to push`);
    if (s.behind) sync.push(`${s.behind} to pull`);
    this.sub.textContent = sync.join(', ');
    this.sub.title = s.upstream ? `Compared with ${s.upstream}` : 'No upstream branch';

    const g = groupGitFiles(s.files);
    const sections: HTMLElement[] = [];
    const section = (label: string, files: GitFile[], side: DiffSide | 'untracked' | 'conflict') => {
      if (!files.length) return;
      const list = h('div', { class: 'git-list' });
      for (const f of files) list.append(this.fileRow(f, side));
      sections.push(h('section', { class: 'git-section' }, h('h3', {}, h('span', { text: label }), h('span', { class: 'count', text: String(files.length) })), list));
    };
    section('Merge conflicts', g.conflicts, 'conflict');
    section('Staged', g.staged, 'staged');
    section('Changes', g.changes, 'changes');
    section('New files', g.untracked, 'untracked');
    if (!sections.length) {
      sections.push(h('div', { class: 'empty-note' }, h('p', { text: 'No changes.' }), h('p', { class: 'faint', text: 'Your files match the last commit.' })));
    }
    this.body.replaceChildren(...sections);
  }

  private fileRow(f: GitFile, side: DiffSide | 'untracked' | 'conflict'): HTMLElement {
    const c: GitCode = side === 'staged' ? f.index : side === 'changes' ? f.worktree : side === 'conflict' ? 'U' : '?';
    const dir = dirname('/' + f.path).slice(1);
    const row = h(
      'button',
      {
        class: 'git-row',
        title: `${describeCode(c)}: ${f.origPath ? `${f.origPath} → ` : ''}${f.path}`,
        'data-path': f.path,
        'data-side': side,
      },
      h('span', { class: `git-code ${CODE_CLASS[c]}`, text: c === '?' ? 'N' : c }),
      h('span', { class: `git-name${c === 'D' ? ' deleted' : ''}`, text: basename(f.path) }),
      dir ? h('span', { class: 'git-dir', text: dir }) : null,
    );
    return row;
  }

  private onClick(e: MouseEvent) {
    const row = (e.target as HTMLElement).closest<HTMLElement>('.git-row');
    const s = this.status;
    if (!row || !s) return;
    const rel = row.dataset.path!;
    const side = row.dataset.side!;
    const file = s.files.find((f) => f.path === rel);
    if (!file) return;
    if (side === 'staged' || side === 'changes') this.cb.openDiff(s, file, side);
    else this.cb.openFile(`${s.root}/${rel}`);
  }
}
