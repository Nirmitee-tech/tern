// Tern's website: the few things on the page that move or answer a click.
// Without this file the page still reads in full: charts show their final state and every step its screenshot.

const reduce = matchMedia('(prefers-reduced-motion: reduce)');

// The nav gets its hairline once the page scrolls under it, and opens as a menu on narrow screens.
const nav = document.querySelector('.nav');
const toggle = nav.querySelector('.nav__toggle');
const marker = document.createElement('div');
marker.style.cssText = 'position:absolute;top:0;left:0;width:1px;height:1px;pointer-events:none';
document.body.prepend(marker);
new IntersectionObserver(([e]) => nav.classList.toggle('is-stuck', !e.isIntersecting)).observe(marker);

const setMenu = (open) => {
  nav.classList.toggle('is-open', open);
  toggle.setAttribute('aria-expanded', String(open));
};
toggle.addEventListener('click', () => setMenu(!nav.classList.contains('is-open')));
nav.querySelectorAll('.nav__links a').forEach((a) => a.addEventListener('click', () => setMenu(false)));
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && nav.classList.contains('is-open')) {
    setMenu(false);
    toggle.focus();
  }
});

// Memory charts fill, one column of blocks at a time, the first time they are seen.
const seen = new IntersectionObserver((entries) => {
  for (const e of entries) {
    if (!e.isIntersecting) continue;
    e.target.classList.add('is-in');
    seen.unobserve(e.target);
  }
}, { threshold: 0.4 });
document.querySelectorAll('[data-fill]').forEach((el) => seen.observe(el));

// The million-line replay: both bars grow at the same rate; Tern's stops at 3.0 s, Terminal's at 14.7 s.
const race = document.querySelector('[data-race]');
if (race) {
  const SPAN = 15; // seconds across the track
  const SPEED = 4; // replayed at four times speed
  const lanes = [...race.querySelectorAll('[data-secs]')].map((el) => ({
    secs: Number(el.dataset.secs),
    bar: el.querySelector('.race__bar'),
    time: el.querySelector('[data-time]'),
  }));
  const end = Math.max(...lanes.map((l) => l.secs));
  let frame = 0;

  const show = (t) => {
    for (const l of lanes) {
      const s = Math.min(t, l.secs);
      l.bar.style.transform = `scaleX(${s / SPAN})`;
      l.time.textContent = `${s.toFixed(1)} s`;
    }
  };
  const run = () => {
    cancelAnimationFrame(frame);
    if (reduce.matches) return show(end);
    const start = performance.now();
    const tick = (now) => {
      const t = ((now - start) / 1000) * SPEED;
      show(Math.min(t, end));
      if (t < end) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
  };

  if (!reduce.matches) show(0);
  new IntersectionObserver(([e], io) => {
    if (!e.isIntersecting) return;
    io.disconnect();
    run();
  }, { threshold: 0.6 }).observe(race);
  race.querySelector('[data-race-replay]').addEventListener('click', run);
}

// Workflow: the step in the middle of the screen picks the screenshot beside it.
const flow = document.querySelector('[data-flow]');
if (flow) {
  const steps = [...flow.querySelectorAll('.flow__step')];
  const shots = [...flow.querySelectorAll('.flow__stage img')];
  const pick = (i) => {
    steps.forEach((s, k) => s.classList.toggle('is-active', k === i));
    shots.forEach((s, k) => s.classList.toggle('is-active', k === i));
  };
  const io = new IntersectionObserver((entries) => {
    for (const e of entries) if (e.isIntersecting) pick(steps.indexOf(e.target));
  }, { rootMargin: '-45% 0px -45% 0px' });
  steps.forEach((s) => io.observe(s));
}

// Copy an install command: every element data-copy matches, one per line (Homebrew's is two).
for (const btn of document.querySelectorAll('[data-copy]')) {
  const sources = [...document.querySelectorAll(btn.dataset.copy)];
  const label = btn.querySelector('.copy__label');
  const status = btn.closest('.term')?.querySelector('[data-copy-status]');
  let timer = 0;
  btn.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(sources.map((s) => s.textContent.trim()).join('\n'));
      btn.classList.add('is-copied');
      label.textContent = 'Copied';
      if (status) status.textContent = 'Copied the install command.';
    } catch {
      // No clipboard access (an http page, or permission refused): select the command so ⌘C copies it.
      const range = document.createRange();
      range.setStartBefore(sources[0]);
      range.setEndAfter(sources.at(-1));
      const sel = getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
      label.textContent = 'Press ⌘C';
      if (status) status.textContent = 'The install command is selected. Press Command C to copy it.';
    }
    clearTimeout(timer);
    timer = setTimeout(() => {
      btn.classList.remove('is-copied');
      label.textContent = 'Copy';
    }, 2000);
  });
}
