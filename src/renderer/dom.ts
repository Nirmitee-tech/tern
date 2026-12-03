import type { TernApi } from '../preload/preload.ts';

declare global {
  interface Window {
    tern: TernApi;
  }
}

export const api = window.tern;

type Child = Node | string | null | undefined | false;
type Props = {
  class?: string;
  text?: string;
  title?: string;
  html?: string;
  [key: string]: unknown;
};

/** Create an element. `on*` props become listeners; other props become attributes. */
export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Props = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (key === 'class') el.className = String(value);
    else if (key === 'text') el.textContent = String(value);
    else if (key === 'html') el.innerHTML = String(value);
    else if (key.startsWith('on') && typeof value === 'function') {
      el.addEventListener(key.slice(2).toLowerCase(), value as EventListener);
    } else el.setAttribute(key, value === true ? '' : String(value));
  }
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}

// Icons are drawn on a 24px grid with a 1.6px stroke; they inherit the text color.
const ICONS = {
  files:
    '<path d="M3.5 6.5A1.5 1.5 0 0 1 5 5h4l2 2h8a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z"/>',
  git: '<circle cx="6.5" cy="5.5" r="2"/><circle cx="6.5" cy="18.5" r="2"/><circle cx="17.5" cy="8" r="2"/><path d="M6.5 7.5v9M17.5 10c0 4-4.5 3.5-9.6 7"/>',
  plus: '<path d="M12 5.5v13M5.5 12h13"/>',
  close: '<path d="M7 7l10 10M17 7L7 17"/>',
  refresh: '<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>',
  reveal: '<path d="M13.5 4.5h6v6"/><path d="M19.5 4.5l-8 8"/><path d="M17.5 13.5v5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1h5"/>',
  terminal: '<path d="M5.5 7.5l4.5 4.5-4.5 4.5"/><path d="M12.5 17h6"/>',
  chevron: '<path d="M9.5 6.5l5.5 5.5-5.5 5.5"/>',
  folderPlus:
    '<path d="M3.5 6.5A1.5 1.5 0 0 1 5 5h4l2 2h8a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z"/><path d="M12 10v6M9 13h6"/>',
  collapse: '<path d="M8 4.5l4 4 4-4M8 19.5l4-4 4 4"/>',
  file: '<path d="M6.5 3.5h7l4 4v13h-11z"/><path d="M13.5 3.5v4h4"/>',
  caret: '<path d="M7.5 10l4.5 4.5 4.5-4.5"/>',
} as const;

export type IconName = keyof typeof ICONS;

export function icon(name: IconName, cls = ''): SVGSVGElement {
  const wrap = document.createElement('span');
  wrap.innerHTML = `<svg class="icon ${cls}" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name]}</svg>`;
  return wrap.firstElementChild as SVGSVGElement;
}

export interface MenuItem {
  label?: string;
  hint?: string;
  disabled?: boolean;
  separator?: boolean;
  onClick?: () => void;
}

let closeOpenMenu: (() => void) | null = null;

/** A small dropdown menu below `anchor`. Closes on Escape, outside click or choosing an item. */
export function showMenu(anchor: HTMLElement, items: MenuItem[]) {
  closeOpenMenu?.();
  const menu = h('div', { class: 'menu', role: 'menu' });
  for (const item of items) {
    if (item.separator) {
      menu.append(h('div', { class: 'menu-sep', role: 'separator' }));
      continue;
    }
    const btn = h(
      'button',
      { class: 'menu-item', role: 'menuitem', disabled: item.disabled },
      h('span', { class: 'menu-label', text: item.label ?? '' }),
      item.hint ? h('span', { class: 'menu-hint', text: item.hint }) : null,
    );
    btn.addEventListener('click', () => {
      close();
      item.onClick?.();
    });
    menu.append(btn);
  }
  document.body.append(menu);
  const r = anchor.getBoundingClientRect();
  const width = menu.offsetWidth;
  menu.style.left = `${Math.min(r.left, window.innerWidth - width - 8)}px`;
  menu.style.top = `${r.bottom + 4}px`;
  (menu.querySelector('button:not([disabled])') as HTMLButtonElement | null)?.focus();

  const onDown = (e: MouseEvent) => {
    if (!menu.contains(e.target as Node)) close();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      close();
      anchor.focus();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const btns = [...menu.querySelectorAll<HTMLButtonElement>('button:not([disabled])')];
      const i = btns.indexOf(document.activeElement as HTMLButtonElement);
      const next = e.key === 'ArrowDown' ? (i + 1) % btns.length : (i - 1 + btns.length) % btns.length;
      btns[next]?.focus();
    }
  };
  function close() {
    menu.remove();
    document.removeEventListener('mousedown', onDown, true);
    document.removeEventListener('keydown', onKey, true);
    closeOpenMenu = null;
  }
  setTimeout(() => {
    document.addEventListener('mousedown', onDown, true);
    document.addEventListener('keydown', onKey, true);
  });
  closeOpenMenu = close;
}

/** Replace `el`'s text with an input; resolves with the new value, or null when cancelled. */
export function editInline(el: HTMLElement, value: string, cls = 'inline-input'): Promise<string | null> {
  return new Promise((resolve) => {
    const input = h('input', { class: cls, value, spellcheck: 'false' });
    const prev = [...el.childNodes];
    el.replaceChildren(input);
    input.focus();
    input.select();
    let done = false;
    const finish = (result: string | null) => {
      if (done) return;
      done = true;
      el.replaceChildren(...prev);
      resolve(result);
    };
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') finish(input.value.trim() || null);
      else if (e.key === 'Escape') finish(null);
    });
    input.addEventListener('blur', () => finish(input.value.trim() || null));
    input.addEventListener('click', (e) => e.stopPropagation());
    input.addEventListener('dblclick', (e) => e.stopPropagation());
  });
}

/** Drag handle that reports the pointer's movement since the drag started. */
export function makeSplitter(el: HTMLElement, onMove: (dx: number, dy: number) => void, onEnd: () => void) {
  el.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    const x0 = e.clientX;
    const y0 = e.clientY;
    document.body.classList.add('dragging');
    el.classList.add('active');
    const move = (ev: PointerEvent) => onMove(ev.clientX - x0, ev.clientY - y0);
    const up = () => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      document.body.classList.remove('dragging');
      el.classList.remove('active');
      onEnd();
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
  });
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} bytes`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
