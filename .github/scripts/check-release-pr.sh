#!/usr/bin/env bash
# Quick check for a release-plz pull request. It replaces the full test suite
# on release-plz-* branches, because such a pull request only bumps versions
# and changelogs: the code it releases was already tested on main.
#
# Fails if the branch changes anything besides the release files, if the
# crates disagree on the version, if Cargo.lock does not match, or if a
# changelog has no section for the new version.
set -euo pipefail

base="${1:-origin/main}"
allowed='^(Cargo\.lock|crates/ragite(-(chunking|embedding|models|sqlite))?/(Cargo\.toml|CHANGELOG\.md))$'

changed=$(git diff --name-only "$(git merge-base "$base" HEAD)" HEAD)
echo "Changed files:"
echo "$changed"
other=$(printf '%s\n' "$changed" | grep -Ev "$allowed" | grep -v '^$' || true)
if [ -n "$other" ]; then
  echo "::error::A release pull request may change only versions and changelogs. Also changed: $(echo $other)"
  exit 1
fi

crate_version() { sed -n 's/^version = "\(.*\)"$/\1/p' "crates/$1/Cargo.toml" | head -n1; }
lock_version() { awk -v n="$1" '$0 == "name = \"" n "\"" { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock; }

crates="ragite ragite-chunking ragite-embedding ragite-models ragite-sqlite"

# The five crates share one version (version_group = "ragite").
version=""
for crate in $crates; do
  v=$(crate_version "$crate")
  if [ -z "$version" ]; then
    version="$v"
  elif [ "$v" != "$version" ]; then
    echo "::error::crates disagree on the version: $crate is $v, expected $version."
    exit 1
  fi
done

if [ -z "$version" ]; then
  echo "::error::no crate has a version."
  exit 1
fi
echo "version $version"

for crate in $crates; do
  locked=$(lock_version "$crate")
  if [ "$locked" != "$version" ]; then
    echo "::error::Cargo.lock has $crate $locked, Cargo.toml has $version."
    exit 1
  fi
done

for crate in $crates; do
  if ! grep -Eq "^## \[$(printf '%s' "$version" | sed 's/\./\\./g')\]" "crates/$crate/CHANGELOG.md"; then
    echo "::error::crates/$crate/CHANGELOG.md has no section for $version."
    exit 1
  fi
done

echo "Release pull request for $version is consistent."
