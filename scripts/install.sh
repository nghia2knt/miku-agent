#!/bin/sh
set -e
cd "$(dirname "$0")/.."
./scripts/bundle.sh
SRC="target/release/bundle/Miku Agent.app"
DST="/Applications/Miku Agent.app"
pkill -f "Miku Agent.app/Contents/MacOS/miku-agent" 2>/dev/null || true
rm -rf "$DST"
ditto "$SRC" "$DST"
DATA="$HOME/Library/Application Support/dev.mikuagent.desktop"
if [ -f config-project.yaml ] && [ ! -f "$DATA/config-project.yaml" ]; then
  mkdir -p "$DATA"
  cp config-project.yaml "$DATA/config-project.yaml"
  echo "seeded: $DATA/config-project.yaml"
fi
osascript -e 'tell application "System Events"' \
  -e 'if exists login item "Miku Agent" then delete login item "Miku Agent"' \
  -e 'make login item at end with properties {name:"Miku Agent", path:"/Applications/Miku Agent.app", hidden:false}' \
  -e 'end tell' >/dev/null
open "$DST"
echo "installed: $DST (login item on)"
