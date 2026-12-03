import { abbreviatePath, basename, tildify } from '../shared/paths.ts';
import type { MenuCommand, PanelKind, PtyInfo, TerminalState, Workspace } from '../shared/types.ts';
import { newId, sortRecent } from '../shared/workspace.ts';
import { api, editInline, h, icon, makeSplitter, showMenu, type MenuItem } from './dom.ts';
import { EditorArea } from './editor.ts';
import { Explorer } from './explorer.ts';
import { GitPanel } from './gitPanel.ts';
import { TerminalView } from './terminal.ts';

const FONT_KEY = 'tern.fontSize';
const DEFAULT_FONT = 13;

function loadFontSize(): number {
  const n = Number(localStorage.getItem(FONT_KEY));
  return Number.isFinite(n) && n >= 9 && n <= 28 ? n : DEFAULT_FONT;
}

export class WorkspaceView {
  private readonly root: HTMLElement;
  private readonly nameBtn: HTMLButtonElement;
  private readonly filesBtn: HTMLButtonElement;
  private readonly gitBtn: HTMLButtonElement;
  private readonly gitBadge: HTMLElement;
  private readonly railList: HTMLElement;
  private readonly rail: HTMLElement;
  private readonly panel: HTMLElement;
  private readonly panelSplit: HTMLElement;
  private readonly termArea: HTMLElement;
  private readonly termEmpty: HTMLElement;
  private readonly editorSplit: HTMLElement;
  private readonly work: HTMLElement;

  private readonly views: TerminalView[] = [];
  private readonly byPty = new Map<string, TerminalView>();
  private readonly earlyData = new Map<string, string[]>();
  private active: TerminalView | null = null;
  private lastFocus: 'terminal' | 'editor' = 'terminal';
  private readonly explorer: Explorer;
  private readonly git: GitPanel;
  private readonly editor: EditorArea;
  private fontSize = loadFontSize();
  private saveTimer: number | null = null;
  private refreshTimer: number | null = null;
  private allowClose = false;
  /** Saving waits until the saved terminals and files are back, so a partial state never overwrites them. */
  private started = false;

  constructor(
    private ws: Workspace,
    private readonly home: string,
    mount: HTMLElement,
  ) {
    // ----- title bar -----
    this.nameBtn = h('button', { class: 'ws-name', title: 'Workspace' }, h('span', { class: 'ws-name-text', text: ws.name }));
    this.nameBtn.append(icon('caret', 'caret'));
    this.nameBtn.addEventListener('click', () => void this.showWorkspaceMenu());
    this.filesBtn = h('button', { class: 'tb-btn', title: 'Files (⌘B)', 'aria-pressed': 'false', onclick: () => this.togglePanel('files') });
    this.filesBtn.append(icon('files'), h('span', { text: 'Files' }));
    this.gitBadge = h('span', { class: 'badge', hidden: true });
    this.gitBtn = h('button', { class: 'tb-btn', title: 'Git status (⇧⌘G)', 'aria-pressed': 'false', onclick: () => this.togglePanel('git') });
    this.gitBtn.append(icon('git'), h('span', { text: 'Git' }), this.gitBadge);
    const titlebar = h(
      'header',
      { class: 'titlebar' },
      h('div', { class: 'titlebar-left' }, this.nameBtn),
      h('div', { class: 'titlebar-right' }, this.filesBtn, this.gitBtn),
    );

    // ----- terminal rail -----
    this.railList = h('div', { class: 'rail-list', role: 'tablist', 'aria-label': 'Terminals' });
    this.railList.addEventListener('click', (e) => this.onRailClick(e));
    this.railList.addEventListener('dblclick', (e) => this.onRailDoubleClick(e));
    const newBtn = h('button', { class: 'rail-new', title: 'New terminal in the same folder (⌘T)', onclick: () => void this.newTerminal() });
    newBtn.append(icon('plus'), h('span', { text: 'New terminal' }));
    const folderBtn = h('button', { class: 'icon-btn', title: 'New terminal in another folder (⇧⌘T)', 'aria-label': 'New terminal in another folder', onclick: () => void this.newTerminalInFolder() });
    folderBtn.append(icon('folderPlus'));
    this.rail = h('nav', { class: 'rail' }, this.railList, h('div', { class: 'rail-foot' }, newBtn, folderBtn));
    const railSplit = h('div', { class: 'splitter' });

    // ----- side panel -----
    this.explorer = new Explorer(home, {
      openFile: (p) => void this.editor.openFile(p),
      newTerminalAt: (dir) => void this.newTerminal(dir),
    });
    this.git = new GitPanel({
      openDiff: (status, file, side) => void this.editor.openDiff(status, file, side),
      openFile: (p) => void this.editor.openFile(p),
      countChanged: (n) => this.setGitCount(n),
    });
    this.panel = h('aside', { class: 'panel' }, this.explorer.el, this.git.el);
    this.panelSplit = h('div', { class: 'splitter' });

    // ----- terminals + editor -----
    this.termEmpty = h(
      'div',
      { class: 'term-empty' },
      h('p', { text: 'No terminals open.' }),
      h('button', { class: 'btn', text: 'New terminal', onclick: () => void this.newTerminal() }),
    );
    this.termArea = h('section', { class: 'term-area' }, this.termEmpty);
    this.termArea.addEventListener('focusin', () => (this.lastFocus = 'terminal'));
    this.editor = new EditorArea(
      home,
      {
        changed: () => this.layoutEditor(),
        activeFileChanged: (p) => this.explorer.setActiveFile(p),
        focused: () => (this.lastFocus = 'editor'),
      },
      this.fontSize,
    );
    this.editorSplit = h('div', { class: 'splitter' });
    this.work = h('div', { class: 'work' }, this.termArea, this.editorSplit, this.editor.el);

    const body = h('main', { class: 'body' }, this.rail, railSplit, this.panel, this.panelSplit, this.work);
    this.root = h('div', { class: 'workspace' }, titlebar, body);
    mount.replaceChildren(this.root);
    document.title = ws.name;

    this.setupSplitters(railSplit);
    this.listen();
    this.applyLayout();
  }

  // ---------- startup ----------

  async start() {
    await document.fonts.load(`${this.fontSize}px "JetBrains Mono"`).catch(() => undefined);
    const saved = this.ws.terminals.length ? this.ws.terminals : [{ id: newId(), cwd: this.ws.folder || this.home }];
    const activeId = this.ws.activeTerminalId;
    for (const t of saved) this.addView({ ...t });
    const first = this.views.find((v) => v.state.id === activeId) ?? this.views[0];
    if (first) this.activate(first);
    await Promise.all(this.views.map((v) => this.startView(v)));
    await this.editor.restore(this.ws.openFiles, this.ws.activeFile);
    this.layoutEditor();
    this.active?.focus();
    this.started = true;
    this.save();
  }

  private addView(state: TerminalState, after?: TerminalView | null): TerminalView {
    const v = new TerminalView(state, this.termArea, this.home, {
      openFile: (p, line, column) => void this.editor.openFile(p, { line, column }),
      focused: (view) => {
        this.lastFocus = 'terminal';
        if (view !== this.active) this.activate(view);
      },
    }, this.fontSize);
    const i = after ? this.views.indexOf(after) + 1 : this.views.length;
    this.views.splice(i, 0, v);
    return v;
  }

  private async startView(v: TerminalView) {
    try {
      const r = await v.start();
      if (!this.views.includes(v)) {
        // Closed while its shell was starting.
        api.pty.kill(r.id);
        this.earlyData.delete(r.id);
        return;
      }
      this.byPty.set(r.id, v);
      for (const chunk of this.earlyData.get(r.id) ?? []) v.write(chunk);
      this.earlyData.delete(r.id);
      this.renderRail();
      this.save();
    } catch (err) {
      v.write(`\x1b[31mCould not start a shell: ${(err as Error).message}\x1b[0m\r\n`);
    }
  }

  // ---------- events ----------

  private listen() {
    api.pty.onData((id, data) => {
      const v = this.byPty.get(id);
      if (v) v.write(data);
      else {
        const list = this.earlyData.get(id) ?? [];
        list.push(data);
        this.earlyData.set(id, list);
      }
    });
    api.pty.onExit((id) => {
      const v = this.byPty.get(id);
      if (!v) return;
      v.exited = true;
      this.removeView(v);
    });
    api.pty.onInfo((info) => this.onInfo(info));
    api.onMenu((cmd, arg) => void this.onMenu(cmd, arg));

    new ResizeObserver(() => this.fitAll()).observe(this.termArea);
    window.addEventListener('focus', () => {
      this.scheduleRefresh(0);
      void this.editor.checkDisk();
    });
    window.setInterval(() => {
      if (document.hasFocus()) void this.editor.checkDisk();
    }, 2000);
    window.addEventListener('pagehide', () => this.save(true));
    window.addEventListener('beforeunload', (e) => {
      if (this.allowClose || !this.editor.hasDirty()) return;
      e.preventDefault();
      e.returnValue = false;
      void this.confirmClose();
    });
  }

  private async confirmClose() {
    const names = this.editor.dirtyNames();
    const choice = await api.dialog.confirm({
      message: names.length === 1 ? `${names[0]} has unsaved changes.` : `${names.length} files have unsaved changes.`,
      detail: 'Close the window anyway? Your changes will be lost.',
      buttons: ['Close without saving', 'Cancel'],
    });
    if (choice === 0) {
      this.allowClose = true;
      window.close();
    }
  }

  private onInfo(info: PtyInfo) {
    const v = this.byPty.get(info.id);
    if (!v) return;
    v.info = info;
    v.state.cwd = info.cwd;
    this.renderRail();
    if (v === this.active) this.syncPanels();
    this.scheduleRefresh(150);
    this.save();
  }

  /** After a command finishes, refresh the file tree and git status, since it may have changed files. */
  private scheduleRefresh(delay: number) {
    if (this.refreshTimer) window.clearTimeout(this.refreshTimer);
    this.refreshTimer = window.setTimeout(() => {
      this.refreshTimer = null;
      void this.git.refresh();
      if (this.ws.layout.panel === 'files') void this.explorer.refresh();
    }, delay);
  }

  private async onMenu(cmd: MenuCommand, arg?: unknown) {
    switch (cmd) {
      case 'newTerminal':
        return this.newTerminal();
      case 'newTerminalInFolder':
        return this.newTerminalInFolder();
      case 'closeTab':
        if (this.lastFocus === 'editor' && !this.editor.isEmpty) {
          await this.editor.closeActive();
          if (this.editor.isEmpty) this.active?.focus();
        } else if (this.active) await this.closeTerminal(this.active);
        else if (!this.editor.isEmpty) await this.editor.closeActive();
        else window.close();
        return;
      case 'saveFile':
        await this.editor.saveActive();
        return;
      case 'toggleFiles':
        return this.togglePanel('files');
      case 'toggleGit':
        return this.togglePanel('git');
      case 'nextTerminal':
      case 'prevTerminal': {
        if (!this.active || this.views.length < 2) return;
        const i = this.views.indexOf(this.active);
        const n = this.views.length;
        const next = this.views[(i + (cmd === 'nextTerminal' ? 1 : n - 1)) % n];
        this.activate(next);
        next.focus();
        return;
      }
      case 'selectTerminal': {
        const v = this.views[Number(arg)];
        if (v) {
          this.activate(v);
          v.focus();
        }
        return;
      }
      case 'focusTerminal':
        this.active?.focus();
        return;
      case 'clearTerminal':
        if (this.lastFocus === 'terminal') this.active?.clear();
        return;
      case 'selectAll': {
        const el = document.activeElement;
        // Text boxes such as rename fields and the editor's find box, but not the hidden text
        // areas the terminal and editor type through.
        const isTextBox =
          (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) &&
          !el.classList.contains('xterm-helper-textarea') &&
          !el.classList.contains('inputarea');
        if (isTextBox) el.select();
        else if (this.lastFocus === 'editor' && !this.editor.isEmpty) this.editor.selectAll();
        else this.active?.selectAll();
        return;
      }
      case 'fontBigger':
        return this.setFontSize(this.fontSize + 1);
      case 'fontSmaller':
        return this.setFontSize(this.fontSize - 1);
      case 'fontReset':
        return this.setFontSize(DEFAULT_FONT);
      case 'renameWorkspace':
        return this.renameWorkspace();
    }
  }

  // ---------- terminals ----------

  private activate(v: TerminalView) {
    if (this.active === v) return;
    this.active?.setActive(false);
    this.active = v;
    v.setActive(true);
    this.termEmpty.hidden = true;
    this.renderRail();
    this.syncPanels();
    this.save();
  }

  /** Point the file browser and git panel at the active terminal's folder. */
  private syncPanels() {
    if (!this.active) return;
    this.explorer.setRoot(this.active.root);
    this.git.setCwd(this.active.cwd);
  }

  async newTerminal(cwd?: string) {
    const dir = cwd ?? this.active?.cwd ?? this.views[0]?.cwd ?? (this.ws.folder || this.home);
    const v = this.addView({ id: newId(), cwd: dir }, this.active);
    this.activate(v);
    v.focus();
    await this.startView(v);
  }

  private async newTerminalInFolder() {
    const dir = await api.dialog.pickFolder('Open a terminal in folder', this.active?.cwd);
    if (dir) await this.newTerminal(dir);
  }

  private async closeTerminal(v: TerminalView) {
    const running = v.info?.process;
    if (running) {
      const choice = await api.dialog.confirm({
        message: `Close this terminal?`,
        detail: `${running} is still running in it and will be stopped.`,
        buttons: ['Close terminal', 'Cancel'],
      });
      if (choice !== 0) return;
    }
    this.removeView(v);
  }

  private removeView(v: TerminalView) {
    const i = this.views.indexOf(v);
    if (i === -1) return;
    this.views.splice(i, 1);
    if (v.ptyId) this.byPty.delete(v.ptyId);
    v.dispose();
    if (this.active === v) {
      this.active = null;
      const next = this.views[Math.min(i, this.views.length - 1)];
      if (next) {
        this.activate(next);
        if (this.lastFocus === 'terminal') next.focus();
      } else {
        this.termEmpty.hidden = false;
      }
    }
    this.renderRail();
    this.save();
  }

  private fitAll() {
    for (const v of this.views) v.fit();
  }

  private setFontSize(size: number) {
    this.fontSize = Math.min(28, Math.max(9, size));
    localStorage.setItem(FONT_KEY, String(this.fontSize));
    for (const v of this.views) v.setFontSize(this.fontSize);
    this.editor.setFontSize(this.fontSize);
  }

  private renderRail() {
    const items = this.views.map((v, i) => {
      const name = this.terminalName(v);
      const meta = h('div', { class: 'term-meta' });
      if (v.info?.branch) {
        meta.append(h('span', { class: 'term-branch' }, icon('git'), h('span', { text: v.info.branch })));
      }
      if (v.info?.process) meta.append(h('span', { class: 'term-proc', text: v.info.process }));
      const close = h('span', { class: 'term-close', role: 'button', title: 'Close terminal', 'aria-label': `Close ${name}`, 'data-close': '1' });
      close.append(icon('close'));
      return h(
        'div',
        {
          class: `term-item${v === this.active ? ' active' : ''}${v.info?.process ? ' busy' : ''}`,
          role: 'tab',
          tabindex: '0',
          'aria-selected': String(v === this.active),
          title: `${tildify(v.cwd, this.home)}${i < 9 ? `  (⌘${i + 1})` : ''}`,
          'data-id': v.state.id,
        },
        h('div', { class: 'term-name' }, h('span', { class: 'term-name-text', text: name })),
        h('div', { class: 'term-path', text: abbreviatePath(v.cwd, this.home) }),
        meta.childNodes.length ? meta : null,
        close,
      );
    });
    this.railList.replaceChildren(...items);
  }

  /** Your name for the terminal, else its project (repository) folder, else its current folder. */
  private terminalName(v: TerminalView): string {
    return v.state.title || basename(v.info?.root ?? v.cwd) || '/';
  }

  private viewFromEvent(e: Event): TerminalView | undefined {
    const id = (e.target as HTMLElement).closest<HTMLElement>('.term-item')?.dataset.id;
    return this.views.find((v) => v.state.id === id);
  }

  private onRailClick(e: MouseEvent) {
    const v = this.viewFromEvent(e);
    if (!v) return;
    if ((e.target as HTMLElement).closest('[data-close]')) {
      void this.closeTerminal(v);
      return;
    }
    this.activate(v);
    v.focus();
  }

  private async onRailDoubleClick(e: MouseEvent) {
    const v = this.viewFromEvent(e);
    const label = (e.target as HTMLElement).closest<HTMLElement>('.term-item')?.querySelector<HTMLElement>('.term-name-text');
    if (!v || !label || (e.target as HTMLElement).closest('[data-close]')) return;
    const auto = basename(v.info?.root ?? v.cwd);
    const name = await editInline(label, this.terminalName(v));
    if (name !== null) {
      // Giving it its automatic name again goes back to following the folder.
      v.state.title = name === auto ? undefined : name;
      this.renderRail();
      this.save();
    }
    v.focus();
  }

  // ---------- panels and layout ----------

  private togglePanel(kind: PanelKind) {
    this.ws.layout.panel = this.ws.layout.panel === kind ? null : kind;
    this.applyLayout();
    if (this.ws.layout.panel === 'files') void this.explorer.refresh();
    if (this.ws.layout.panel === 'git') void this.git.refresh();
    if (!this.ws.layout.panel) this.active?.focus();
    this.save();
  }

  private applyLayout() {
    const { panel, panelWidth, railWidth } = this.ws.layout;
    this.rail.style.width = `${railWidth}px`;
    this.panel.hidden = !panel;
    this.panelSplit.hidden = !panel;
    this.panel.style.width = `${panelWidth}px`;
    this.explorer.el.hidden = panel !== 'files';
    this.git.el.hidden = panel !== 'git';
    this.git.setVisible(panel === 'git');
    this.filesBtn.setAttribute('aria-pressed', String(panel === 'files'));
    this.gitBtn.setAttribute('aria-pressed', String(panel === 'git'));
    this.layoutEditor();
  }

  private layoutEditor() {
    const hasEditor = !this.editor.isEmpty;
    this.editor.el.hidden = !hasEditor;
    this.editorSplit.hidden = !hasEditor;
    this.editor.el.style.width = `${Math.round(this.ws.layout.editorFraction * 100)}%`;
    this.save();
  }

  private setupSplitters(railSplit: HTMLElement) {
    let start = 0;
    railSplit.addEventListener('pointerdown', () => (start = this.ws.layout.railWidth));
    makeSplitter(
      railSplit,
      (dx) => {
        this.ws.layout.railWidth = Math.min(420, Math.max(150, start + dx));
        this.rail.style.width = `${this.ws.layout.railWidth}px`;
      },
      () => this.save(),
    );
    this.panelSplit.addEventListener('pointerdown', () => (start = this.ws.layout.panelWidth));
    makeSplitter(
      this.panelSplit,
      (dx) => {
        this.ws.layout.panelWidth = Math.min(640, Math.max(180, start + dx));
        this.panel.style.width = `${this.ws.layout.panelWidth}px`;
      },
      () => this.save(),
    );
    let startWidth = 0;
    this.editorSplit.addEventListener('pointerdown', () => (startWidth = this.editor.el.getBoundingClientRect().width));
    makeSplitter(
      this.editorSplit,
      (dx) => {
        const total = this.work.getBoundingClientRect().width;
        const width = Math.min(total - 200, Math.max(240, startWidth - dx));
        this.ws.layout.editorFraction = Math.min(0.85, Math.max(0.15, width / total));
        this.editor.el.style.width = `${Math.round(this.ws.layout.editorFraction * 100)}%`;
      },
      () => this.save(),
    );
  }

  private setGitCount(n: number | null) {
    this.gitBadge.hidden = !n;
    this.gitBadge.textContent = n ? (n > 99 ? '99+' : String(n)) : '';
    this.gitBtn.title = n ? `Git status: ${n} changed file${n === 1 ? '' : 's'} (⇧⌘G)` : 'Git status (⇧⌘G)';
  }

  // ---------- workspace name and switching ----------

  private async showWorkspaceMenu() {
    const recent = sortRecent(await api.workspace.list()).filter((w) => w.id !== this.ws.id).slice(0, 8);
    const items: MenuItem[] = [{ label: 'Rename workspace…', onClick: () => void this.renameWorkspace() }, { separator: true }];
    if (recent.length) {
      for (const w of recent) {
        items.push({ label: w.name, hint: abbreviatePath(w.terminals[0]?.cwd ?? '', this.home), onClick: () => void api.workspace.open(w.id) });
      }
      items.push({ separator: true });
    }
    items.push(
      { label: 'Open folder…', hint: '⌘O', onClick: () => void api.workspace.openFolder() },
      { label: 'New window', hint: '⇧⌘N', onClick: () => api.newWindow() },
    );
    showMenu(this.nameBtn, items);
  }

  private async renameWorkspace() {
    const label = this.nameBtn.querySelector<HTMLElement>('.ws-name-text');
    if (!label) return;
    const name = await editInline(label, this.ws.name, 'inline-input ws-input');
    if (name && name !== this.ws.name) {
      this.ws.name = name;
      label.textContent = name;
      document.title = name;
      this.save(true);
    }
    this.active?.focus();
  }

  // ---------- saving ----------

  private snapshot(): Workspace {
    const terminals = this.views.map((v) => ({ id: v.state.id, cwd: v.savedCwd, ...(v.state.title ? { title: v.state.title } : {}) }));
    return {
      ...this.ws,
      folder: terminals[0]?.cwd ?? this.ws.folder,
      terminals,
      activeTerminalId: this.active?.state.id ?? null,
      openFiles: this.editor.openFiles(),
      activeFile: this.editor.activeFile(),
      layout: { ...this.ws.layout },
    };
  }

  private save(now = false) {
    if (!this.started) return;
    if (this.saveTimer) window.clearTimeout(this.saveTimer);
    const write = () => {
      this.saveTimer = null;
      api.workspace.save(this.snapshot());
    };
    if (now) write();
    else this.saveTimer = window.setTimeout(write, 400);
  }
}
