#!/usr/bin/env bash
# Copies this project into a new `rustshell/` folder of your GitHub repo and pushes it.
# Usage: ./push.sh [git-url]
set -euo pipefail
REPO="${1:-git@github.com:nightmare-eclipse1/quickshell.git}"
SRC="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
git clone "$REPO" "$TMP/repo"
mkdir -p "$TMP/repo/rustshell"
rsync -a --exclude target --exclude .git --exclude push.sh "$SRC"/ "$TMP/repo/rustshell/"
cd "$TMP/repo"
git add rustshell
git commit -m "Add rustshell: native Rust shell for niri"
git push
echo "Pushed to $REPO in folder rustshell/"
