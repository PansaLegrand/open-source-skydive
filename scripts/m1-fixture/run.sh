#!/bin/sh
# Usage from repository root:
#   mkdir -p .local
#   sh scripts/m1-fixture/run.sh > .local/m1.jsonl
#   # Press Reorder once, then select Blue Report, widen by 80 points and
#   # undo the resize through the assistant. Close the window before scoring.
#   node scripts/m1-fixture/verify.mjs .local/m1.jsonl
# For a separate movement run, use a fresh process and press Move ×100.
# Close after the button becomes available again and pass 'movement' after FILE.
set -eu
cd "$(dirname "$0")/../.."
case "${1:-}" in
  --build-only|"") ;;
  *) echo "Usage: $0 [--build-only]" >&2; exit 2 ;;
esac
app=".local/Skydive Reports.app"
bin="$app/Contents/MacOS/skydive-reports"
mkdir -p "$app/Contents/MacOS"
cp scripts/m1-fixture/Info.plist "$app/Contents/Info.plist"
swiftc -swift-version 5 -parse-as-library scripts/m1-fixture/Reports.swift -o "$bin"
codesign --force --sign - "$app" >&2
codesign --verify --strict "$app"
if [ "${1:-}" = --build-only ]; then exit 0; fi
exec "$bin"
