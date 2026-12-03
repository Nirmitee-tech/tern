import { abbreviatePath } from '../shared/paths.ts';
import type { MenuCommand, Workspace } from '../shared/types.ts';
import { timeAgo } from '../shared/workspace.ts';
import { api, h, icon } from './dom.ts';

type Listed = Workspace & { isOpen: boolean };

/** Shown in a window with no workspace: open a folder, or reopen a recent workspace. */
export class WelcomeView {
  private readonly list: HTMLElement;

  constructor(
    private readonly home: string,
    mount: HTMLElement,
  ) {
    const openBtn = h('button', { class: 'btn primary', onclick: () => void api.workspace.openFolder() });
    openBtn.append(icon('files'), h('span', { text: 'Open folder' }), h('kbd', { text: '⌘O' }));
    this.list = h('div', { class: 'recent-list' });
    const page = h(
      'div',
      { class: 'welcome' },
      h('header', { class: 'titlebar welcome-bar' }),
      h(
        'div',
        { class: 'welcome-inner' },
        h('h1', { class: 'wordmark' }, h('span', { text: 'tern' }), h('span', { class: 'wordmark-cursor', 'aria-hidden': 'true' })),
        h('p', { class: 'lede', text: 'Your terminals, saved with their folders. Open a folder to start, or pick up where you left off.' }),
        h('div', { class: 'welcome-actions' }, openBtn),
        this.list,
      ),
    );
    mount.replaceChildren(page);
    document.title = 'Tern';
    api.onMenu((cmd: MenuCommand) => {
      if (cmd === 'newTerminal' || cmd === 'newTerminalInFolder') void api.workspace.openFolder();
      else if (cmd === 'closeTab') window.close();
    });
    window.addEventListener('focus', () => void this.render());
  }

  async render() {
    const items = await api.workspace.list();
    if (!items.length) {
      this.list.replaceChildren(
        h('p', { class: 'recent-empty', text: 'Workspaces you open show up here, with every terminal and the folder it was in.' }),
      );
      return;
    }
    this.list.replaceChildren(h('h2', { class: 'recent-title', text: 'Recent' }), ...items.map((w) => this.row(w)));
  }

  private row(w: Listed): HTMLElement {
    const paths = w.terminals.length ? [...new Set(w.terminals.map((t) => t.cwd))] : [w.folder].filter(Boolean);
    const chips = h('div', { class: 'recent-paths' });
    for (const p of paths.slice(0, 4)) chips.append(h('span', { class: 'path-chip', text: abbreviatePath(p, this.home), title: p }));
    if (paths.length > 4) chips.append(h('span', { class: 'path-more', text: `and ${paths.length - 4} more` }));
    const count = w.terminals.length;
    const countText = count === 0 ? 'no terminals open' : count === 1 ? '1 terminal' : `${count} terminals`;
    const meta = w.isOpen ? 'Open in another window' : timeAgo(w.lastOpenedAt);
    const remove = h('button', {
      class: 'icon-btn recent-remove',
      title: 'Remove from recent',
      'aria-label': `Remove ${w.name} from recent`,
      hidden: w.isOpen,
      onclick: async (e: MouseEvent) => {
        e.stopPropagation();
        if (await api.workspace.remove(w.id)) void this.render();
      },
    });
    remove.append(icon('close'));
    const open = h(
      'button',
      { class: 'recent-open', onclick: () => void api.workspace.open(w.id) },
      h(
        'div',
        { class: 'recent-head' },
        h('span', { class: 'recent-name', text: w.name }),
        h('span', { class: 'recent-count', text: countText }),
        h('span', { class: 'recent-when', text: meta }),
      ),
      chips,
    );
    return h('div', { class: 'recent-row' }, open, remove);
  }
}
