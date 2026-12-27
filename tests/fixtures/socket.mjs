// Where a Tern with the data folder `dir` listens: a socket in it, or on Windows a pipe named after it.
import path from 'node:path';

export const windows = process.platform === 'win32';
export const socketIn = (dir) => (windows ? '\\\\?\\pipe\\' : '') + path.join(dir, 'tern.sock');
