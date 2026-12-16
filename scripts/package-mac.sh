#!/bin/sh
# Local development bundle for the current CPU. No developer identity required.
set -eu
cd "$(dirname "$0")/.."
app="dist/Open Source Skydive.app"
sh scripts/m1-fixture/run.sh --build-only
fixture='dist/Skydive Reports.app'
ditto --norsrc --noextattr '.local/Skydive Reports.app' "$fixture"
codesign --verify --strict "$fixture"
fixture_sha=$(shasum -a 256 "$fixture/Contents/MacOS/skydive-reports" | cut -d' ' -f1)
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp apps/desktop/src-tauri/icons/icon.icns "$app/Contents/Resources/"
cp apps/desktop/src-tauri/target/debug/open-source-skydive "$app/Contents/MacOS/"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Open Source Skydive</string>
<key>CFBundleIdentifier</key><string>io.github.pansalegrand.opensourceskydive</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>open-source-skydive</string>
<key>CFBundleShortVersionString</key><string>0.7.0</string>
<key>CFBundleVersion</key><string>10</string>
<key>NSSpeechRecognitionUsageDescription</key><string>Recognize English commands locally during your selected-window Assist session. No cloud fallback.</string>
<key>NSMicrophoneUsageDescription</key><string>Use the microphone after you start on-device Assist or approve a hosted Live Guide session.</string>
<key>NSScreenCaptureUsageDescription</key><string>Capture only the window you select for visual guidance.</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
/usr/libexec/PlistBuddy -c "Add :SkydiveReportsSHA256 string $fixture_sha" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
# Local users can open the side-by-side applications directly in dist.
if [ "${1:-}" = "--apps-only" ]; then exit 0; fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/pair"
for name in "Open Source Skydive.app" "Skydive Reports.app"; do
  ditto --norsrc --noextattr "dist/$name" "$scratch/pair/$name"
done
ditto -c -k --norsrc --noextattr "$scratch/pair" dist/skydive-macos.zip
ditto -x -k dist/skydive-macos.zip "$scratch/verify"
for name in "Open Source Skydive.app" "Skydive Reports.app"; do
  codesign --verify --strict "$scratch/verify/$name"
done
