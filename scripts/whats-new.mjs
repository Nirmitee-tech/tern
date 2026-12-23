#!/usr/bin/env node
// Writes assets/whats-new.md: what Settings > About Tern lists under "What's new" for a version. It is compiled into
// the app, so the notes are always those of the build that shows them, and Tern asks GitHub for nothing.
//
// The notes are the titles of the pull requests merged since the last version, sorted by their branches' types: feat/
// is New, perf/ is Improved and fix/ is Fixed. The other types (docs/, test/, ci/…), and pull requests that changed
// nothing in the app, are for the people who work on Tern, and are left out.
//
// scripts/auto-release.mjs and scripts/release.sh write it as part of the release commit; don't edit it by hand.
//
//   node scripts/whats-new.mjs 0.9.0                    the notes of 0.9.0: everything since the last version tag
//   node scripts/whats-new.mjs 0.8.0 v0.7.1..v0.8.0     the notes of the commits in a range
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

export const FILE = 'assets/whats-new.md';
/** What is part of the app: a change to anything else gives nobody a different Tern. */
export const APP = /^(src\/|assets\/|bin\/|Cargo\.toml$|Cargo\.lock$|scripts\/bundle\.sh$)/;
const PARTS = [['New', 'feat'], ['Improved', 'perf'], ['Fixed', 'fix']];

const repo = process.env.GITHUB_REPOSITORY || 'Nirmitee-tech/tern';
const git = (...a) => execFileSync('git', a, { encoding: 'utf8' }).trim();
const lines = (text) => text.split('\n').filter(Boolean);

/** The version tags (v1.2.3), oldest first. */
export function versionTags() {
  const parse = (v) => v.slice(1).split('.').map(Number);
  const compare = (a, b) => parse(a).reduce((r, n, i) => r || n - parse(b)[i], 0);
  return lines(git('tag', '--list', 'v*')).filter((t) => /^v\d+\.\d+\.\d+$/.test(t)).sort(compare);
}

/**
 * The commits of a range, oldest first: { sha, subject, app, prs, error }. `app` is whether it changed the app, `prs`
 * the merged pull requests it came with, and `error` why those couldn't be looked up.
 */
export async function commitsIn(range) {
  const headers = { accept: 'application/vnd.github+json', 'user-agent': 'tern-auto-release' };
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (token) headers.authorization = `Bearer ${token}`;
  const commits = [];
  for (const sha of lines(git('log', '--reverse', '--format=%H', range))) {
    const commit = {
      sha,
      subject: git('show', '-s', '--format=%s', sha),
      app: lines(git('show', '-m', '--first-parent', '--format=', '--name-only', sha)).some((f) => APP.test(f)),
      prs: [],
    };
    try {
      const res = await fetch(`https://api.github.com/repos/${repo}/commits/${sha}/pulls`, { headers });
      if (!res.ok) throw new Error(`GitHub answered ${res.status}`);
      commit.prs = (await res.json()).filter((pr) => pr.merged_at).map((pr) => ({ number: pr.number, title: pr.title, ref: pr.head.ref }));
    } catch (e) {
      commit.error = e.message;
    }
    commits.push(commit);
  }
  return commits;
}

/** The notes of `version`, from its commits. */
export function whatsNew(version, commits) {
  const items = new Map();
  for (const { subject, app, prs } of commits) {
    if (!app || /^Release v\d/.test(subject)) continue;
    // Without its pull request a commit counts as a fix, as it does for the version's step; GitHub ends the subject of
    // a squashed one with its number.
    const found = prs.length ? prs : [{ title: subject.replace(/ \(#\d+\)$/, ''), ref: 'fix/' }];
    for (const { number, title, ref } of found) {
      items.set(number ?? subject, { type: ref.split('/')[0], title: title.replace(/\s+/g, ' ').trim() });
    }
  }
  const parts = PARTS.map(([heading, type]) => {
    const titles = [...items.values()].filter((i) => i.type === type).map((i) => `- ${i.title}\n`);
    return titles.length ? `\n## ${heading}\n\n${titles.join('')}` : '';
  });
  return `# ${version}\n${parts.join('')}`;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const [version, range] = process.argv.slice(2);
  if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) {
    console.error('usage: node scripts/whats-new.mjs <version, such as 0.9.0> [<range, such as v0.8.0..HEAD>]');
    process.exit(2);
  }
  const last = versionTags().at(-1);
  if (!range && !last) {
    console.error('No version tag such as v1.2.3 here: fetch the tags first (git fetch --tags).');
    process.exit(2);
  }
  const commits = await commitsIn(range ?? `${last}..HEAD`);
  for (const c of commits) if (c.error) console.error(`Couldn't read the pull request of ${c.sha.slice(0, 7)} (${c.error}); it counts as a fix.`);
  const text = whatsNew(version, commits);
  fs.writeFileSync(FILE, text);
  console.log(`Wrote ${FILE}:\n\n${text}`);
}
