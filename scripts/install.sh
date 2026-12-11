#!/bin/sh
set -e
cd "$(dirname "$0")/.."
./scripts/bundle.sh
SRC="target/release/bundle/Ani Agent.app"
DST="/Applications/Ani Agent.app"
pkill -f "Ani Agent.app/Contents/MacOS/ani-agent" 2>/dev/null || true
pkill -f "Miku Agent.app/Contents/MacOS/miku-agent" 2>/dev/null || true
rm -rf "$DST" "/Applications/Miku Agent.app"
ditto "$SRC" "$DST"
DATA="$HOME/Library/Application Support/dev.mikuagent.desktop"
if [ -f config-project.yaml ] && [ ! -f "$DATA/config-project.yaml" ]; then
  mkdir -p "$DATA"
  cp config-project.yaml "$DATA/config-project.yaml"
  echo "seeded: $DATA/config-project.yaml"
fi
osascript -e 'tell application "System Events"' \
  -e 'if exists login item "Miku Agent" then delete login item "Miku Agent"' \
  -e 'if exists login item "Ani Agent" then delete login item "Ani Agent"' \
  -e 'end tell' >/dev/null 2>&1 || true
open "$DST"
echo "installed: $DST (launch at login: Settings → General → System, default on)"
