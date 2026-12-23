// Deletes a test's temporary folder when it is done with it (not with TERN_KEEP=1).
import fs from 'node:fs';

/** A shell that was open in Tern may still be writing its history in `dir`, which fails the delete with ENOTEMPTY.
 *  Node's own `maxRetries` doesn't help: it tries the folder again without looking for new files. So start over. A
 *  folder that still can't be deleted after 3 seconds is named, and doesn't fail a test that passed. */
export async function cleanUp(dir) {
  if (process.env.TERN_KEEP) return;
  for (let tries = 30; ; tries--) {
    try {
      return fs.rmSync(dir, { recursive: true, force: true });
    } catch (e) {
      if (tries === 0) return console.warn(`Could not delete ${dir}: ${e.code}`);
      await new Promise((r) => setTimeout(r, 100));
    }
  }
}
