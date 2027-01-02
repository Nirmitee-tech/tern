// Checks the chat that shows the Claude Code running in a terminal, through the control socket (TERN_TEST=1): what it
// reads from the conversation, what it types into the terminal, and above all when it must not type anything.
// Claude Code is a stand-in (tests/fixtures/claude.mjs) that draws its prompt, prints what the test says and notes what is
// typed to it; the test writes the files Claude Code would, in a folder of its own (CLAUDE_CONFIG_DIR), shaped as version 2.1.358 does.
// Build first: cargo build --features test-support   Usage: node tests/chat.mjs [binary]
// Screenshots go to $TERN_SHOTS (default /tmp). Your clipboard's text is put back afterwards.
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
const work = fs.mkdtempSync('/private/tmp/tern-chat-');
const [ud, zdot, home, repo] = ['ud', 'zdot', 'claude', 'app'].map((d) => path.join(work, d));
for (const d of [ud, zdot, path.join(home, 'sessions'), path.join(home, 'projects'), path.join(repo, 'src')]) fs.mkdirSync(d, { recursive: true });
const git = (...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@t', ...args], { stdio: 'pipe' });
const source = Array.from({ length: 40 }, (_, i) => `// line ${i + 1}`);
fs.writeFileSync(path.join(repo, 'src/login.ts'), source.join('\n') + '\n');
git('init', '-q');
git('add', '.');
git('commit', '-qm', 'first');
source[30] = 'await session.save()';
fs.writeFileSync(path.join(repo, 'src/login.ts'), source.join('\n') + '\n');
const layout = { panel: null, panelWidth: 280, railWidth: 200, editorFraction: 0.5 };
fs.writeFileSync(path.join(ud, 'state.json'), JSON.stringify({ version: 1, openWindows: ['w'], workspaces: [{ id: 'w', name: 'chat', folder: work, terminals: [{ id: 't1', cwd: repo }], groups: [], activeTerminalId: 't1', openFiles: [], layout }] }));
fs.writeFileSync(path.join(ud, 'settings.json'), JSON.stringify({ checkForUpdates: false }));

const WORKING = '\x1b]7501;state=working:app=claude-code\x07';
const WAITING = '\x1b]7501;state=blocked:app=claude-code:kind=permission\x07';
const IDLE = '\x1b]7501;state=idle:app=claude-code\x07';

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

// ---------- the files Claude Code writes ----------
let turn = 0;
const conversation = (id) => path.join(home, 'projects', repo.replace(/[^A-Za-z0-9]/g, '-'), `${id}.jsonl`);
const append = (id, text) => { fs.mkdirSync(path.dirname(conversation(id)), { recursive: true }); fs.appendFileSync(conversation(id), text); };
const line = (v) => JSON.stringify({ isSidechain: false, uuid: `u${++turn}`, parentUuid: `u${turn - 1}`, ...v }) + '\n';
const said = (text, more = {}) => line({ type: 'user', message: { role: 'user', content: text }, origin: { kind: 'human' }, ...more });
const claude = (...content) => line({ type: 'assistant', message: { role: 'assistant', content } });
const text = (t) => claude({ type: 'text', text: t });
const tool = (id, name, input) => claude({ type: 'tool_use', id, name, input });
const result = (id, toolUseResult, error = false) => line({ type: 'user', toolUseResult, message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, is_error: error, content: 'x' }] } });

const clipboard = () => execFileSync('pbpaste', { encoding: 'utf8' });
const copyText = (text) => execFileSync('pbcopy', { input: text });
const savedClipboard = clipboard();
const child = spawn(bin, [], { env: { ...process.env, TERN_USER_DATA: ud, TERN_TEST: '1', SHELL: '/bin/zsh', ZDOTDIR: zdot, CLAUDE_CONFIG_DIR: home }, stdio: 'ignore' });
try {
  const c = await until(() => dial(path.join(ud, 'tern.sock')));
  let buf = '';
  const w = [];
  c.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); w.shift()(JSON.parse(l)); } });
  const send = (o) => new Promise((r) => { w.push(r); c.write(JSON.stringify(o) + '\n'); });
  const state = async () => (await send({ cmd: 'state' })).workspaces[0];
  const term = async () => (await state()).terminals[0];
  const chat = async () => (await term()).chat;
  const op = (name, more = {}) => send({ cmd: 'chat', op: name, ...more });
  const key = (k, mods = '') => send({ cmd: 'key', key: k, mods });
  const shot = (name) => send({ cmd: 'screenshot', path: path.join(shots, name) });
  /** Waits for a value to be `want`, and says what it was. */
  const is = async (get, want, what) => {
    const same = async () => JSON.stringify(await get()) === JSON.stringify(want);
    const ok = await until(same, 6000);
    check(ok, ok ? what : `${what} (${JSON.stringify(await get())})`);
  };

  let started = 0;
  const agent = async (before = '', folder = home) => {
    const n = ++started;
    const [sock, answers] = [path.join(work, `s${n}`), path.join(work, `answers${n}`)];
    await send({ cmd: 'type', text: `${before}node ${path.join(root, 'tests/fixtures/claude.mjs')} ${sock} ${answers}\n` });
    const s = await until(() => dial(sock));
    const pid = Number(await new Promise((r) => s.once('data', r)));
    const typed = () => (fs.existsSync(answers) ? fs.readFileSync(answers, 'latin1') : '');
    return {
      pid,
      /** Print something, and what `more` is about its prompt. */
      says: (print, more = {}) => new Promise((r) => { s.once('data', r); s.write(`${JSON.stringify({ print, ...more })}\n`); }),
      session: (id, status = 'idle') => fs.writeFileSync(path.join(folder, 'sessions', `${pid}.json`), JSON.stringify({ pid, sessionId: id, cwd: repo, kind: 'interactive', status })),
      typed,
      /** What is typed while `f` runs: until it is as long as `want`, or for a moment after when nothing should be. */
      gets: async (f, want) => { const from = typed().length; await f(); await until(() => typed().length - from >= want.length); await sleep(200); return typed().slice(from); },
      types: async (f) => { const from = typed().length; await f(); await sleep(450); return typed().slice(from); },
      size: () => execFileSync('/bin/sh', ['-c', `stty size < /dev/$(ps -o tty= -p ${pid} | tr -d ' ')`], { encoding: 'utf8' }).trim(),
    };
  };

  await until(async () => (await state()).terminals.length === 1);
  await sleep(700);

  // With no Claude Code there is nothing to switch to.
  await key('i', 'cmd');
  check(!(await chat()) && /needs Claude Code/.test((await state()).notice?.text), 'without Claude Code, ⌘I says what a chat needs');

  // It is noticed once it has said which conversation it is in, which it does some time after its first output.
  const a = await agent();
  await a.says('\x1b[2J\x1b[HWelcome\r\n');
  await sleep(900);
  check((await term()).agent === null, 'a program that has no conversation gets no switch');
  a.session('c1');
  await is(async () => (await term()).agent, 'Claude', 'Claude Code is noticed without printing anything more');
  const size = a.size();
  await shot('chat-0-terminal.png');
  await key('i', 'cmd');
  await is(async () => (await chat())?.conversation, 'c1', '⌘I shows its chat');
  check((await chat()).rows.length === 0, 'with nothing in it yet');
  await shot('chat-1-empty.png');

  // A conversation.
  const reply = '## What was wrong\n\nThe redirect ran **before** the session was saved:\n\n```ts\nawait session.save()\nredirect("/")\n```\n\n- one\n- two\n\n| File | Lines |\n| --- | --- |\n| login.ts | 1 |\n\n```sh\nnpm test\n```\n\nSee [login.ts](src/login.ts#L31).';
  append('c1', said('Fix the login redirect') + claude({ type: 'thinking', thinking: 'hm' })
    + text(reply)
    + tool('t1', 'Edit', { file_path: path.join(repo, 'src/login.ts'), old_string: 'a', new_string: 'b' })
    + result('t1', { filePath: path.join(repo, 'src/login.ts'), originalFile: 'y'.repeat(5000), structuredPatch: [{ oldStart: 29, newStart: 29, oldLines: 4, newLines: 4, lines: [' a', ' b', '-// line 31', '+await session.save()', ' c'] }] })
    + tool('t2', 'Bash', { command: 'npm test', description: 'Run the tests' }) + result('t2', 'Error: exit 1', true)
    + tool('t3', 'Read', { file_path: '/etc/hosts' }));
  await a.says('.');
  await is(async () => (await chat()).rows.length, 4, 'what was said and done shows');
  let s = await chat();
  check(s.rows[0].prompt === 'Fix the login redirect' && s.rows[1].blocks === 7, 'the prompt, and the reply in its seven blocks');
  const steps = s.rows[2].steps;
  check(steps[0] === `Edited ${repo}/src/login.ts` && steps[1] === 'Ran Run the tests failed' && steps[2] === 'Read /etc/hosts …', `the steps, and how they went (${steps})`);
  const login = `${repo}/src/login.ts:31 +1 -1 Changed`;
  check(JSON.stringify(s.rows[3].files) === JSON.stringify([login]), `the turn ends with the file it changed, and where (${s.rows[3].files})`);
  check(!s.allFiles && s.working === null && !s.beating, 'which is not said twice, and nothing says that Claude works');
  await op('files');
  await shot('chat-2-conversation.png');
  s = await chat();
  check(s.drawn >= 3 && s.near === 1, 'the rows are drawn');

  // Copying, with real clicks down the column the buttons are in: where each one is depends on the fonts.
  const copied = async (x, done) => {
    const got = new Set();
    for (let y = 90; y < 735 && !done(got); y += 8) {
      await send({ cmd: 'mouse', kind: 'click', x, y });
      got.add(clipboard().trim());
    }
    return got;
  };
  copyText('nothing yet');
  const [code, tests] = ['await session.save()\nredirect("/")', 'npm test'];
  const middle = 802; // of the chat, between the project list and the right edge of a 1400 point wide window
  let got = await copied(middle + 370, (got) => got.has(code) && got.has(tests));
  check(got.has(code) && got.has(tests), `each code block has its own copy button (${JSON.stringify([...got])})`);
  got = await copied(middle - 378, (got) => got.has(reply));
  check(got.has(reply), 'and the reply one, as Claude wrote it');

  // Pasting and dropping into the field.
  await op('write', { value: '' });
  await key('j', 'cmd');
  copyText('two\nlines');
  await key('v', 'cmd');
  await is(async () => (await chat()).written, 'two\nlines', '⌘V pastes text into the field');
  await op('write', { value: '' });
  execFileSync('osascript', ['-e', `set the clipboard to (read (POSIX file "${path.join(root, 'assets/icon.png')}") as «class PNGf»)`]);
  let typed = await a.types(() => key('v', 'cmd'));
  check(typed === '\x16' && (await chat()).written === '', `and a picture into Claude Code, with its own key for it (${JSON.stringify(typed)})`);
  await send({ cmd: 'mouse', kind: 'file_drop', x: middle, y: 400, paths: [path.join(repo, 'src/login.ts')] });
  await is(async () => (await chat()).written.includes('src/login.ts'), true, 'a file dropped on the chat is written in the field');
  await op('write', { value: '' });

  // Where it was changed: the diff of a file git knows, and the line of a link.
  await op('open_change', { index: 0 });
  await is(async () => (await state()).tabs.length, 1, 'a changed file opens');
  check(/login\.ts/.test(JSON.stringify((await state()).tabs)) && !(await state()).activeText, 'as the diff of what changed');
  await op('follow', { value: 'src/login.ts:31' });
  await is(async () => (await state()).tabs.length, 2, 'a link to a line opens the file');
  await op('follow', { value: 'src/none.ts' });
  await is(async () => /no file src\/none\.ts/.test((await state()).notice?.text), true, 'a link that leads nowhere says so');

  // The parser of the component panics on this one, which would end a release build of Tern.
  append('c1', said('And now?') + text('a\n===\n---\nb\n===') + text('Still *here*.'));
  await a.says('.');
  await is(async () => (await chat()).rows.slice(4).map((r) => r.prompt ?? [r.reply.split('\n')[0], r.blocks]), ['And now?', ['a', null], ['Still *here*.', 1]], 'a reply the parser fails on shows as it is written, and the next one formatted');

  // A line that is only half written yet.
  const half = text('In two parts');
  append('c1', half.slice(0, 40));
  await a.says('.');
  await sleep(700);
  check((await chat()).rows.length === 7, 'half a line shows nothing');
  append('c1', half.slice(40));
  await a.says('.');
  await is(async () => (await chat()).rows[7]?.reply, 'In two parts', 'and the whole one once');

  // Sending.
  a.session('c1', 'busy');
  await op('write', { value: 'Thanks.\n\nNow the logout\tas well' });
  const thanks = 'Thanks.\x1b\r\x1b\rNow the logout    as well\r';
  typed = await a.gets(() => op('send'), thanks);
  check(typed === thanks, `a message is typed with ⌥Return for its lines, then sent (${JSON.stringify(typed)})`);
  s = await chat();
  check(s.written === '' && s.sent.length === 1, 'the field is empty, and the message in sight until Claude has it');
  append('c1', said('Thanks.\n\nNow the logout    as well'));
  await a.says(WORKING);
  await is(async () => (await chat()).sent.length, 0, 'then it is part of the conversation');
  await is(async () => (await chat()).status, 'Working', 'Claude works');

  // That it works, and at what, is said under the last message, and something moves there.
  const working = async () => (await chat()).working;
  await is(working, 'Claude is working', 'and the chat says so');
  const beat = (await chat()).beat;
  await sleep(1300);
  check((await chat()).beat >= beat + 2, 'it moves, though nothing is printed');
  append('c1', tool('w1', 'Read', { file_path: path.join(repo, 'src/login.ts') }));
  await a.says('.');
  await is(working, 'Claude is working: Reading src/login.ts', 'what it is at');
  append('c1', result('w1', { type: 'text' }) + tool('w2', 'Bash', { command: 'npm run format', description: 'Format the code' }));
  await a.says('.');
  await is(working, 'Claude is working: Format the code', 'then the next');
  await shot('chat-3-working.png');

  // Files changed in other ways than by an edit: by a command, and by an agent, which has a conversation of its own.
  const at = (name) => path.join(repo, name);
  const hunk = (...lines) => [{ oldStart: 3, newStart: 3, lines }];
  append('c1', result('w2', { stdout: '', bashEditDiff: { files: [
    { filePath: at('src/login.ts'), hunks: hunk('-a', '+b', '+c') }, { filePath: at('src/new.ts'), created: true, hunks: hunk('+a') },
  ], moreFiles: 1, changedFiles: ['src/login.ts', 'src/new.ts', 'src/logout.ts'].map(at), createdFiles: [at('src/new.ts')] } }));
  await a.says('.');
  const changed = [`${at('src/login.ts')}:3 +2 -1 Changed`, `${at('src/new.ts')}:3 +1 -0 Created`, `${at('src/logout.ts')}:0 Changed`];
  const last = async () => (await chat()).rows.at(-1).files;
  await is(last, changed, 'files a command changed are listed, also the one it only names');
  await is(working, 'Claude is working', 'and it goes on');
  const agents = path.join(conversation('c1').replace(/\.jsonl$/, ''), 'subagents');
  fs.mkdirSync(agents, { recursive: true });
  const patch = (name) => ({ filePath: at(name), structuredPatch: hunk('+a') });
  fs.writeFileSync(path.join(agents, 'agent-ab12.jsonl'), result('x1', patch('docs/login.md')).replace('"isSidechain":false', '"isSidechain":true'));
  append('c1', tool('w3', 'Agent', { description: 'Write the docs' }));
  await a.says('.');
  await is(working, 'Claude is working: Waiting for an agent: Write the docs', 'an agent is waited for');
  append('c1', result('w3', { status: 'completed', agentId: 'ab12' }));
  await a.says('.');
  await is(last, [...changed, `${at('docs/login.md')}:3 +1 -0 Changed`], 'and what it changed is listed');
  s = await chat();
  check(s.allFiles && s.files.length === 4 && s.files[0] === `${at('src/login.ts')}:3 +3 -2 Changed`, `above the field are those of the whole conversation, with their edits together (${s.files[0]})`);
  await shot('chat-3-files.png');
  await op('files', { value: 'off' });
  await shot('chat-3-files-closed.png');
  // In most of its modes Claude Code saves a step only when it is over, but notes when it begins, and doesn't say what a
  // command changed.
  const make = { command: 'sh make.sh', description: 'Make the pages' };
  const now = () => new Date().toISOString();
  append('c1', line({ type: 'call-started', toolUseId: 'w4', name: 'Bash', input: make, timestamp: now() }));
  await a.says('.');
  await is(working, 'Claude is working: Make the pages', 'a command shows as soon as it begins');
  fs.writeFileSync(at('src/page.ts'), 'made\n');
  append('c1', tool('w4', 'Bash', make) + line({ type: 'user', timestamp: now(), cwd: repo, toolUseResult: { stdout: '' }, message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'w4', content: '' }] } }));
  await a.says('.');
  await is(async () => (await last()).at(-1), `${at('src/page.ts')}:0 Created`, 'and the file it made is found');
  check((await last()).length === 5, 'and no other that differs from the last commit');
  await is(working, 'Claude is working', 'the command is over');
  await a.says(IDLE);
  await is(working, null, 'done: nothing says any more that it works');
  await is(async () => (await chat()).beating, false, 'and nothing moves');
  await a.says(WORKING);
  await is(working, 'Claude is working', 'and on it goes');
  typed = await a.types(() => op('stop'));
  check(typed === '\x1b', 'Stop presses Escape');
  typed = await a.types(async () => { await op('write', { value: '   ' }); await op('send'); });
  check(typed === '', 'nothing written, nothing sent');

  // Sent while Claude works, a message is taken up in the middle of that, and saved in another way.
  const say = async (value) => { await op('write', { value }); await op('send'); };
  await a.gets(() => say('Tests too'), 'Tests too\r');
  append('c1', line({ type: 'attachment', attachment: { type: 'queued_command', prompt: 'Tests too', commandMode: 'prompt', origin: { kind: 'human' } } }));
  await a.says('.');
  await is(async () => [(await chat()).rows.at(-1).prompt, (await chat()).sent.length], ['Tests too', 0], 'a message sent while Claude works joins the conversation');
  await a.gets(() => say('!ls'), '!ls\r');
  append('c1', said('<bash-input>ls</bash-input>'));
  await a.says('.');
  await is(async () => [(await chat()).rows.at(-1).prompt, (await chat()).sent.length], ['! ls', 0], 'so does a command to the shell');
  a.session('c1');

  // While Claude asks something, a message would answer it. This is the one that must not go wrong.
  await key('j', 'cmd'); // From the editor, which the files opened in, to the field.
  await op('write', { value: 'no wait' });
  await a.says('\x1b[2J\x1b[H\r\n Do you want to run rm -rf build?\r\n > 1. Yes\r\n   2. No' + WAITING, { prompt: false });
  await is(async () => (await chat()).terminal, true, 'a question shows the end of the terminal');
  await shot('chat-4-question.png');
  // The Return of someone who was writing as the question came.
  typed = await a.types(async () => { await key('down'); await key('enter'); });
  check(typed === '', `the keyboard stays in the field, so a Return meant for it answers nothing (${JSON.stringify(typed)})`);
  typed = await a.types(() => op('send'));
  s = await chat();
  check(typed === '' && /Answer that first/.test(s.problem) && s.written === 'no wait', 'nothing is typed meanwhile, and the message is kept');
  await op('write', { value: '' });
  typed = await a.types(async () => { await op('send'); await state(); await key('down'); await key('enter'); });
  check(typed === '\x1b[B\r', `Return in the empty field goes to the question (${JSON.stringify(typed)})`);
  await a.says(IDLE, { prompt: '' });
  await is(async () => (await chat()).terminal, false, 'answered: the terminal goes again');
  await state();
  typed = await a.types(() => send({ cmd: 'key', key: 'z', char: 'z' }));
  check(typed === '', 'and the keyboard is in the field');
  a.session('c1', 'waiting');
  await a.says('.');
  await is(async () => (await chat()).terminal, true, 'a Claude Code that says it waits only in its file is asked too');
  typed = await a.types(() => say('Go on'));
  check(typed === '', 'and nothing is typed then either');
  const [left, top, , high] = (await term()).grid;
  await send({ cmd: 'mouse', kind: 'click', x: left + 60, y: top + high * (Number(size.split(' ')[0]) - 2) });
  typed = await a.types(() => key('down'));
  check(typed === '\x1b[B', `a click on the terminal's piece gives it the keyboard (${JSON.stringify(typed)})`);
  a.session('c1');
  await a.says('.');
  await is(async () => (await chat()).terminal, false, 'until it no longer does');
  // Asked since the chat last looked: the file is read again before anything is typed.
  a.session('c1', 'waiting');
  typed = await a.types(() => op('send'));
  check(typed === '', 'a question the chat has not seen yet holds a message back too');
  a.session('c1');
  // The editor beside it made it narrower. The piece shown is lower than the terminal, which must not notice that.
  check(a.size().split(' ')[0] === size.split(' ')[0], `the terminal kept its rows all along (${size}, ${a.size()})`);

  // Its own prompt must be there, and empty: a message goes after whatever is in it.
  // The chat sees only after this that Claude asks nothing any more, which must not take the reason away.
  a.session('c1', 'waiting');
  await a.says('.');
  await is(async () => (await chat()).terminal, true, 'Claude asks something');
  a.session('c1');
  await a.says('', { prompt: 'half a prompt' });
  typed = await a.types(() => say('Go on'));
  await until(async () => !(await chat()).looking);
  s = await chat();
  check(typed === '' && /own prompt/.test(s.problem) && s.written === 'Go on', `a message is not added to what is written in the terminal (${s.problem})`);
  // An empty prompt for the shell is one with something in it: the message would run as a command.
  await a.says('', { prompt: '!' });
  typed = await a.types(() => op('send'));
  check(typed === '' && /own prompt/.test((await chat()).problem), `nor to a prompt that is set for the shell (${JSON.stringify(typed)})`);
  await a.says('\x1b[2J\x1b[HSomething else', { prompt: false });
  typed = await a.types(() => op('send'));
  check(typed === '' && /isn't on its screen/.test((await chat()).problem), 'nor typed when the prompt is not there');
  // Return waits until the text is in the prompt, however late that is drawn.
  await a.says('', { prompt: '', slow: 900 });
  typed = await a.types(() => op('send'));
  check(typed === 'Go on', `Return waits for the text to show in the prompt (${JSON.stringify(typed)})`);
  await is(() => a.typed().endsWith('Go on\r'), true, 'and follows then');
  // A question that comes between the two would take the Return.
  await is(async () => (await chat()).sent.length, 0, 'and it is settled');
  const from = a.typed().length;
  await say('Once more');
  a.session('c1', 'waiting');
  await is(async () => { const c = await chat(); return [c.written, c.sent.length, /asking/.test(c.problem)]; }, ['Once more', 0, true], 'a question that comes before the Return holds it back, and the message is in the field again');
  check(a.typed().slice(from) === 'Once more', 'with no Return typed');
  await sleep(700); // The stand-in has drawn it by now.
  a.session('c1');
  await a.says('.', { slow: 0 });
  await is(async () => (await chat()).terminal, false, 'answered');
  await op('write', { value: 'Once more, please' });
  typed = await a.gets(() => op('send'), '\x15\x15\x15Once more, please\r');
  check(typed === '\x15\x15\x15Once more, please\r', `sent again, it takes the place of the one left in the prompt (${JSON.stringify(typed)})`);
  // Stopped at once, Claude puts the message back in its prompt.
  await a.says('', { prompt: 'Once more, please' });
  typed = await a.gets(() => say('Never mind'), '\x15\x15\x15Never mind\r');
  check(typed === '\x15\x15\x15Never mind\r', 'and so does the next one when Claude gave it back');
  await a.gets(() => say('!ls'), '!ls\r');
  await a.says('', { prompt: '!ls' });
  typed = await a.gets(() => say('Not in the shell'), '\x15\x15\x15\x7fNot in the shell\r');
  check(typed === '\x15\x15\x15\x7fNot in the shell\r', `after a command to the shell it is no longer set for that (${JSON.stringify(typed)})`);
  // A message too tall for the prompt: only its end shows, and the top edge with it or not (issue #130).
  const tall = Array.from({ length: 70 }, (_, i) => (i % 7 ? `Line ${i + 1} of a long message, हिन्दी 👩‍💻` : '')).join('\n').trim();
  const asTyped = (t) => Buffer.from(t.replaceAll('\n', '\x1b\r')).toString('latin1');
  for (const [scrolls, how] of [[true, 'scrolls in the prompt'], [false, 'grows past the top of the screen']]) {
    await a.says('', { prompt: '', scrolls });
    typed = await a.gets(() => say(tall), `${asTyped(tall)}\r`);
    check(typed === `${asTyped(tall)}\r`, `a message that ${how} is sent (${typed.length} bytes, ${JSON.stringify(typed.slice(-12))})`);
    await a.says('', { prompt: tall });
    await shot(`chat-tall-${scrolls ? 'scrolls' : 'grows'}.png`);
    const clears = '\x15'.repeat(2 * tall.split('\n').length + 1);
    typed = await a.gets(() => say('Shorter'), `${clears}Shorter\r`);
    check(typed === `${clears}Shorter\r`, `and the next one takes its place when Claude gave it back (${JSON.stringify(typed.slice(-12))})`);
    await a.says('', { prompt: `${tall}\nand more` });
    typed = await a.types(() => say('Go on'));
    check(typed === '' && /(own prompt|on its screen)/.test((await chat()).problem), 'but not that of another text');
    await op('write', { value: '' });
  }
  await a.says('', { prompt: '' });
  await a.says('.');
  await is(async () => (await chat()).sent.length, 0, 'what never shows up in the conversation is not shown as sent for good');

  // A command with a menu, which is only in the terminal.
  await op('write', { value: '/model' });
  await key('escape');
  typed = await a.gets(() => op('send'), '/model\r');
  check(typed === '/model\r', 'a command is typed like a message');
  await is(async () => (await chat()).terminal, true, 'and shows the terminal, for its menu');
  a.session('c1', 'waiting');
  await a.says('.');
  await sleep(500);
  a.session('c1');
  await a.says('.');
  await is(async () => (await chat()).terminal, false, 'until the menu is closed');
  await a.gets(() => say('/cost'), '/cost\r');
  await is(async () => (await chat()).terminal, true, 'one that only prints shows it too');
  await state();
  typed = await a.types(() => key('down'));
  check(typed === '\x1b[B', 'which has the keyboard');
  await a.gets(() => say('And then?'), 'And then?\r');
  append('c1', said('<command-name>/model</command-name>') + said('And then?') + text('Done.'));
  await a.says('.');
  await is(async () => (await chat()).terminal, false, 'until Claude goes on');

  // The menu of its commands, which are Claude Code's own to say.
  const menu = async () => (await chat()).menu;
  const names = async () => (await menu()).entries.map((e) => e.split(' | ')[0]);
  typed = await a.types(async () => {
    await op('write', { value: '/' });
    await is(async () => (await names()).slice(0, 4), ['/clear', '/compact', '/model', '/resume'], 'a slash shows the commands, those used most first');
    await is(async () => (await names()).slice(-2), ['/graphify', '/review:deep'], 'with those Claude Code says there are, a skill and a plugin');
    await shot('chat-6-commands.png');
    await op('write', { value: '/mo' });
    await is(async () => (await menu()).at?.split(' | ')[0], '/model', 'typing finds one');
    await key('down');
    await is(async () => (await menu()).at?.split(' | ')[0], '/memory', 'the arrow keys move in it');
    await key('up');
    await key('tab');
    await is(async () => [(await chat()).written, ...(await names())], ['/model ', 'Default (recommended)', 'Opus 5.6', 'Haiku 5.5'], 'Tab writes it, and its models follow');
    await key('down');
  });
  check(typed === '', 'and nothing of that is typed in the terminal');
  const asked = fs.readFileSync(path.join(home, 'asked'), 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  check(asked.length === 1 && asked[0].cwd === repo && asked[0].asked.request.subtype === 'initialize', 'Claude Code was asked once, in its folder');
  check(['--no-session-persistence', '--strict-mcp-config', '{"disableAllHooks":true}'].every((arg) => asked[0].args.includes(arg)), 'without saving anything, or starting hooks and servers');
  typed = await a.gets(() => key('enter'), '/model opus\r');
  check(typed === '/model opus\r', `Return has Claude take that model (${JSON.stringify(typed)})`);
  await is(async () => [(await chat()).written, (await names()).length, (await chat()).terminal], ['', 0, false], 'the field is empty again, and the terminal stays away');
  const command = (name, args, out) => said(`<command-name>/${name}</command-name>\n<command-args>${args}</command-args>`) + said(`<local-command-stdout>${out}</local-command-stdout>`);
  append('c1', command('model', 'opus', 'Set model to `Opus 5.6` and saved as your default for new sessions'));
  await a.says('.');
  await is(async () => (await chat()).model, 'Opus 5.6', 'the model shows');
  await is(async () => (await chat()).rows.slice(-2).map((r) => r.prompt ?? r.note), ['/model opus', 'Set model to Opus 5.6 and saved as your default for new sessions'], 'and what the command said');
  await op('write', { value: 'Half a message' });
  await op('models');
  await is(async () => (await menu()).now, 'Opus 5.6 | For complex work', 'its button shows the models, and which is chosen');
  check((await menu()).at === 'Opus 5.6 | For complex work', 'which it begins at');
  await shot('chat-7-models.png');
  await key('down');
  typed = await a.gets(() => key('enter'), '/model haiku\r');
  check(typed === '/model haiku\r', `another can be picked (${JSON.stringify(typed)})`);
  await is(async () => [(await chat()).written, (await names()).length], ['Half a message', 0], 'while what is written stays');
  await op('models');
  await key('escape');
  await is(async () => (await names()).length, 0, 'Escape closes them');
  await op('models');
  await op('write', { value: 'Half a messag' });
  await is(async () => (await names()).length, 0, 'and so does writing on');
  await is(async () => (await chat()).sent.length, 0, 'settled');

  // The words Claude Code says can follow a command.
  await op('write', { value: '/effort' });
  await key('enter');
  await is(async () => [(await chat()).written, ...(await names())], ['/effort ', 'low', 'medium', 'high'], 'a command that needs a choice shows which there are');
  await op('write', { value: '/effort h' });
  typed = await a.gets(() => key('enter'), '/effort high\r');
  check(typed === '/effort high\r', 'and is typed with it');
  await op('write', { value: '/fast ' });
  await is(names, ['/fast', 'on', 'off'], 'one that can do without says so');
  await op('write', { value: '/compact ' });
  await is(async () => [(await menu()).hint, (await names()).length], ['/compact <optional instructions>', 0], 'one that takes any words says what for');
  await op('write', { value: '/Users/me/file' });
  await is(async () => (await names()).length, 0, 'a path is not a command');
  await is(async () => (await chat()).sent.length, 0, 'settled again');
  typed = await a.gets(() => say('/cost'), '/cost\r');
  check(typed === '/cost\r', 'one written whole, by another of its names, is sent as it is');
  append('c1', text('Done again.'));
  await a.says('.');

  // After an error Claude Code tells the terminal that it is blocked, with its prompt open.
  await a.says(WAITING);
  await is(async () => [(await chat()).status, (await chat()).terminal], ['Idle', false], 'blocked by an error, with its prompt open, it is not asking anything');
  typed = await a.gets(() => say('Try again'), 'Try again\r');
  check(typed === 'Try again\r', 'and takes a message');
  a.session('c1', 'busy');
  await a.says('.');
  await is(async () => (await chat()).terminal, true, 'unless its own file says otherwise');
  typed = await a.types(() => say('And again'));
  check(typed === '' && /asking/.test((await chat()).problem), 'when nothing is typed');
  await op('write', { value: '' });
  a.session('c1');
  await a.says(IDLE);
  append('c1', said('Try again') + text('Done once more.'));
  await a.says('.');
  await is(async () => (await chat()).terminal, false, 'at rest again');

  // Going back to another conversation.
  append('c0', line({ type: 'ai-title', aiTitle: 'Fix the old login' }));
  const ago = Date.now() / 1000 - 7200;
  fs.utimesSync(conversation('c0'), ago, ago);
  append('empty', line({ type: 'mode', mode: 'normal' }));
  await op('write', { value: '/resume ' });
  await is(async () => (await menu()).entries, ['Fix the old login | 2 hours ago', 'Show all in the terminal | Also those of other folders'], '/resume lists the conversations of the folder, without this one');
  await shot('chat-8-resume.png');
  await op('write', { value: '/resume nothing like it' });
  await is(names, ['Show all in the terminal'], 'by what is typed');
  await op('write', { value: '/resume old' });
  await is(async () => (await names())[0], 'Fix the old login', 'and finds it again');
  typed = await a.gets(() => key('enter'), '/resume c0\r');
  check(typed === '/resume c0\r', `Return goes back to it (${JSON.stringify(typed)})`);
  await is(async () => (await chat()).sent.length, 0, 'settled once more');

  // Going back in the conversation, and another one.
  const back = JSON.parse(said('x')).parentUuid;
  append('c1', said('First try', { uuid: 'p1', parentUuid: back }) + text('one') + said('Second try', { uuid: 'p2', parentUuid: back }) + text('two'));
  await a.says('.');
  await is(async () => (await chat()).rows.slice(-2).map((r) => r.prompt ?? r.reply), ['Second try', 'two'], 'a prompt in the place of another takes that one away');
  check(!(await chat()).rows.some((r) => r.prompt === 'First try'), 'with what came after it');
  a.session('c2');
  await a.says('.');
  await is(async () => (await chat()).rows.length, 0, '/clear: nothing said yet');
  append('c2', said('Anew'));
  await a.says('.');
  await is(async () => (await chat()).rows.map((r) => r.prompt), ['Anew'], 'then the new conversation');

  // A long one: only its end is read, and quickly.
  const filler = tool('f', 'Bash', { command: 'x'.repeat(2000) });
  append('c3', said('Long ago') + filler.repeat(Math.ceil(9e6 / filler.length)) + said('Lately') + text('Yes.'));
  a.session('c3');
  const t0 = Date.now();
  await a.says('.');
  await is(async () => (await chat()).rows.slice(-1)[0]?.reply, 'Yes.', `the end of a 9 MB conversation shows (${Date.now() - t0} ms)`);
  s = await chat();
  check(s.cut && !s.rows.some((r) => r.prompt === 'Long ago'), 'and it says that there is more');
  append('c3', Array.from({ length: 80 }, (_, i) => text(`Reply ${i}\n\n${'- a line\n'.repeat(12)}`)).join(''));
  await a.says('.');
  await is(async () => (await chat()).rows.slice(-1)[0]?.reply.split('\n')[0], 'Reply 79', 'many replies at once');
  await shot('chat-5-long.png');
  check((await chat()).near < 30, `only those near the screen are kept formatted (${(await chat()).near})`);
  await is(async () => (await chat()).looking, false, 'when Claude is quiet nothing looks any more');

  // Back to the terminal and to the chat again: Claude notices neither.
  await op('write', { value: 'Not done' });
  typed = await a.types(async () => { await key('i', 'cmd'); await sleep(200); });
  check(typed === '' && !(await chat()), '⌘I shows the terminal again');
  typed = await a.types(() => key('x', ''));
  await send({ cmd: 'key', key: 'x', char: 'x' });
  await is(async () => a.typed().endsWith('x'), true, 'which has the keyboard');
  await key('i', 'cmd');
  await is(async () => (await chat())?.rows.length > 0, true, 'and the chat once more');
  check((await chat()).written === 'Not done', 'with what was written in it');

  // Claude ends just as a message is sent: in the shell it would be a command.
  const marker = path.join(work, 'ran');
  await op('write', { value: `touch ${marker}` });
  process.kill(a.pid, 'SIGKILL');
  await until(() => { try { process.kill(a.pid, 0); return false; } catch { return true; } });
  await op('send');
  await sleep(1200);
  check(!fs.existsSync(marker) && !(await term()).screen.includes(`touch ${marker}`), 'a message for a Claude that has ended is never run as a command');
  await is(chat, null, 'and the terminal is back');
  await send({ cmd: 'key', key: 'e', char: 'e' });
  await is(async () => /e$/.test((await term()).screen.trim()), true, 'with the keyboard');
  check((await term()).agent === null, 'and no switch');

  // One with a folder of its own, set where Tern doesn't see it.
  const other = path.join(work, 'other');
  fs.mkdirSync(path.join(other, 'sessions'), { recursive: true });
  await send({ cmd: 'key', key: 'backspace' });
  const b = await agent(`CLAUDE_CONFIG_DIR=${other} `, other);
  b.session('d1');
  await is(async () => (await term()).agent, 'Claude', 'Claude Code with another folder for its files is found');
  await key('i', 'cmd');
  await is(async () => (await chat())?.conversation, 'd1', 'and its conversation');
  check((await chat()).written === `touch ${marker}`, 'what was written when the last one ended is still there');
  // It ends while the editor has the keyboard.
  await send({ cmd: 'mouse', kind: 'click', x: 1100, y: 420 });
  await state();
  process.kill(b.pid, 'SIGKILL');
  await is(chat, null, 'it ends');
  await sleep(300);
  const shell = (await term()).screen.trim();
  await send({ cmd: 'key', key: 'q', char: 'q' });
  await sleep(300);
  check((await term()).screen.trim() === shell, 'and the shell does not take the keyboard from the editor');

  // A terminal that isn't on screen isn't looked into: what is found shows only on screen.
  await send({ cmd: 'action', name: 'focus_terminal' });
  const e = await agent(`CLAUDE_CONFIG_DIR=${other} `, other);
  const began = Date.now();
  await send({ cmd: 'action', name: 'new_terminal' });
  await is(async () => (await state()).terminals.length, 2, 'another terminal is shown');
  e.session('e1');
  await e.says('.');
  await sleep(900);
  check((await term()).agent === null, 'Claude Code that starts in a hidden terminal is not looked for');
  // Longer than a program that is watched from its start is asked for a folder of its own.
  await sleep(8300 - (Date.now() - began));
  await send({ cmd: 'action', name: 'select_terminal:0' });
  await is(async () => (await term()).agent, 'Claude', 'it is found when its terminal is shown');
  await key('i', 'cmd');
  await is(async () => (await chat())?.conversation, 'e1', 'and has its chat');
  const beating = async () => (await chat()).beating;
  await e.says(WORKING);
  await is(beating, true, 'it shows that Claude works');
  await send({ cmd: 'action', name: 'select_terminal:1' });
  await is(beating, false, 'but nothing moves in a hidden terminal');
  await send({ cmd: 'action', name: 'select_terminal:0' });
  await is(beating, true, 'until it is shown again');
  await send({ cmd: 'action', name: 'select_terminal:1' });
  process.kill(e.pid, 'SIGKILL');
  await sleep(500);
  await send({ cmd: 'action', name: 'select_terminal:0' });
  await is(chat, null, 'ended while hidden, the terminal is back when it is shown');
  await sleep(300);
  await send({ cmd: 'key', key: 'k', char: 'k' });
  await is(async () => /k$/.test((await term()).screen.trim()), true, 'with the keyboard');
  check(child.exitCode === null && child.signalCode === null, 'Tern is running');
} finally {
  child.kill();
  copyText(savedClipboard);
  await cleanUp(work);
}
console.log(failures.length ? `\n${failures.length} failed:\n${failures.join('\n')}` : '\nall passed');
process.exit(failures.length ? 1 : 0);
