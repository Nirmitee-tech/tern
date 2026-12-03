// node-pty's prebuilt spawn-helper is published without the execute bit, so shells fail to
// start with "posix_spawnp failed". Restore it after every install.
import fs from 'node:fs';
import path from 'node:path';

const base = path.join('node_modules', 'node-pty', 'prebuilds');
if (fs.existsSync(base)) {
  for (const dir of fs.readdirSync(base)) {
    const helper = path.join(base, dir, 'spawn-helper');
    if (fs.existsSync(helper)) fs.chmodSync(helper, 0o755);
  }
}
