// Stands in for Codex in tests/chat-codex.mjs, as far as its screen goes: it draws what the test says and under it the
// prompt as version 0.179.0 does (after a ›, with a faint hint while it is empty, set in on its next lines, the cursor
// in it), and takes what is typed the way it does: Return sends, ⌥Return starts a new line, Ctrl+U deletes a line but not
// the ! of a command to the shell, which Backspace does, and a long paste shows as its length. More than 1000 characters
// typed at once it takes for a paste, with a Return that comes soon after. The test connects to its socket, is told its pid, and sends
// JSON lines: `screen` (the lines above the prompt), `print` (bytes, as for its status), `prompt` (false draws none and
// hides the cursor, as a question or menu does; a text puts that in it), `slow` (milliseconds before it draws what is
// typed), `open` (files to hold open, instead of those before), `quit`. What the terminal types goes to a file.
// Tern knows Codex by the name of its process, so run it with a copy of node of that name.
// Usage: codex codex.mjs <socket> <typed file>
import fs from 'node:fs';
import net from 'node:net';

const [socket, typed] = process.argv.slice(2);
let [text, shown, slow, screen, open] = ['', true, 0, [], []];

function draw() {
  const shell = text.startsWith('!');
  const lines = (shell ? text.slice(1) : text).split('\n');
  const hint = text ? '' : '\x1b[2mAsk Codex to do anything\x1b[22m';
  const prompt = lines.map((l, i) => (i ? `  ${l}` : `\x1b[1m${shell ? '!' : '›'}\x1b[22m ${l}${hint}`));
  const below = shown ? [...prompt, '', '  \x1b[2mGPT-6.2-Sol default · /app\x1b[22m', '  \x1b[2m← for agents · ? for shortcuts\x1b[22m'] : [];
  const rows = [...screen, '', ...below].slice(-process.stdout.rows);
  const at = rows.length - 3; // the prompt's last line, counted from 1
  const cursor = shown ? `\x1b[${at};${3 + lines.at(-1).length}H\x1b[?25h` : '\x1b[?25l';
  process.stdout.write(`\x1b[H\x1b[J${rows.join('\r\n')}${cursor}`);
}

process.stdin.setRawMode(true);
process.stdin.setEncoding('utf8');
process.stdout.write('\x1b[?2004h');
const LONG = 1000;
let burst = 0; // until when a Return belongs to what was typed at once
let rest = ''; // of a paste that comes in parts
process.stdin.on('data', (d) => {
  fs.appendFileSync(typed, d);
  if (!shown) return;
  const part = rest + d;
  rest = part.lastIndexOf('\x1b[200~') > part.lastIndexOf('\x1b[201~') ? part : '';
  if (rest) return;
  const whole = (paste) => (paste.length > LONG ? `[Pasted Content ${paste.length} chars]` : paste);
  if (part.length > LONG && !part.startsWith('\x1b[200~')) {
    text += whole(part);
    burst = Date.now() + 1000;
    return void setTimeout(draw, slow);
  }
  if (Date.now() < burst) return;
  for (const key of part.match(/\x1b\[200~[\s\S]*?\x1b\[201~|\x1b\r|\x1b\[[0-9;]*[A-Za-z]|[\s\S]/gu) ?? []) {
    const mark = text.startsWith('!') ? 1 : 0;
    if (key.startsWith('\x1b[200~')) text += whole(key.slice(6, -6));
    else if (key === '\x1b\r') text += '\n';
    else if (key === '\r') text = '';
    else if (key === '\x15') text = text.endsWith('\n') ? text.slice(0, -1) : text.slice(0, Math.max(mark, text.lastIndexOf('\n') + 1));
    else if (key === '\x7f') text = text.slice(0, -1);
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
      if (say.quit) { process.stdout.write('\x1b[?2004l\x1b[?25h\x1b[H\x1b[J'); process.exit(0); }
      if (say.slow !== undefined) slow = say.slow;
      if (say.screen !== undefined) screen = say.screen;
      if (say.open) { open.forEach(fs.closeSync); open = say.open.map((file) => fs.openSync(file, 'r')); }
      if (say.prompt !== undefined) [shown, text] = [say.prompt !== false, typeof say.prompt === 'string' ? say.prompt : ''];
      process.stdout.write(say.print ?? '', () => { draw(); process.stdout.write('', () => c.write('ok')); });
    }
  });
}).listen(socket);
draw();
