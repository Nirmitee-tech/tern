import { FitAddon } from '@xterm/addon-fit';
import { WebLinksAddon } from '@xterm/addon-web-links';
import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal, type ILink, type ITheme } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import { findPathCandidates, resolvePath, tildify } from '../shared/paths.ts';
import type { PtyInfo, TerminalState } from '../shared/types.ts';
import { api, h } from './dom.ts';

export const TERMINAL_THEME: ITheme = {
  background: '#171b24',
  foreground: '#d8dde6',
  cursor: '#e9a84c',
  cursorAccent: '#171b24',
  selectionBackground: '#3a5a80aa',
  selectionInactiveBackground: '#3a5a8055',
  black: '#2a3140',
  red: '#e5806f',
  green: '#8cc67a',
  yellow: '#e9c46a',
  blue: '#7fb0e6',
  magenta: '#c792ea',
  cyan: '#6cc4c4',
  white: '#c8cfdb',
  brightBlack: '#606a7e',
  brightRed: '#f09a8b',
  brightGreen: '#a6d996',
  brightYellow: '#f2d389',
  brightBlue: '#9cc5f0',
  brightMagenta: '#d8acf2',
  brightCyan: '#8ed8d8',
  brightWhite: '#f2f4f8',
};

export const MONO_FONT = '"JetBrains Mono", "SF Mono", Menlo, monospace';

/** Custom escape sequence the `tern` shell command prints to open files: ESC ] 7777 ; open ; <path> BEL */
const OSC_TERN = 7777;

export interface TerminalCallbacks {
  openFile(path: string, line?: number, column?: number): void;
  focused(view: TerminalView): void;
}

export class TerminalView {
  readonly el: HTMLDivElement;
  readonly term: Terminal;
  private readonly fitAddon = new FitAddon();
  ptyId: string | null = null;
  info: PtyInfo | null = null;
  exited = false;
  /** Set when the saved folder was missing and the shell started in `fallbackCwd` instead. */
  private missing: { saved: string; fallbackCwd: string } | null = null;
  /** Folder the shell actually started in, until the first folder report arrives. */
  private startedIn: string | null = null;

  constructor(
    public state: TerminalState,
    host: HTMLElement,
    private readonly home: string,
    private readonly cb: TerminalCallbacks,
    fontSize: number,
  ) {
    this.el = h('div', { class: 'term-host' });
    host.append(this.el);
    this.term = new Terminal({
      fontFamily: MONO_FONT,
      fontSize,
      lineHeight: 1.25,
      cursorBlink: true,
      cursorStyle: 'bar',
      cursorInactiveStyle: 'outline',
      scrollback: 10_000,
      theme: TERMINAL_THEME,
      allowProposedApi: true,
      macOptionClickForcesSelection: true,
      drawBoldTextInBrightColors: false,
      smoothScrollDuration: 0,
    });
    this.term.loadAddon(this.fitAddon);
    this.term.loadAddon(
      new WebLinksAddon((e, uri) => {
        if (e.metaKey) api.shell.openExternal(uri);
      }),
    );
    this.term.open(this.el);
    try {
      const gl = new WebglAddon();
      gl.onContextLoss(() => gl.dispose());
      this.term.loadAddon(gl);
    } catch {
      /* falls back to the DOM renderer */
    }
    this.installFileLinks();
    this.installKeys();
    this.term.parser.registerOscHandler(OSC_TERN, (data) => {
      if (data.startsWith('open;')) {
        const p = data.slice(5);
        if (p.startsWith('/')) this.cb.openFile(resolvePath('/', p, this.home));
      }
      return true;
    });
    this.term.textarea?.addEventListener('focus', () => this.cb.focused(this));
  }

  get cwd(): string {
    return this.info?.cwd ?? this.startedIn ?? this.state.cwd;
  }

  /**
   * Folder to save for this terminal. While it is still in the fallback folder, that is the
   * original folder, so a drive that is not connected right now does not lose the path.
   */
  get savedCwd(): string {
    if (this.missing && this.cwd === this.missing.fallbackCwd) return this.missing.saved;
    this.missing = null;
    return this.cwd;
  }

  /** Folder shown by the file browser and git panel: the repository root, or the current folder. */
  get root(): string {
    return this.info?.root ?? this.cwd;
  }

  async start() {
    this.fit();
    const r = await api.pty.create({ cwd: this.state.cwd, cols: this.term.cols, rows: this.term.rows });
    this.ptyId = r.id;
    if (r.missingCwd) {
      this.missing = { saved: r.missingCwd, fallbackCwd: r.cwd };
      this.term.write(
        `\x1b[2mFolder not found: ${tildify(r.missingCwd, this.home)}. Started in ${tildify(r.cwd, this.home)}.\x1b[0m\r\n`,
      );
    }
    this.startedIn = r.cwd;
    if (!r.missingCwd) this.state.cwd = r.cwd;
    this.term.onData((d) => api.pty.write(r.id, d));
    this.term.onResize(({ cols, rows }) => api.pty.resize(r.id, cols, rows));
    return r;
  }

  private installKeys() {
    this.term.attachCustomKeyEventHandler((e) => {
      if (e.type !== 'keydown' || !this.ptyId) return true;
      const send = (seq: string) => {
        e.preventDefault();
        api.pty.write(this.ptyId!, seq);
        return false;
      };
      const only = (meta: boolean, alt: boolean, shift: boolean) =>
        e.metaKey === meta && e.altKey === alt && e.shiftKey === shift && !e.ctrlKey;
      // Mac text-editing keys, mapped to what shells understand.
      if (only(true, false, false)) {
        if (e.key === 'ArrowLeft') return send('\x01'); // start of line
        if (e.key === 'ArrowRight') return send('\x05'); // end of line
        if (e.key === 'Backspace') return send('\x15'); // delete to start of line
      }
      if (only(false, true, false)) {
        if (e.key === 'ArrowLeft') return send('\x1bb'); // word left
        if (e.key === 'ArrowRight') return send('\x1bf'); // word right
        if (e.key === 'Backspace') return send('\x17'); // delete word
      }
      if (only(false, false, true) && e.key === 'Enter') return send('\x1b\r'); // newline without running
      return true;
    });
  }

  private installFileLinks() {
    this.term.registerLinkProvider({
      provideLinks: (y, callback) => {
        const line = this.term.buffer.active.getLine(y - 1);
        if (!line) return callback(undefined);
        const text = line.translateToString(true);
        const found = findPathCandidates(text).slice(0, 20);
        if (!found.length) return callback(undefined);
        const base = this.cwd;
        const abs = found.map((c) => resolvePath(base, c.path, this.home));
        void api.fs.exists(abs).then((kinds) => {
          const links: ILink[] = [];
          found.forEach((c, i) => {
            if (kinds[abs[i]] !== 'file') return;
            links.push({
              text: c.text,
              range: { start: { x: c.start + 1, y }, end: { x: c.start + c.text.length, y } },
              decorations: { underline: true, pointerCursor: true },
              activate: (e) => {
                if (e.metaKey) this.cb.openFile(abs[i], c.line, c.column);
              },
            });
          });
          callback(links.length ? links : undefined);
        });
      },
    });
  }

  write(data: string) {
    this.term.write(data);
  }

  fit() {
    if (!this.el.isConnected || this.el.clientWidth === 0) return;
    try {
      this.fitAddon.fit();
    } catch {
      /* not measurable yet */
    }
  }

  setActive(active: boolean) {
    this.el.classList.toggle('active', active);
    if (active) this.fit();
  }

  setFontSize(size: number) {
    this.term.options.fontSize = size;
    this.fit();
  }

  focus() {
    this.term.focus();
  }

  hasFocus(): boolean {
    return !!this.term.textarea && document.activeElement === this.term.textarea;
  }

  clear() {
    this.term.clear();
  }

  selectAll() {
    this.term.selectAll();
  }

  kill() {
    if (this.ptyId && !this.exited) api.pty.kill(this.ptyId);
  }

  dispose() {
    this.kill();
    this.term.dispose();
    this.el.remove();
  }
}
