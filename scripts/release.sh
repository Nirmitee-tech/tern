#!/bin/sh
# Publish a new version of Tern:  scripts/release.sh 0.3.1
# Sets the version in Cargo.toml, writes what's new in it (scripts/whats-new.mjs), commits, tags v0.3.1 and
# pushes main and the tag. GitHub then builds Tern.app and publishes it as a release
# (.github/workflows/release.yml), and every installed Tern offers it next to its settings button.
set -eu
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

NEW=${1:?usage: scripts/release.sh <version, such as 0.3.1>}
NEW=${NEW#v}
echo "$NEW" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || { echo "A version looks like 1.2.3, not $NEW." >&2; exit 1; }
[ "$(git branch --show-current)" = main ] || { echo "Release from main." >&2; exit 1; }
[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "Commit or stash your changes first." >&2; exit 1; }
git fetch -q origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "main and origin/main differ: pull or push first." >&2; exit 1; }
OLD=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "$OLD" = "$NEW" ] || [ "$(printf '%s\n%s\n' "$OLD" "$NEW" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)" != "$NEW" ]; then
  echo "$NEW is not newer than $OLD." >&2
  exit 1
fi

# The first `version = ` line is the package's own.
sed -i '' "1,/^version = /s/^version = \".*\"/version = \"$NEW\"/" Cargo.toml
cargo update --workspace --offline -q
# Settings > About Tern shows these.
node scripts/whats-new.mjs "$NEW"
git commit -q -m "Release v$NEW" Cargo.toml Cargo.lock assets/whats-new.md
git tag -a "v$NEW" -m "Tern $NEW"
git push -q origin main "v$NEW"
echo "Pushed v$NEW. GitHub builds and publishes it in a few minutes:"
echo "  https://github.com/Nirmitee-tech/tern/actions"
