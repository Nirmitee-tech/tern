// Checks the running version and reporting an issue through the control socket (TERN_TEST=1), with real clicks: the
// line under the project list, the same under the collapsed list and in the bar on top, Settings > About Tern with
// what is new in this version, and Report an issue there, in the footer and in the command palette.
// Tern notes the pages it would open instead of opening them. (tests/update.mjs checks that an installed update
// changes none of it.)
// Uses your clipboard (it is put back).
// Build first: cargo build --features test-support   Usage: node tests/about.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { cleanUp } from './fixtures/cleanup.mjs';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-about-'));
const ud = path.join(work, 'ud');
fs.mkdirSync(ud);
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'about', folder: work, terminals: [{ id: 't1', cwd: work }], activeTerminalId: 't1', openFiles: [], layout }] }));
// Links in terminals open in Chrome here; Tern's own pages must not.
fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ openLinksIn: 'chrome' }));

const version = /^version = "(.*)"/m.exec(fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8'))[1];
const REPOSITORY = 'https://github.com/Nirmitee-tech/tern';
const NEW_ISSUE = `${REPOSITORY}/issues/new/choose`;

// Where things are in the window (1400 × 880).
const FOOTER = { version: { x: 28, y: 867 }, report: { x: 158, y: 867 }, settings: { x: 199, y: 838 } };
const COLLAPSED = { version: { x: 26, y: 865 }, report: { x: 26, y: 810 } };
const TOP = { version: { x: 1310, y: 60 }, report: { x: 1348, y: 60 } };
const PAGE = { copy: { x: 862, y: 209 }, repository: { x: 862, y: 327 }, report: { x: 849, y: 395 } };

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const clipboard = () => execFileSync('pbpaste', { encoding: 'utf8' });
const setClipboard = (text) => execFileSync('pbcopy', { input: text });

async function connect() {
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    try {
      const c = await new Promise((res, rej) => { const s = net.connect(path.join(ud, 'tern.sock'), () => res(s)); s.once('error', rej); });
      let buf = '';
      const w = [];
      c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
      return { send: (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); }), close: () => c.end() };
    } catch {}
  }
  throw new Error('no control socket');
}

const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1' }, stdio: 'ignore' });
const before = clipboard();
try {
  const { send, close } = await connect();
  const waitFor = async (pred, ms = 5000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await send({ cmd: 'state' });
      if (pred(s)) return s;
      await sleep(100);
    }
    return s;
  };
  const click = (p) => send({ cmd: 'mouse', kind: 'click', ...p });
  const shot = async (name) => {
    await sleep(300);
    await send({ cmd: 'screenshot', path: path.join(shots, name) });
  };
  const page = (s) => s.workspaces[0].settingsPage;
  // Runs `act` and checks the one page it opens.
  const opens = async (act, url, what) => {
    const n = (await send({ cmd: 'state' })).opened.length;
    await act();
    const s = await waitFor((s) => s.opened.length > n, 3000);
    const got = s.opened.slice(n);
    check(got.length === 1 && got[0].url === url && got[0].browser === 'system', `${what} (${JSON.stringify(got)})`);
  };
  // Clicks the version and checks that Settings > About Tern shows; then back to the terminals.
  const showsAbout = async (at, what) => {
    await click(at);
    const s = await waitFor((s) => page(s) === 'about', 3000);
    check(page(s) === 'about', `${what} (${page(s)})`);
    await send({ cmd: 'key', key: 'escape' });
    await waitFor((s) => page(s) === null, 3000);
  };

  let s = await waitFor((s) => s.workspaces[0]?.terminals.length === 1);
  check(s.about.version === version && s.update.current === version, `the running version is Cargo.toml's (${s.about.version})`);
  await shot('about-1-footer.png');

  // Under the project list.
  await opens(() => click(FOOTER.report), NEW_ISSUE, "Report an issue under the project list opens GitHub's template chooser, in the default browser");
  await showsAbout(FOOTER.version, 'the version under the project list opens Settings > About Tern');
  await click(FOOTER.settings);
  s = await waitFor((s) => page(s) !== null, 3000);
  check(page(s) !== null, `the settings button above them still opens Settings (${page(s)})`);
  await send({ cmd: 'key', key: 'escape' });
  await waitFor((s) => page(s) === null, 3000);

  await send({ cmd: 'action', name: 'toggle_sidebar' });
  await waitFor((s) => s.workspaces[0].railCollapsed);
  await shot('about-2-collapsed.png');
  await opens(() => click(COLLAPSED.report), NEW_ISSUE, 'so does its icon under the collapsed list');
  await showsAbout(COLLAPSED.version, 'and the version there opens About Tern');
  await send({ cmd: 'action', name: 'toggle_sidebar' });

  await send({ cmd: 'settings', op: 'projects', value: 'top' });
  await waitFor((s) => s.workspaces[0].projectsOnTop);
  await shot('about-3-top.png');
  await opens(() => click(TOP.report), NEW_ISSUE, 'so does its icon with the projects on top');
  await showsAbout(TOP.version, 'and the version there opens About Tern');
  await send({ cmd: 'settings', op: 'projects', value: 'left' });

  await send({ cmd: 'key', key: 'p', mods: 'cmd-shift' });
  await waitFor((s) => s.workspaces[0].palette, 3000);
  await send({ cmd: 'palette', op: 'query', value: 'feedback' });
  s = await waitFor((s) => s.workspaces[0].palette?.query === 'feedback' && s.workspaces[0].palette.selected === 0, 3000);
  check(JSON.stringify(s.workspaces[0].palette?.items) === '["Report an issue"]', `Report an issue is in the command palette (${JSON.stringify(s.workspaces[0].palette?.items)})`);
  await shot('about-4-palette.png');
  await opens(() => send({ cmd: 'key', key: 'enter' }), NEW_ISSUE, 'and Enter opens the same page');

  // Settings > About Tern: the notes are this version's, and its links go to GitHub.
  await send({ cmd: 'settings_page', op: 'open' });
  await send({ cmd: 'settings_page', op: 'section', value: 'about' });
  s = await waitFor((s) => page(s) === 'about', 3000);
  const file = fs.readFileSync(path.join(root, 'assets/whats-new.md'), 'utf8');
  const listed = s.about.whatsNew.flatMap((p) => p.changes);
  const written = file.startsWith(`# ${version}\n`) ? file.split('\n').filter((l) => l.startsWith('- ')).map((l) => l.slice(2)) : [];
  check(JSON.stringify(listed) === JSON.stringify(written), `What's new lists the notes of ${version}, or none if they are another version's (${listed.length})`);
  await shot('about-5-page.png');
  await opens(() => click(PAGE.repository), REPOSITORY, 'the GitHub repository link opens it');
  await opens(() => click(PAGE.report), NEW_ISSUE, '"Have an issue? Click here" opens the template chooser');
  setClipboard('nothing yet');
  await click(PAGE.copy);
  for (let i = 0; i < 20 && clipboard() === 'nothing yet'; i++) await sleep(100);
  const copied = clipboard();
  check(new RegExp(`^Tern ${version.replaceAll('.', '\\.')}, macOS \\d+[\\d.]*, .+$`).test(copied), `Copy copies the versions for a report (${JSON.stringify(copied)})`);
  check(!copied.includes(os.userInfo().username) && !copied.includes(os.homedir()) && !copied.includes(work), 'and nothing of yours');

  await send({ cmd: 'quit' });
  close();
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  setClipboard(before);
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
