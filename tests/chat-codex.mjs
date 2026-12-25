// Checks the chat over the Codex running in a terminal, through the control socket (TERN_TEST=1): how it finds which
// conversation that is, what it reads from it, what it types and when it must not. What the chat does with any agent is
// checked in tests/chat.mjs. Codex is a stand-in (tests/fixtures/codex.mjs) that draws its screen; the test writes the
// files Codex would, in a folder of its own (CODEX_HOME), shaped as version 0.179.0 does.
// Build first: cargo build --features test-support   Usage: node tests/chat-codex.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp).
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';
import { cleanUp } from './fixtures/cleanup.mjs';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const bin = process.argv[2] ?? path.join(root, 'target/debug/tern');
const shots = process.env.TERN_SHOTS ?? os.tmpdir();
fs.mkdirSync(shots, { recursive: true });
const work = fs.mkdtempSync('/private/tmp/tern-codex-');
const [ud, zdot, home, repo, bins] = ['ud', 'zdot', 'codex', 'app', 'bin'].map((d) => path.join(work, d));
for (const d of [ud, zdot, path.join(home, 'thread-writer-locks'), path.join(repo, 'src'), bins]) fs.mkdirSync(d, { recursive: true });
fs.copyFileSync(process.execPath, path.join(bins, 'codex'), fs.constants.COPYFILE_FICLONE);
execFileSync('git', ['-C', repo, 'init', '-q']);
fs.writeFileSync(path.join(repo, 'src/login.ts'), 'one\n');
const model = (slug, display_name, visibility = 'list') => ({ slug, display_name, description: `About ${display_name}`, visibility });
fs.writeFileSync(path.join(home, 'models_cache.json'), JSON.stringify({ models: [model('gpt-6.2-sol', 'GPT-6.2-Sol'), model('gpt-6.1-sol', 'GPT-6.1-Sol'), model('hidden', 'Hidden', 'hide')] }));
const layout = { panel: null, panelWidth: 280, railWidth: 200, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'codex', folder: work, terminals: [{ id: 't1', cwd: repo }], groups: [], activeTerminalId: 't1', openFiles: [], layout }] }));
fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ checkForUpdates: false }));

const tells = (state) => `\x1b]7501;state=${state}:app=codex\x07`;
const [WORKING, IDLE, WAITING] = [tells('working'), tells('idle'), '\x1b]7501;state=blocked:app=codex:kind=permission\x07'];

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const dial = (p) => new Promise((res, rej) => { const s = net.connect(p, () => res(s)); s.once('error', rej); });
async function until(f, ms = 8000) {
  for (const t0 = Date.now(); ;) {
    try { const v = await f(); if (v) return v; } catch {}
    if (Date.now() - t0 > ms) return null;
    await sleep(50);
  }
}

// ---------- the files Codex writes ----------
const line = (type, payload) => `${JSON.stringify({ timestamp: new Date().toISOString(), type, payload })}\n`;
const done = (item, more = {}) => line('event_msg', { type: 'item_completed', item, started_at_ms: Date.now() - 50, completed_at_ms: Date.now(), ...more });
const said = (text) => done({ type: 'UserMessage', id: `u${Math.random()}`, content: [{ type: 'text', text, text_elements: [] }] });
const reply = (text) => done({ type: 'AgentMessage', id: 'a', content: [{ type: 'Text', text }], phase: 'final_answer' });
let made = 0;
/** A conversation, whose id says when it began. Its lock is there while a Codex has it open. */
const conversation = (folder = repo) => {
  const began = new Date(Date.now() - 60_000 + ++made);
  const hex = began.getTime().toString(16).padStart(12, '0');
  const id = `${hex.slice(0, 8)}-${hex.slice(8)}-7000-8000-${String(made).padStart(12, '0')}`;
  const two = (n) => String(n).padStart(2, '0');
  const day = [String(began.getFullYear()), two(began.getMonth() + 1), two(began.getDate())];
  const file = path.join(home, 'sessions', ...day, `rollout-${day.join('-')}T${[began.getHours(), began.getMinutes(), began.getSeconds()].map(two).join('-')}-${id}.jsonl`);
  const lock = path.join(home, 'thread-writer-locks', `${id}.lock`);
  fs.writeFileSync(lock, '');
  const append = (text) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    if (!fs.existsSync(file)) fs.writeFileSync(file, line('session_meta', { id, cwd: folder, source: 'cli', parent_thread_id: null, history_mode: 'paginated' }) + line('turn_context', { cwd: folder, model: 'gpt-6.2-sol' }));
    fs.appendFileSync(file, text);
  };
  return { id, lock, file, append };
};
const HEADER = ['  >_ OpenAI Codex (v0.179.0)', `     ${repo}`, ''];

const env = { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: '/bin/zsh', ZDOTDIR: zdot, CODEX_HOME: home };
const child = spawn(bin, [], { env, stdio: 'ignore' });
try {
  const c = await until(() => dial(path.join(ud, 'tern.sock')));
  let buf = '';
  const w = [];
  c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
  const send = (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); });
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const term = async () => (await state()).terminals[0];
  const chat = async () => (await term()).chat;
  const op = (name, value) => send({ cmd: 'chat', op: name, value });
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, name) });
  /** Waits for a value to be `want`, and says what it was. */
  const is = async (get, want, what) => {
    const same = async () => JSON.stringify(await get()) === JSON.stringify(want);
    const ok = await until(same, 6000);
    check(ok, ok ? what : `${what} (${JSON.stringify(await get())})`);
  };
  const rows = async () => (await chat()).rows.map((r) => r.prompt ?? r.reply ?? r.note ?? r.steps ?? r.files);

  let started = 0;
  const codex = async (args = '') => {
    const n = ++started;
    const [sock, answers] = [path.join(work, `s${n}`), path.join(work, `answers${n}`)];
    await send({ cmd: 'type', text: `${path.join(bins, 'codex')} ${path.join(root, 'tests/fixtures/codex.mjs')} ${sock} ${answers} ${args}\n` });
    const s = await until(() => dial(sock));
    await new Promise((r) => s.once('data', r));
    const typed = () => (fs.existsSync(answers) ? fs.readFileSync(answers, 'latin1') : '');
    return {
      says: (more) => new Promise((r) => { s.once('data', r); s.write(`${JSON.stringify(more)}\n`); }),
      quit: () => s.write('{"quit":true}\n'),
      /** What is typed while `f` runs: until it is as long as `want`, or for a moment after when nothing should be. */
      gets: async (f, want = '') => { const from = typed().length; await f(); if (want) await until(() => typed().length - from >= want.length); await sleep(want ? 200 : 500); return typed().slice(from); },
    };
  };
  const says = async (text) => { await op('write', text); await op('send'); };
  /** What a message is given to Codex as: a paste, which is whole when it ends, and the Return that sends it. */
  const sent = (text) => `\x1b[200~${text}\x1b[201~\r`;

  await until(async () => (await state()).terminals.length === 1);
  await sleep(700);

  // What isn't a conversation has no chat.
  const other = await codex('exec');
  await other.says({ screen: ['working'] });
  await sleep(900);
  check((await term()).agent === null, 'codex exec, which is not talked to, gets no switch');
  other.quit();
  await sleep(500);

  // One that works by itself holds the lock of its conversation.
  const [first, before] = [conversation(), conversation()];
  before.append(said('An earlier one') + reply('Yes'));
  const elsewhere = conversation(work);
  elsewhere.append(said('In another folder') + reply('Yes'));
  const a = await codex();
  await a.says({ screen: HEADER, open: [first.lock], print: IDLE });
  await is(async () => (await term()).agent, 'Codex', 'Codex is noticed');
  await op('toggle');
  await is(async () => (await chat())?.conversation, first.id, 'its chat has the conversation it holds');
  await is(rows, [], 'with nothing in it yet');
  await shot('codex-1-empty.png');

  // Sending the first message, which makes the file.
  const message = 'Fix the login\n\nand the logout';
  await op('write', message);
  let typed = await a.gets(() => op('send'), sent(message));
  check(typed === sent(message), `a message goes into its prompt, then is sent (${JSON.stringify(typed)})`);
  await a.says({ print: WORKING });
  check((await chat()).sent.length === 1, 'it stays in sight until Codex has it');
  first.append(said(message) + line('response_item', { type: 'custom_tool_call', name: 'exec', call_id: 'c1', input: 'await tools.exec_command({cmd: "npm test"})' }));
  await a.says({ screen: ['› Fix the login', '', '  and the logout', ''] });
  await is(rows, [message], 'then it is in the conversation');
  await is(async () => [(await chat()).sent.length, (await chat()).working], [0, 'Codex is working: Running npm test'], 'with what Codex is at');
  await shot('codex-2-working.png');

  // What it did, and the files that changed.
  const login = path.join(repo, 'src/login.ts');
  const changes = { [login]: { type: 'update', unified_diff: '@@ -1 +1,2 @@\n one\n+two\n', move_path: null }, [path.join(repo, 'src/new.ts')]: { type: 'add', content: 'a\nb\n' } };
  first.append(done({ type: 'CommandExecution', id: 'exec-1', command: ['/bin/zsh', '-lc', 'npm test'], cwd: `file://${repo}`, parsed_cmd: [{ type: 'unknown', cmd: 'npm test' }], status: 'failed', exit_code: 1 })
    + line('response_item', { type: 'custom_tool_call_output', call_id: 'c1', output: 'x' })
    + done({ type: 'FileChange', id: 'exec-2', changes, status: 'completed' })
    + reply('## Done\n\n```ts\nawait save()\n```'));
  await a.says({ print: IDLE, screen: ['› Fix the login', '', '  and the logout', '', '• ## Done', ''] });
  await is(rows, [message, ['Ran npm test failed', 'Edited 2 files'], '## Done\n\n```ts\nawait save()\n```', [`${login}:2 +1 -0 Changed`, `${repo}/src/new.ts:1 +2 -0 Created`]], 'the steps, the answer and the files it changed');
  check((await chat()).working === null, 'and Codex is done');
  await op('open_change');
  await is(async () => (await state()).tabs.length, 1, 'a changed file opens');
  await shot('codex-3-done.png');

  // Above all: nothing is typed into a question, a menu or something half written.
  await a.says({ print: WAITING, prompt: false, screen: ['  Would you like to run the following command?', '', '  $ rm -r build', '', '› 1. Yes, proceed (y)', '  2. No, and tell Codex what to do differently (esc)', '', '  Press enter to confirm or esc to cancel'] });
  await is(async () => (await chat()).terminal, true, 'what Codex asks shows on a piece of its terminal');
  typed = await a.gets(() => says('yes do it'));
  check(typed === '' && (await chat()).written === 'yes do it' && (await chat()).problem === 'Codex is asking something. Answer that first.', `a message does not answer it (${JSON.stringify(typed)}, ${(await chat()).problem})`);
  await shot('codex-4-asks.png');
  await a.says({ print: IDLE, screen: ['  Select Model', '› 1. GPT-6.2-Sol', '  2. GPT-6.1-Sol', '  enter select · esc back'] });
  typed = await a.gets(() => op('send'));
  check(typed === '' && /prompt isn't on its screen/.test((await chat()).problem), `nor picks from a menu (${JSON.stringify(typed)}, ${(await chat()).problem})`);
  const screen = ['› Fix the login', '', '  and the logout', '', '• ## Done', ''];
  for (const there of ['half a prompt', '!', '! ls']) {
    await a.says({ screen, prompt: there });
    typed = await a.gets(() => op('send'));
    check(typed === '' && /written in Codex's own prompt/.test((await chat()).problem), `nor goes behind ${JSON.stringify(there)} (${JSON.stringify(typed)})`);
  }
  await a.says({ prompt: true });
  typed = await a.gets(() => op('send'), sent('yes do it'));
  check(typed === sent('yes do it'), 'it is sent once the prompt is free');
  first.append(said('yes do it'));
  await a.says({ screen: [...screen, '› yes do it', ''] });
  await is(async () => (await rows()).at(-1), 'yes do it', 'and is in the conversation');

  // Words like those under a question are no question.
  const words = 'say press enter to go on\nor esc to stop';
  typed = await a.gets(() => says(words), sent(words));
  check(typed === sent(words), `a message may have the words of a question (${JSON.stringify(typed)})`);
  first.append(said(words));
  await a.says({ screen: ['› say press enter to go on', '  or esc to stop', ''] });
  await is(async () => (await chat()).sent, [], 'and is taken up');

  // Much at once shows only as its length.
  const long = 'many words that go on '.repeat(80).trim();
  typed = await a.gets(() => says(long), sent(long));
  check(typed === sent(long), `a long one is sent whole (${typed.length} of ${sent(long).length} characters)`);
  first.append(said(long));
  await a.says({ screen: [`› ${long.slice(0, 50)}`, `  ${long.slice(50, 100)}`, ''] });
  await is(async () => [(await chat()).sent, (await rows()).at(-1)], [[], long], 'and is in the conversation');

  // A list of skills opens after a $, where Return would pick one.
  typed = await a.gets(() => says('use $imagegen'), sent('use $imagegen '));
  check(typed === sent('use $imagegen '), `the name of a skill is ended (${JSON.stringify(typed)})`);
  first.append(said('use $imagegen'));
  await a.says({ screen: ['› use $imagegen', ''] });
  await is(async () => (await chat()).sent, [], 'and is known again');

  // A command to the shell, which Codex saves as one that was run.
  await a.gets(() => says('!ls'), '!ls\r');
  first.append(done({ type: 'CommandExecution', id: 'x', command: ['/bin/zsh', '-lc', 'ls'], cwd: `file://${repo}`, parsed_cmd: [], source: 'user_shell', status: 'completed', exit_code: 0 }));
  await a.says({});
  await is(async () => [(await rows()).at(-1), (await chat()).sent], ['! ls', []], 'a command to the shell shows as yours');

  // The menus. A model that is named is sent as it is, also while the list isn't there yet.
  typed = await a.gets(() => says('/model gpt-6.1'), '/model gpt-6.1\r');
  check(typed === '/model gpt-6.1\r', `a model named before the list is read (${JSON.stringify(typed)})`);
  await until(async () => !(await chat()).sent.length);
  await op('models');
  await is(async () => (await chat()).menu?.entries, ['GPT-6.2-Sol | About GPT-6.2-Sol', 'GPT-6.1-Sol | About GPT-6.1-Sol', 'Choose how much it thinks in the terminal'], 'the button lists the models Codex offers');
  check((await chat()).model === 'GPT-6.2-Sol' && (await chat()).menu.note === 'For this conversation', 'and says for how long one is chosen');
  await shot('codex-5-models.png');
  await op('key', 'escape');
  typed = await a.gets(() => says('/model gpt-6.1-sol'), '/model gpt-6.1-sol\r');
  check(typed === '/model gpt-6.1-sol\r', `a model is chosen with Codex's own command (${JSON.stringify(typed)})`);
  await op('write', '/comp');
  check((await chat()).menu?.entries.some((e) => e.startsWith('/compact')), 'the commands are Codex\'s');
  await op('write', '/resume ');
  await is(async () => (await chat()).menu?.entries.map((e) => e.split(' | ')[0]), ['An earlier one', 'Show all in the terminal'], 'the earlier conversations of this folder, and only those');
  typed = await a.gets(() => op('send'), `/resume ${before.id}\r`);
  check(typed === `/resume ${before.id}\r`, `one is gone back to by its id (${JSON.stringify(typed)})`);
  typed = await a.gets(() => says(`/resume ${elsewhere.id}`), `/resume ${elsewhere.id}\r`);
  check(typed === `/resume ${elsewhere.id}\r`, `also to one that is not listed, by the id (${JSON.stringify(typed)})`);
  await a.says({ screen: ['› An earlier one', '', '• Yes', ''], open: [first.lock, before.lock] });
  await is(async () => (await chat()).conversation, before.id, 'and of two that Codex holds, the one on its screen is shown');
  await is(rows, ['An earlier one', 'Yes'], 'with what was said in it');

  // By default a server holds them all, so nothing but the screen says which it is.
  const same = conversation(work);
  same.append(said('An earlier one') + reply('No, that was another folder'));
  await a.says({ screen: HEADER, open: [] });
  await is(async () => [(await chat()).conversation, (await rows()).length], ['', 0], 'a conversation just begun shows as empty');
  await a.says({ screen: ['› An earlier one', ''] });
  await is(async () => (await chat()).conversation, before.id, 'of two with the same words, it is the one of this folder');
  await a.says({ screen: ['  a long output', '  that hides what was said', ''] });
  await sleep(700);
  check((await chat()).conversation === before.id, 'it stays when the screen says nothing');
  await a.says({ screen: ['› Fix the login', '', '  and the logout', '', '• ## Done', '', '› yes do it', '', '› use $imagegen', ''] });
  await is(async () => (await chat()).conversation, first.id, 'and changes with the screen');

  await a.says({ screen: ['  Hello, this is the answer in another conversation', ''] });
  const packed = conversation();
  packed.append(said('use $imagegen') + reply('It is an answer that is long enough to be known by.'));
  fs.writeFileSync(`${packed.file}.zst`, zlib.zstdCompressSync(fs.readFileSync(packed.file)));
  fs.rmSync(packed.file);
  await a.says({ screen: ['› use $imagegen', '', '• It is an answer that is long enough to be known by.', ''] });
  await is(async () => [(await chat()).conversation, await rows()], [packed.id, ['use $imagegen', 'It is an answer that is long enough to be known by.']], 'one that ends with the same words is told apart by the answer, also when Codex has packed it');
  packed.append(said('use $imagegen') + reply('It is an answer that is long enough to be known by.') + said('And more'));
  await a.says({ screen: ['• It is an answer that is long enough to be known by.', '', '› And more', ''] });
  await is(async () => (await rows()).at(-1), 'And more', 'and goes on once it is unpacked');

  // Its end.
  a.quit();
  await is(async () => [(await term()).agent, await chat()], [null, null], 'when Codex ends, the terminal is back');
  check(child.exitCode === null && child.signalCode === null, 'Tern is running');
} finally {
  child.kill();
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed:\n${failures.join('\n')}` : '\nall passed');
process.exit(failures.length ? 1 : 0);
