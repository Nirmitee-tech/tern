import { basename, dirname, tildify } from '../shared/paths.ts';
import type { FileContent, GitFile, GitStatus } from '../shared/types.ts';
import { api, formatBytes, h, icon } from './dom.ts';
import type { DiffSide } from './gitPanel.ts';
import { monaco } from './monaco.ts';
import { MONO_FONT } from './terminal.ts';

type Model = monaco.editor.ITextModel;

interface FileTab {
  kind: 'file';
  key: string;
  path: string;
  /** What the tab shows: editable text, a new file not yet on disk, or a preview/notice. */
  content: 'text' | 'new' | 'image' | 'binary' | 'tooLarge' | 'notUtf8';
  model: Model | null;
  imageUrl?: string;
  size?: number;
  savedVersion: number;
  mtimeMs: number | null;
  view: monaco.editor.ICodeEditorViewState | null;
  notice: 'changedOnDisk' | 'deletedOnDisk' | null;
  /** Modification time of the newer copy on disk, when it differs from what the tab holds. */
  diskMtimeMs?: number;
  /** A disk version you chose to ignore with "Keep mine". */
  dismissedMtimeMs?: number;
  error?: string;
}

interface DiffTab {
  kind: 'diff';
  key: string;
  path: string;
  side: DiffSide;
  root: string;
  file: GitFile;
  original: Model | null;
  modified: Model | null;
  binary: boolean;
  view: monaco.editor.IDiffEditorViewState | null;
}

type Tab = FileTab | DiffTab;

export interface EditorCallbacks {
  changed(): void;
  activeFileChanged(path: string | null): void;
  focused(): void;
}

let uriSeq = 0;

export class EditorArea {
  readonly el: HTMLElement;
  private readonly tabsEl: HTMLElement;
  private readonly barEl: HTMLElement;
  private readonly codeHost: HTMLElement;
  private readonly diffHost: HTMLElement;
  private readonly noteHost: HTMLElement;
  private editor: monaco.editor.IStandaloneCodeEditor | null = null;
  private diffEditor: monaco.editor.IStandaloneDiffEditor | null = null;
  private tabs: Tab[] = [];
  private active: Tab | null = null;
  private pending = new Map<string, Promise<FileTab | null>>();
  private fontSize: number;

  constructor(
    private readonly home: string,
    private readonly cb: EditorCallbacks,
    fontSize: number,
  ) {
    this.fontSize = fontSize;
    this.tabsEl = h('div', { class: 'tabs', role: 'tablist' });
    this.tabsEl.addEventListener('click', (e) => this.onTabClick(e));
    this.tabsEl.addEventListener('auxclick', (e) => {
      if (e.button !== 1) return;
      const key = (e.target as HTMLElement).closest<HTMLElement>('.tab')?.dataset.key;
      const tab = key && this.tabs.find((t) => t.key === key);
      if (tab) void this.close(tab);
    });
    this.barEl = h('div', { class: 'editor-bar' });
    this.codeHost = h('div', { class: 'editor-host' });
    this.diffHost = h('div', { class: 'editor-host' });
    this.noteHost = h('div', { class: 'editor-note' });
    const body = h('div', { class: 'editor-body' }, this.codeHost, this.diffHost, this.noteHost);
    this.el = h('div', { class: 'editor-area' }, this.tabsEl, this.barEl, body);
    this.el.addEventListener('focusin', () => this.cb.focused());
  }

  get isEmpty() {
    return this.tabs.length === 0;
  }

  openFiles(): string[] {
    return this.tabs.filter((t): t is FileTab => t.kind === 'file').map((t) => t.path);
  }

  activeFile(): string | null {
    return this.active?.kind === 'file' ? this.active.path : null;
  }

  hasDirty(): boolean {
    return this.tabs.some((t) => this.isDirty(t));
  }

  dirtyNames(): string[] {
    return this.tabs.filter((t) => this.isDirty(t)).map((t) => basename(t.path));
  }

  hasFocus(): boolean {
    return this.el.contains(document.activeElement);
  }

  focus() {
    if (this.active?.kind === 'diff') this.diffEditor?.getModifiedEditor().focus();
    else if (this.active?.kind === 'file' && this.active.model) this.editor?.focus();
  }

  selectAll() {
    const ed = this.active?.kind === 'diff' ? this.diffEditor?.getModifiedEditor() : this.editor;
    const model = ed?.getModel();
    if (ed && model) {
      ed.focus();
      ed.setSelection(model.getFullModelRange());
    }
  }

  setFontSize(size: number) {
    this.fontSize = size;
    const opts = { fontSize: size, lineHeight: Math.round(size * 1.55) };
    this.editor?.updateOptions(opts);
    this.diffEditor?.updateOptions(opts);
  }

  // ---------- opening ----------

  /** Open the given files in the background, skipping ones that no longer exist. */
  async restore(paths: string[], active: string | null) {
    for (const p of paths) await this.loadFileTab(p, true);
    const target = this.tabs.find((t) => t.kind === 'file' && t.path === active) ?? this.tabs[0];
    if (target) this.activate(target, false);
  }

  async openFile(path: string, opts: { line?: number; column?: number; focus?: boolean } = {}) {
    const tab = await this.loadFileTab(path, false);
    if (!tab) return;
    this.activate(tab, opts.focus !== false);
    if (opts.line && this.editor && tab.model) {
      const pos = { lineNumber: opts.line, column: opts.column ?? 1 };
      this.editor.setPosition(pos);
      this.editor.revealPositionInCenter(pos);
    }
  }

  private loadFileTab(path: string, skipMissing: boolean): Promise<FileTab | null> {
    const existing = this.tabs.find((t): t is FileTab => t.kind === 'file' && t.path === path);
    if (existing) return Promise.resolve(existing);
    const inFlight = this.pending.get(path);
    if (inFlight) return inFlight;
    const p = (async () => {
      const c = await api.fs.readFile(path);
      if (c.kind === 'missing' && skipMissing) return null;
      const tab = this.makeFileTab(path, c);
      const at = this.active ? this.tabs.indexOf(this.active) + 1 : this.tabs.length;
      this.tabs.splice(at, 0, tab);
      return tab;
    })().finally(() => this.pending.delete(path));
    this.pending.set(path, p);
    return p;
  }

  private makeFileTab(path: string, c: FileContent): FileTab {
    const tab: FileTab = {
      kind: 'file',
      key: path,
      path,
      content: 'text',
      model: null,
      savedVersion: 0,
      mtimeMs: null,
      view: null,
      notice: null,
    };
    switch (c.kind) {
      case 'text':
      case 'missing': {
        const text = c.kind === 'text' ? c.content : '';
        const uri = monaco.Uri.file(path);
        const model = monaco.editor.getModel(uri) ?? monaco.editor.createModel(text, undefined, uri);
        if (model.getValue(undefined, true) !== text) model.setValue(text);
        tab.model = model;
        tab.content = c.kind === 'text' ? 'text' : 'new';
        tab.savedVersion = model.getAlternativeVersionId();
        tab.mtimeMs = c.kind === 'text' ? c.mtimeMs : null;
        model.onDidChangeContent(() => this.renderTabs());
        break;
      }
      case 'image':
        tab.content = 'image';
        tab.imageUrl = c.dataUrl;
        tab.size = c.size;
        tab.mtimeMs = c.mtimeMs;
        break;
      case 'binary':
      case 'tooLarge':
      case 'notUtf8':
        tab.content = c.kind;
        tab.size = c.size;
        tab.mtimeMs = c.mtimeMs;
        break;
    }
    return tab;
  }

  async openDiff(status: GitStatus, file: GitFile, side: DiffSide) {
    const key = `diff:${side}:${status.root}/${file.path}`;
    let tab = this.tabs.find((t): t is DiffTab => t.key === key);
    if (!tab) {
      tab = {
        kind: 'diff',
        key,
        path: `${status.root}/${file.path}`,
        side,
        root: status.root,
        file,
        original: null,
        modified: null,
        binary: false,
        view: null,
      };
      const at = this.active ? this.tabs.indexOf(this.active) + 1 : this.tabs.length;
      this.tabs.splice(at, 0, tab);
    } else {
      tab.file = file;
    }
    if (await this.loadDiff(tab)) this.activate(tab, true);
  }

  /** Load the two sides of a diff. Returns false when the tab was closed while loading. */
  private async loadDiff(tab: DiffTab): Promise<boolean> {
    const { root, file, side } = tab;
    let original: string | null;
    let modified: string | null;
    if (side === 'staged') {
      [original, modified] = await Promise.all([
        api.git.show(root, 'HEAD', file.origPath ?? file.path),
        file.index === 'D' ? Promise.resolve('') : api.git.show(root, '', file.path),
      ]);
    } else {
      const [o, c] = await Promise.all([api.git.show(root, '', file.path), api.fs.readFile(tab.path)]);
      original = o;
      modified = c.kind === 'text' ? c.content : c.kind === 'missing' ? '' : null;
      if (c.kind === 'binary' || c.kind === 'image' || c.kind === 'tooLarge') tab.binary = true;
    }
    if (!this.tabs.includes(tab)) return false;
    original ??= '';
    modified ??= '';
    if (original.includes('\0') || modified.includes('\0')) tab.binary = true;
    if (tab.binary) return true;
    if (!tab.original || !tab.modified) {
      const n = ++uriSeq;
      tab.original = monaco.editor.createModel(original, undefined, monaco.Uri.from({ scheme: 'tern-diff', path: `/${n}/before/${file.path}` }));
      tab.modified = monaco.editor.createModel(modified, undefined, monaco.Uri.from({ scheme: 'tern-diff', path: `/${n}/after/${file.path}` }));
    } else {
      if (tab.original.getValue() !== original) tab.original.setValue(original);
      if (tab.modified.getValue() !== modified) tab.modified.setValue(modified);
    }
    return true;
  }

  // ---------- showing ----------

  private ensureEditor(): monaco.editor.IStandaloneCodeEditor {
    if (!this.editor) {
      this.editor = monaco.editor.create(this.codeHost, {
        ...this.baseOptions(),
        model: null,
        renderLineHighlight: 'line',
        stickyScroll: { enabled: true },
        bracketPairColorization: { enabled: true },
      });
    }
    return this.editor;
  }

  private ensureDiffEditor(): monaco.editor.IStandaloneDiffEditor {
    if (!this.diffEditor) {
      this.diffEditor = monaco.editor.createDiffEditor(this.diffHost, {
        ...this.baseOptions(),
        readOnly: true,
        originalEditable: false,
        renderSideBySide: true,
        useInlineViewWhenSpaceIsLimited: true,
        renderSideBySideInlineBreakpoint: 760,
        hideUnchangedRegions: { enabled: true },
        renderOverviewRuler: false,
      });
    }
    return this.diffEditor;
  }

  private baseOptions(): monaco.editor.IEditorOptions & { theme: string } {
    return {
      theme: 'tern',
      fontFamily: MONO_FONT,
      fontSize: this.fontSize,
      lineHeight: Math.round(this.fontSize * 1.55),
      automaticLayout: true,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      smoothScrolling: true,
      padding: { top: 10, bottom: 10 },
      fontLigatures: false,
      cursorBlinking: 'smooth',
      fixedOverflowWidgets: true,
      scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10, useShadows: false },
    };
  }

  private saveViewState() {
    const t = this.active;
    if (!t) return;
    if (t.kind === 'file' && t.model && this.editor?.getModel() === t.model) t.view = this.editor.saveViewState();
    if (t.kind === 'diff' && this.diffEditor) t.view = this.diffEditor.saveViewState();
  }

  private activate(tab: Tab, focus: boolean) {
    if (this.active !== tab) this.saveViewState();
    this.active = tab;
    this.codeHost.hidden = true;
    this.diffHost.hidden = true;
    this.noteHost.hidden = true;
    if (tab.kind === 'file' && tab.model) {
      const ed = this.ensureEditor();
      this.codeHost.hidden = false;
      if (ed.getModel() !== tab.model) {
        ed.setModel(tab.model);
        if (tab.view) ed.restoreViewState(tab.view);
      }
      ed.updateOptions({ wordWrap: /\.(md|mdx|markdown|txt)$/i.test(tab.path) ? 'on' : 'off' });
      if (focus) ed.focus();
    } else if (tab.kind === 'diff' && !tab.binary && tab.original && tab.modified) {
      const de = this.ensureDiffEditor();
      this.diffHost.hidden = false;
      const current = de.getModel();
      if (current?.original !== tab.original || current?.modified !== tab.modified) {
        de.setModel({ original: tab.original, modified: tab.modified });
        if (tab.view) de.restoreViewState(tab.view);
      }
      if (focus) de.getModifiedEditor().focus();
    } else {
      this.noteHost.hidden = false;
      this.renderNote(tab);
    }
    this.renderTabs();
    this.renderBar();
    this.cb.activeFileChanged(this.activeFile());
    this.cb.changed();
  }

  private renderNote(tab: Tab) {
    const actions = h(
      'div',
      { class: 'note-actions' },
      h('button', { class: 'btn', text: 'Open with default app', onclick: () => void api.shell.openPath(tab.path) }),
      h('button', { class: 'btn ghost', text: 'Show in Finder', onclick: () => api.shell.reveal(tab.path) }),
    );
    if (tab.kind === 'diff') {
      this.noteHost.replaceChildren(h('div', { class: 'note-card' }, h('p', { text: 'This file is not text, so its changes cannot be shown line by line.' }), actions));
      return;
    }
    if (tab.content === 'image' && tab.imageUrl) {
      this.noteHost.replaceChildren(
        h('div', { class: 'image-view' }, h('img', { src: tab.imageUrl, alt: basename(tab.path) }), h('div', { class: 'image-meta', text: formatBytes(tab.size ?? 0) })),
      );
      return;
    }
    const msg =
      tab.content === 'tooLarge'
        ? `This file is ${formatBytes(tab.size ?? 0)}. Tern opens text files up to 10 MB.`
        : tab.content === 'notUtf8'
          ? 'This file uses a text encoding other than UTF-8. Tern only opens UTF-8 files, so saving can never change its encoding.'
          : 'This file is not text, so Tern cannot show it.';
    this.noteHost.replaceChildren(h('div', { class: 'note-card' }, h('p', { text: msg }), actions));
  }

  private isDirty(t: Tab): boolean {
    return t.kind === 'file' && !!t.model && t.model.getAlternativeVersionId() !== t.savedVersion;
  }

  private renderTabs() {
    const names = new Map<string, number>();
    for (const t of this.tabs) names.set(basename(t.path), (names.get(basename(t.path)) ?? 0) + 1);
    const els = this.tabs.map((t) => {
      const name = basename(t.path);
      const dirty = this.isDirty(t);
      const label = h('span', { class: 'tab-name', text: name });
      const parts: (HTMLElement | null)[] = [label];
      if (t.kind === 'diff') parts.push(h('span', { class: 'tab-kind', text: t.side === 'staged' ? 'staged' : 'changes' }));
      else if ((names.get(name) ?? 0) > 1) parts.push(h('span', { class: 'tab-kind', text: basename(dirname(t.path)) }));
      const close = h('span', { class: 'tab-close', title: 'Close', 'data-close': '1', role: 'button', 'aria-label': `Close ${name}` });
      close.append(icon('close'));
      return h(
        'div',
        {
          class: `tab${t === this.active ? ' active' : ''}${dirty ? ' dirty' : ''}${t.kind === 'diff' ? ' diff' : ''}`,
          role: 'tab',
          tabindex: '0',
          'aria-selected': String(t === this.active),
          title: tildify(t.path, this.home),
          'data-key': t.key,
        },
        ...parts,
        close,
      );
    });
    this.tabsEl.replaceChildren(...els);
    this.tabsEl.querySelector('.tab.active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  private renderBar() {
    const t = this.active;
    if (!t) {
      this.barEl.replaceChildren();
      return;
    }
    // The path is clipped from the left (CSS direction: rtl); the marks keep its slashes in place.
    const path = h('div', { class: 'bar-path', text: `\u200e${tildify(t.path, this.home)}\u200e`, title: t.path });
    const right = h('div', { class: 'bar-actions' });
    let notice: HTMLElement | null = null;
    if (t.kind === 'diff') {
      notice = h('span', { class: 'bar-label', text: t.side === 'staged' ? 'Staged changes, compared with the last commit' : 'Unstaged changes, compared with the staged version' });
      if (t.file.worktree !== 'D' || t.side === 'staged') {
        right.append(h('button', { class: 'btn small', text: 'Open file', onclick: () => void this.openFile(t.path) }));
      }
    } else {
      if (t.notice === 'changedOnDisk') {
        notice = h('span', { class: 'bar-warn' }, h('span', { text: 'Changed on disk. ' }));
        right.append(
          h('button', { class: 'btn small', text: 'Reload', onclick: () => void this.reload(t, true) }),
          h('button', { class: 'btn small ghost', text: 'Keep mine', onclick: () => this.keepMine(t) }),
        );
      } else if (t.notice === 'deletedOnDisk') {
        notice = h('span', { class: 'bar-warn', text: 'Deleted on disk. Save to keep it.' });
      } else if (t.content === 'new') {
        notice = h('span', { class: 'bar-label', text: 'New file. Save to create it.' });
      } else if (t.error) {
        notice = h('span', { class: 'bar-warn', text: t.error });
      }
      const reveal = h('button', { class: 'icon-btn', title: 'Show in Finder', 'aria-label': 'Show in Finder', onclick: () => api.shell.reveal(t.path) });
      reveal.append(icon('reveal'));
      right.append(reveal);
    }
    this.barEl.replaceChildren(path, notice ?? h('span'), right);
  }

  private onTabClick(e: MouseEvent) {
    const el = (e.target as HTMLElement).closest<HTMLElement>('.tab');
    const tab = el && this.tabs.find((t) => t.key === el.dataset.key);
    if (!tab) return;
    if ((e.target as HTMLElement).closest('[data-close]')) void this.close(tab);
    else {
      if (tab.kind === 'diff') void this.loadDiff(tab).then((open) => open && this.activate(tab, true));
      else this.activate(tab, true);
    }
  }

  // ---------- closing and saving ----------

  async closeActive(): Promise<boolean> {
    return this.active ? this.close(this.active) : false;
  }

  async close(tab: Tab): Promise<boolean> {
    if (this.isDirty(tab)) {
      const choice = await api.dialog.confirm({
        message: `Save changes to ${basename(tab.path)}?`,
        detail: 'Your changes will be lost if you close without saving.',
        buttons: ['Save', "Don't save", 'Cancel'],
      });
      if (choice === 2) return false;
      if (choice === 0 && !(await this.save(tab as FileTab))) return false;
    }
    const i = this.tabs.indexOf(tab);
    if (i === -1) return false;
    this.tabs.splice(i, 1);
    if (tab.kind === 'file') {
      if (this.editor?.getModel() === tab.model) this.editor.setModel(null);
      tab.model?.dispose();
      tab.model = null;
    } else {
      const m = this.diffEditor?.getModel();
      if (m && (m.original === tab.original || m.modified === tab.modified)) this.diffEditor!.setModel(null);
      tab.original?.dispose();
      tab.modified?.dispose();
      tab.original = null;
      tab.modified = null;
    }
    if (this.active === tab) {
      this.active = null;
      const next = this.tabs[Math.min(i, this.tabs.length - 1)];
      if (next) this.activate(next, this.hasFocus());
      else {
        this.renderTabs();
        this.renderBar();
        this.cb.activeFileChanged(null);
        this.cb.changed();
      }
    } else {
      this.renderTabs();
      this.cb.changed();
    }
    return true;
  }

  async saveActive(): Promise<boolean> {
    const t = this.active;
    if (t?.kind !== 'file' || !t.model) return false;
    // Saving an unchanged file would only rewrite it.
    if (!this.isDirty(t) && t.content === 'text' && !t.notice) return true;
    return this.save(t);
  }

  private async save(t: FileTab): Promise<boolean> {
    if (!t.model) return false;
    const value = t.model.getValue(undefined, true);
    const version = t.model.getAlternativeVersionId();
    let r = await api.fs.writeFile(t.path, value, t.content === 'new' ? 'absent' : t.mtimeMs, false);
    if (!r.ok && r.reason === 'changedOnDisk') {
      const choice = await api.dialog.confirm({
        message: t.content === 'new' ? `${basename(t.path)} already exists.` : `${basename(t.path)} changed on disk.`,
        detail:
          t.content === 'new'
            ? 'Another program created this file after you opened it here. Replace it with your version?'
            : 'Another program changed this file after you opened it. Replace it with your version?',
        buttons: ['Replace', 'Cancel'],
      });
      if (choice !== 0) return false;
      r = await api.fs.writeFile(t.path, value, null, true);
    }
    if (!r.ok) {
      t.error = r.reason === 'error' ? `Could not save: ${r.message}` : 'Could not save.';
      this.renderBar();
      return false;
    }
    t.error = undefined;
    t.mtimeMs = r.mtimeMs;
    t.savedVersion = version;
    t.content = 'text';
    t.notice = null;
    this.renderTabs();
    if (t === this.active) this.renderBar();
    return true;
  }

  private keepMine(t: FileTab) {
    t.notice = null;
    t.dismissedMtimeMs = t.diskMtimeMs;
    // Saving will ask before replacing the newer copy on disk.
    this.renderBar();
  }

  private async reload(t: FileTab, force: boolean) {
    const c = await api.fs.readFile(t.path);
    if (c.kind === 'missing') {
      t.notice = 'deletedOnDisk';
    } else if (c.kind === 'text' && t.model) {
      if (!force && this.isDirty(t)) {
        t.notice = 'changedOnDisk';
        t.diskMtimeMs = c.mtimeMs;
      } else {
        if (t.model.getValue(undefined, true) !== c.content) {
          // An edit (rather than setValue) keeps undo history and the cursor.
          t.model.pushEditOperations([], [{ range: t.model.getFullModelRange(), text: c.content }], () => null);
        }
        t.savedVersion = t.model.getAlternativeVersionId();
        t.mtimeMs = c.mtimeMs;
        t.notice = null;
        t.content = 'text';
      }
    } else if (c.kind === 'image') {
      t.imageUrl = c.dataUrl;
      t.mtimeMs = c.mtimeMs;
      t.size = c.size;
      if (t === this.active) this.renderNote(t);
    } else {
      t.mtimeMs = c.mtimeMs;
    }
    this.renderTabs();
    if (t === this.active) this.renderBar();
  }

  /** Pick up changes other programs made to open files. */
  async checkDisk() {
    const files = this.tabs.filter((t): t is FileTab => t.kind === 'file' && t.content !== 'new');
    if (!files.length) return;
    const stats = await api.fs.stat(files.map((t) => t.path));
    for (const t of files) {
      if (!this.tabs.includes(t)) continue;
      const m = stats[t.path];
      if (m === null || m === undefined) {
        if (t.notice !== 'deletedOnDisk') {
          t.notice = 'deletedOnDisk';
          if (t === this.active) this.renderBar();
        }
        continue;
      }
      const changed = t.mtimeMs === null || Math.abs(m - t.mtimeMs) > 1;
      if (changed && t.notice !== 'changedOnDisk' && m !== t.dismissedMtimeMs) await this.reload(t, false);
      else if (!changed && t.notice === 'deletedOnDisk') {
        t.notice = null;
        if (t === this.active) this.renderBar();
      }
    }
  }
}
