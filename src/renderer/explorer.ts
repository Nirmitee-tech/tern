import { basename, tildify } from '../shared/paths.ts';
import type { DirEntry } from '../shared/types.ts';
import { api, h, icon } from './dom.ts';

const MAX_ROWS_PER_DIR = 3000;

export interface ExplorerCallbacks {
  openFile(path: string): void;
  newTerminalAt(dir: string): void;
}

/** Folder tree for the active terminal's project. Folders load when you open them. */
export class Explorer {
  readonly el: HTMLElement;
  private readonly header: HTMLElement;
  private readonly title: HTMLElement;
  private readonly list: HTMLElement;
  private root: string | null = null;
  private readonly expanded = new Set<string>();
  private readonly cache = new Map<string, DirEntry[] | Error>();
  private activeFile: string | null = null;
  private renderSeq = 0;

  constructor(
    private readonly home: string,
    private readonly cb: ExplorerCallbacks,
  ) {
    this.title = h('div', { class: 'panel-title' });
    const actions = h(
      'div',
      { class: 'panel-actions' },
      this.iconButton('terminal', 'Open a terminal in this folder', () => this.root && this.cb.newTerminalAt(this.root)),
      this.iconButton('reveal', 'Show in Finder', () => this.root && api.shell.reveal(this.root)),
      this.iconButton('collapse', 'Collapse all folders', () => this.collapseAll()),
      this.iconButton('refresh', 'Refresh', () => void this.refresh()),
    );
    this.header = h('div', { class: 'panel-header' }, this.title, actions);
    this.list = h('div', { class: 'tree', role: 'tree' });
    this.list.addEventListener('click', (e) => this.onClick(e));
    this.el = h('div', { class: 'panel-view explorer' }, this.header, this.list);
  }

  private iconButton(name: Parameters<typeof icon>[0], label: string, onClick: () => void) {
    const b = h('button', { class: 'icon-btn', title: label, 'aria-label': label, onclick: onClick });
    b.append(icon(name));
    return b;
  }

  setRoot(root: string) {
    if (root === this.root) return;
    this.root = root;
    this.cache.clear();
    this.title.textContent = basename(root);
    this.title.title = tildify(root, this.home);
    this.list.scrollTop = 0;
    void this.render();
  }

  setActiveFile(path: string | null) {
    this.activeFile = path;
    for (const row of this.list.querySelectorAll<HTMLElement>('.tree-row')) {
      row.classList.toggle('active', row.dataset.path === path);
    }
  }

  /** Re-read the root and every open folder, keeping what is open and the scroll position. */
  async refresh() {
    this.cache.clear();
    await this.render();
  }

  private collapseAll() {
    if (!this.root) return;
    for (const p of [...this.expanded]) if (p.startsWith(this.root + '/')) this.expanded.delete(p);
    void this.render();
  }

  private async load(dir: string): Promise<DirEntry[] | Error> {
    const hit = this.cache.get(dir);
    if (hit) return hit;
    let result: DirEntry[] | Error;
    try {
      result = await api.fs.readDir(dir);
    } catch (err) {
      result = err instanceof Error ? err : new Error(String(err));
    }
    this.cache.set(dir, result);
    return result;
  }

  private async render() {
    const root = this.root;
    if (!root) return;
    const seq = ++this.renderSeq;
    const rows: HTMLElement[] = [];
    const walk = async (dir: string, depth: number) => {
      const entries = await this.load(dir);
      if (seq !== this.renderSeq) return;
      if (entries instanceof Error) {
        rows.push(this.noteRow("Can't read this folder.", depth));
        return;
      }
      if (depth === 0 && entries.length === 0) {
        rows.push(this.noteRow('This folder is empty.', depth));
        return;
      }
      const shown = entries.slice(0, MAX_ROWS_PER_DIR);
      // Load open subfolders in parallel (they are cached), then add rows in order.
      await Promise.all(shown.filter((e) => e.isDir && this.expanded.has(e.path)).map((e) => this.load(e.path)));
      for (const e of shown) {
        rows.push(this.row(e, depth));
        if (e.isDir && this.expanded.has(e.path)) await walk(e.path, depth + 1);
      }
      if (entries.length > shown.length) {
        rows.push(this.noteRow(`${entries.length - shown.length} more items not shown.`, depth));
      }
    };
    await walk(root, 0);
    if (seq !== this.renderSeq) return;
    const scroll = this.list.scrollTop;
    this.list.replaceChildren(...rows);
    this.list.scrollTop = scroll;
  }

  private row(e: DirEntry, depth: number): HTMLElement {
    const open = e.isDir && this.expanded.has(e.path);
    const row = h('button', {
      class: `tree-row${e.isDir ? ' dir' : ''}${e.path === this.activeFile ? ' active' : ''}${e.name.startsWith('.') ? ' dotfile' : ''}`,
      role: 'treeitem',
      'aria-expanded': e.isDir ? String(open) : undefined,
      title: tildify(e.path, this.home),
      'data-path': e.path,
      'data-dir': e.isDir ? '1' : undefined,
    });
    row.style.paddingLeft = `${10 + depth * 14}px`;
    const twisty = h('span', { class: `twisty${open ? ' open' : ''}` });
    if (e.isDir) twisty.append(icon('chevron'));
    row.append(twisty, h('span', { class: 'tree-name', text: e.name }));
    if (e.isSymlink) row.append(h('span', { class: 'tree-tag', text: 'link' }));
    if (e.isDir) {
      const t = h('span', { class: 'row-action', title: 'Open a terminal here', 'data-action': 'terminal' });
      t.append(icon('terminal'));
      row.append(t);
    }
    return row;
  }

  private noteRow(text: string, depth: number): HTMLElement {
    const el = h('div', { class: 'tree-note', text });
    el.style.paddingLeft = `${24 + depth * 14}px`;
    return el;
  }

  private onClick(e: MouseEvent) {
    const target = e.target as HTMLElement;
    const row = target.closest<HTMLElement>('.tree-row');
    if (!row?.dataset.path) return;
    const path = row.dataset.path;
    if (target.closest('[data-action="terminal"]')) {
      this.cb.newTerminalAt(path);
      return;
    }
    if (row.dataset.dir) {
      if (this.expanded.has(path)) this.expanded.delete(path);
      else this.expanded.add(path);
      void this.render();
    } else {
      this.cb.openFile(path);
    }
  }
}
