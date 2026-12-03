// Builds the main process, preload script, renderer and Monaco workers into dist/.
import * as esbuild from 'esbuild';
import { copyFile, mkdir, rm } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const dist = path.join(root, 'dist');
const watch = process.argv.includes('--watch');
const prod = process.argv.includes('--prod');

const shared = {
  bundle: true,
  sourcemap: prod ? false : 'linked',
  minify: prod,
  logLevel: 'warning',
  absWorkingDir: root,
};

const monacoWorkers = {
  'editor.worker': 'monaco-editor/editor/editor.worker.js',
  'json.worker': 'monaco-editor/languages/features/json/json.worker.js',
  'css.worker': 'monaco-editor/languages/features/css/css.worker.js',
  'html.worker': 'monaco-editor/languages/features/html/html.worker.js',
  'ts.worker': 'monaco-editor/languages/features/typescript/ts.worker.js',
};

const builds = [
  {
    ...shared,
    entryPoints: ['src/main/main.ts'],
    outfile: 'dist/main/main.js',
    platform: 'node',
    format: 'cjs',
    target: 'node22',
    external: ['electron', 'node-pty'],
  },
  {
    ...shared,
    entryPoints: ['src/preload/preload.ts'],
    outfile: 'dist/preload/preload.js',
    platform: 'node',
    format: 'cjs',
    target: 'node22',
    external: ['electron'],
  },
  {
    ...shared,
    entryPoints: ['src/renderer/main.ts'],
    outdir: 'dist/renderer',
    platform: 'browser',
    format: 'esm',
    splitting: true,
    target: 'chrome130',
    chunkNames: 'chunks/[name]-[hash]',
    assetNames: 'assets/[name]-[hash]',
    loader: { '.ttf': 'file', '.woff': 'file', '.woff2': 'file' },
  },
  {
    ...shared,
    entryPoints: monacoWorkers,
    outdir: 'dist/renderer/workers',
    platform: 'browser',
    format: 'iife',
    target: 'chrome130',
    sourcemap: false,
  },
];

async function copyStatic() {
  await mkdir(path.join(dist, 'renderer'), { recursive: true });
  await copyFile(path.join(root, 'src/renderer/index.html'), path.join(dist, 'renderer/index.html'));
}

if (!watch) await rm(dist, { recursive: true, force: true });
await copyStatic();

if (watch) {
  const contexts = await Promise.all(builds.map((b) => esbuild.context(b)));
  await Promise.all(contexts.map((c) => c.watch()));
  console.log('Watching for changes…');
} else {
  const started = Date.now();
  await Promise.all(builds.map((b) => esbuild.build(b)));
  console.log(`Built in ${Date.now() - started} ms`);
}
