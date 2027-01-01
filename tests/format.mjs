// Checks Format document where the file's type doesn't say what to do, through the control socket (TERN_TEST=1): a new
// file asks what to format it as, with the likely format picked; JSON and XML are formatted with nothing installed;
// Undo takes it back; text that isn't valid stays as it is; only the selected part of a file changes, in the file's own
// indentation. A stand-in for prettier, put in the project midway, shows what a formatter is given.
// Build first: cargo build --features test-support   Usage: node tests/format.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { spawn } from 'node:child_process';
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
const work = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'tern-format-'));
const proj = path.join(work, 'proj');
const ud = path.join(work, 'ud');
const zdot = path.join(work, 'zdot');
for (const d of [proj, ud, zdot]) fs.mkdirSync(d, { recursive: true });
// Longer than a line, so prettier, if this Mac has it, breaks it up as Tern does.
const data = { name: 'Ada Lovelace', age: 36, skills: ['Python', 'React', 'Kafka'], active: true, address: { city: 'London', street: 'St James Square' } };
const compressed = JSON.stringify(data);
const notes = `# Notes\n\nA reply:\n\n${compressed}\n\nThe end.\n`;
fs.writeFileSync(path.join(proj, 'notes.md'), notes);
fs.writeFileSync(path.join(proj, 'data.json'), compressed);
fs.writeFileSync(path.join(proj, 'app.ts'), 'function f() {\n    one();two();\n}\n');
const layout = { panel: null, panelWidth: 280, railWidth: 220, editorFraction: 0.6 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'format', folder: proj, terminals: [{ id: 't1', cwd: proj }], activeTerminalId: 't1', openFiles: [], layout }] }));

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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

const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: '/bin/zsh', ZDOTDIR: zdot }, stdio: 'ignore' });
try {
  const { send, close } = await connect();
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const waitFor = async (pred, ms = 6000) => {
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < ms) {
      s = await state();
      if (pred(s)) return s;
      await sleep(100);
    }
    return s;
  };
  const key = (k, mods) => send({ cmd: 'key', key: k, mods });
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, name) });
  const query = (q) => send({ cmd: 'palette', op: 'query', value: q });

  const picked = (s) => s.palette?.items[s.palette.selected];
  // Opens the list for the text on screen, and waits until `expected` is picked (the row is, just after the list is
  // first drawn) and what formats each is known.
  const ask = async (expected) => {
    await send({ cmd: 'action', name: 'format_document' });
    return waitFor((s) => s.palette?.mode === 'format' && picked(s) === expected && s.palette.formatters.length > 0, 8000);
  };
  const set = (text) => send({ cmd: 'editor_set', text });
  const same = (text) => { try { return JSON.stringify(JSON.parse(text)) === compressed; } catch { return false; } };

  await waitFor((s) => s.terminals.length === 1 && s.terminals[0].screen.trim().length > 0, 8000);

  // A new file: nothing to format, then compressed JSON, through the command palette with real keys.
  await send({ cmd: 'action', name: 'new_text_file' });
  await waitFor((s) => s.tabs.includes('Untitled-1'));
  await send({ cmd: 'action', name: 'format_document' });
  let s = await waitFor((s) => s.notice);
  check(s.notice?.text === 'Untitled-1 is empty, so there is nothing to format.' && !s.palette, `an empty file has nothing to format (${s.notice?.text})`);
  await set(compressed);
  await key('p', 'cmd-shift');
  await waitFor((s) => s.palette);
  await query('format');
  await waitFor((s) => s.palette?.query === 'format' && s.palette.selected === 0);
  await key('enter');
  s = await waitFor((s) => s.palette?.mode === 'format' && s.palette.selected != null && s.palette.formatters.length > 0, 8000);
  check(s.palette?.mode === 'format' && s.palette.items.length === 15, `Format document in a new file asks what to format it as (${s.palette?.items})`);
  check(picked(s) === 'JSON', `JSON is picked for text that looks like it (${picked(s)})`);
  const by = (s, name) => s.palette.formatters[s.palette.items.indexOf(name)];
  const prettier = by(s, 'JSON') === 'prettier';
  check(['Built in', 'prettier'].includes(by(s, 'JSON')) && by(s, 'XML') === 'xmllint', `each says what formats it (JSON: ${by(s, 'JSON')}, XML: ${by(s, 'XML')}, YAML: ${by(s, 'YAML')})`);
  await shot('format-1-list.png');
  await key('enter');
  s = await waitFor((s) => s.notice?.text?.startsWith('Formatted'), 15000);
  check(s.notice?.text === 'Formatted Untitled-1 as JSON. Save it with ⌘S.' && !s.palette, `Enter formats it (${s.notice?.text})`);
  check(s.activeText.startsWith('{\n  "name": "Ada Lovelace",\n  "age": 36,\n') && same(s.activeText) && s.activeDirty, `the JSON is indented, its data unchanged (${JSON.stringify(s.activeText.slice(0, 50))})`);
  await shot('format-2-json.png');
  const formatted = s.activeText;
  await ask('JSON');
  await key('enter');
  s = await waitFor((s) => s.notice?.text?.includes('already'), 15000);
  check(s.notice?.text === 'Untitled-1 is already formatted (JSON).' && s.activeText === formatted, `formatting again changes nothing (${s.notice?.text})`);
  await key('z', 'cmd');
  s = await waitFor((s) => s.activeText === compressed);
  check(s.activeText === compressed, '⌘Z brings back the text as it was, the keyboard being in the editor again');

  // Escape changes nothing; text that isn't valid stays, with the reason.
  await ask('JSON');
  await key('escape');
  s = await waitFor((s) => !s.palette);
  check(!s.palette && s.activeText === compressed, 'Escape leaves the text alone');
  await set('{"a":1,\n"b" 2}');
  await ask('JSON');
  await key('enter');
  s = await waitFor((s) => s.notice?.error, 15000);
  check(s.notice?.error && (prettier || /^Untitled-1 isn't valid JSON: .* at line 2 column \d+$/.test(s.notice.text)) && s.activeText === '{"a":1,\n"b" 2}', `text that isn't valid stays as it is (${s.notice?.text})`);
  await shot('format-3-not-valid.png');

  // XML, with what comes with macOS.
  await set('<note><to>Zoë</to><body>Hello</body></note>');
  s = await ask('XML');
  check(picked(s) === 'XML', `XML is picked for XML (${picked(s)})`);
  await key('enter');
  s = await waitFor((s) => s.notice?.text?.startsWith('Formatted'), 15000);
  check(s.activeText === '<note>\n  <to>Zoë</to>\n  <body>Hello</body>\n</note>\n', `XML is indented (${JSON.stringify(s.activeText)})`);

  // A format whose formatter is missing says how to get it.
  s = await ask('XML');
  const missing = s.palette.items.find((name) => by(s, name).endsWith("isn't installed"));
  if (missing) {
    await query(missing);
    await waitFor((s) => s.palette?.query === missing && picked(s) === missing);
    await key('enter');
    s = await waitFor((s) => s.notice?.error, 15000);
    check(s.notice?.text?.startsWith(`${missing} is formatted with `) && s.notice.text.includes('Install it with: '), `a missing formatter is named (${s.notice?.text})`);
  } else {
    await key('escape');
  }

  // A saved file of a known type is formatted at once.
  await send({ cmd: 'open', path: path.join(proj, 'data.json') });
  await waitFor((s) => s.tabs.includes('data.json') && s.activeText === compressed);
  await send({ cmd: 'action', name: 'format_document' });
  s = await waitFor((s) => s.palette || s.notice?.text?.includes('data.json'), 15000);
  check(!s.palette && s.notice?.text === `Formatted data.json with ${prettier ? 'prettier' : "Tern's own formatter"}. Save it with ⌘S.` && same(s.activeText), `a .json file asks nothing (${s.notice?.text})`);

  // Only the part selected: JSON in a Markdown file.
  await send({ cmd: 'open', path: path.join(proj, 'notes.md') });
  await waitFor((s) => s.activeText === notes);
  await send({ cmd: 'editor_select', text: compressed });
  s = await ask('Markdown');
  check(picked(s) === 'Markdown', `with a part selected it asks, the file's type picked (${picked(s)})`);
  await query('json');
  await waitFor((s) => s.palette?.query === 'json' && picked(s) === 'JSON');
  await shot('format-4-selection-list.png');
  await key('enter');
  s = await waitFor((s) => s.notice?.text?.startsWith('Formatted the'), 15000);
  check(s.notice?.text === 'Formatted the selection as JSON. Save it with ⌘S.', `it says so (${s.notice?.text})`);
  const [before, after] = notes.split(compressed);
  const middle = s.activeText.slice(before.length, -after.length);
  check(s.activeText.startsWith(before) && s.activeText.endsWith(after) && middle.startsWith('{\n  "name"') && same(middle), 'only the selection changed');
  check(s.selectedText === middle, 'the formatted part is selected');
  await shot('format-5-selection.png');
  await key('z', 'cmd');
  s = await waitFor((s) => s.activeText === notes);
  check(s.activeText === notes && !s.activeDirty, '⌘Z takes back just that');

  // The project's own formatter gets the selection alone, under the file's name; the lines keep their indentation.
  const stand = path.join(proj, 'node_modules/.bin/prettier');
  fs.mkdirSync(path.dirname(stand), { recursive: true });
  fs.writeFileSync(stand, `#!/bin/sh\necho "$2" > "${work}/asked"\ntee "${work}/given" | sed 's/;/;\\\n/' \n`, { mode: 0o755 });
  await send({ cmd: 'open', path: path.join(proj, 'app.ts') });
  await waitFor((s) => s.activeText?.startsWith('function'));
  await send({ cmd: 'editor_select', text: 'one();two();' });
  s = await ask('TypeScript');
  check(picked(s) === 'TypeScript' && by(s, 'TypeScript') === 'prettier', `the project's prettier is found (${picked(s)}: ${by(s, 'TypeScript')})`);
  await key('enter');
  s = await waitFor((s) => s.activeText?.includes('one();\n'), 15000);
  check(s.activeText === 'function f() {\n    one();\n    two();\n}\n', `the lines are indented as the first was (${JSON.stringify(s.activeText)})`);
  const read = (f) => fs.readFileSync(path.join(work, f), 'utf8');
  check(read('asked').trim() === path.join(proj, 'app.ts') && read('given') === 'one();two();', `prettier was given ${JSON.stringify(read('given'))} as ${read('asked').trim()}`);

  await send({ cmd: 'quit' });
  close();
} catch (e) {
  console.error(e);
  failures.push(String(e));
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : '\nAll checks passed');
process.exit(failures.length ? 1 : 0);
