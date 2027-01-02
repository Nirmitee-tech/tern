// Stands in for Claude Code in tests/chat.mjs, as far as its prompt goes: it draws the prompt at the bottom of the
// screen as version 2.1.358 does (between two lines, with a faint hint while it is empty) and takes what is typed the
// way it does: Return sends, ⌥Return and a backslash before Return start a new line, Ctrl+U deletes a line but not the !
// of a command to the shell, which Backspace does, Ctrl+V takes the picture on the clipboard. The test connects to its
// socket, is told its pid, and sends JSON lines: `print` (bytes for the screen), `prompt` (false hides it, as a question
// or menu does; a text puts that in it, as when Claude is stopped), `slow` (milliseconds before it draws what is typed),
// `scrolls` (whether a prompt too tall for half the screen scrolls, as when Claude uses the whole screen; else it grows
// past the top), `quit`. What the terminal types goes to a file.
// Asked for what it offers (-p and a control request on its input), it answers that and ends, and notes it in the file
// `asked` of its configuration folder.
// Usage: node claude.mjs <socket> <typed file>
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { StringDecoder } from 'node:string_decoder';

if (process.argv[2] === '-p') {
  let asked = '';
  for await (const part of process.stdin) asked += part;
  fs.appendFileSync(path.join(process.env.CLAUDE_CONFIG_DIR, 'asked'), `${JSON.stringify({ cwd: process.cwd(), args: process.argv.slice(2), asked: JSON.parse(asked) })}\n`);
  const commands = [
    { name: 'graphify', description: 'Any input to a graph', argumentHint: '' },
    { name: 'review:deep', description: 'Review it well', argumentHint: '[path]' },
    { name: 'usage', description: 'Show what was used', argumentHint: '', aliases: ['cost'] },
    { name: 'effort', description: 'Set the effort', argumentHint: '<low|medium|high>' },
    { name: 'fast', description: 'Toggle fast mode', argumentHint: '[on|off]' },
    { name: 'compact', description: 'Free up context', argumentHint: '<optional instructions>' },
  ];
  const model = (value, displayName, description, resolvedModel) => ({ value, displayName, description, resolvedModel });
  const models = [model('default', 'Default (recommended)', 'Opus 5.6', 'claude-opus-5-6'), model('opus', 'Opus 5.6', 'For complex work', 'claude-opus-5-6'), model('haiku', 'Haiku 5.5', 'For quick answers', 'claude-haiku-5-5')];
  setTimeout(() => {
    console.log(JSON.stringify({ type: 'control_response', response: { subtype: 'success', request_id: JSON.parse(asked).request_id, response: { commands, models } } }));
    process.exit(0);
  }, 300);
  await new Promise(() => {});
}

const [socket, typed] = process.argv.slice(2);
let [text, shown, slow, sent, scrolls] = ['', true, 0, 0, false];

function draw() {
  if (!shown) return;
  const edge = (label = '') => `\x1b[38;2;136;136;136m${label.padEnd(process.stdout.columns, '─')}\x1b[m`;
  const lines = text ? text.split('\n') : [`\x1b[2m${sent ? 'Press up to edit queued messages' : 'Try "fix lint errors"'}\x1b[22m`];
  const inside = lines.map((l, i) => (i ? `  ${l}` : l.startsWith('!') ? `! ${l.slice(1)}` : `❯\u00a0${l}`));
  const hidden = scrolls ? Math.max(0, inside.length - Math.max(3, Math.floor(process.stdout.rows / 2) - 5)) : 0;
  const rows = [edge(hidden ? `─── ↑ ${hidden} more ` : ''), ...inside.slice(hidden), edge(), '  ⏸ manual mode on'].slice(-process.stdout.rows);
  const top = process.stdout.rows - rows.length + 1;
  // From some lines above, where a longer text was.
  process.stdout.write(`\x1b7\x1b[${Math.max(1, top - 4)};1H\x1b[J${rows.map((r, i) => `\x1b[${top + i};1H${r}`).join('')}\x1b8`);
}

// A long text comes in parts, which may end in the middle of a letter or of ⌥Return.
const decoder = new StringDecoder('utf8');
let rest = '';
process.stdin.setRawMode(true);
process.stdin.on('data', (d) => {
  fs.appendFileSync(typed, d);
  // So many at once are a paste with nothing in it.
  if (!shown || /^\x15{64,}$/.test(String(d))) return;
  const keys = rest + decoder.write(d);
  rest = keys.endsWith('\x1b') ? '\x1b' : '';
  for (const key of keys.slice(0, keys.length - rest.length).match(/\x1b\r|\x1b\[[0-9;]*[A-Za-z]|[\s\S]/gu) ?? []) {
    if (key === '\x1b\r') text += '\n';
    else if (key === '\r' && text.endsWith('\\')) text = `${text.slice(0, -1)}\n`;
    else if (key === '\r') { sent += text ? 1 : 0; text = ''; }
    else if (key === '\x15') text = text.endsWith('\n') ? text.slice(0, -1) : text.slice(0, Math.max(text.startsWith('!') ? 1 : 0, text.lastIndexOf('\n') + 1));
    else if (key === '\x7f') text = text.slice(0, -1);
    else if (key === '\x16') text += '[Image #1]';
    else if (key >= ' ') text += key;
  }
  setTimeout(draw, slow);
});
process.stdout.on('resize', draw);
net.createServer((c) => {
  c.write(String(process.pid));
  let buf = '';
  c.on('data', (d) => {
    buf += d;
    for (let i; (i = buf.indexOf('\n')) >= 0; buf = buf.slice(i + 1)) {
      const say = JSON.parse(buf.slice(0, i));
      if (say.quit) process.exit(0);
      if (say.slow !== undefined) slow = say.slow;
      if (say.scrolls !== undefined) scrolls = say.scrolls;
      if (say.prompt !== undefined) [shown, text] = [say.prompt !== false, typeof say.prompt === 'string' ? say.prompt : ''];
      process.stdout.write(say.print ?? '', () => { draw(); process.stdout.write('', () => c.write('ok')); });
    }
  });
}).listen(socket);
draw();
