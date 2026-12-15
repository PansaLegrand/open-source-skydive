#!/bin/sh
# Local development bundle for the current CPU. No developer identity required.
set -eu
cd "$(dirname "$0")/.."
app="dist/Open Source Skydive.app"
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
<key>CFBundleShortVersionString</key><string>0.4.0</string>
<key>CFBundleVersion</key><string>7</string>
<key>NSSpeechRecognitionUsageDescription</key><string>Recognize English commands locally during your selected-window Assist session. No cloud fallback.</string>
<key>NSMicrophoneUsageDescription</key><string>Use the microphone after you start on-device Assist or approve a hosted Live Guide session.</string>
<key>NSScreenCaptureUsageDescription</key><string>Capture only the window you select for visual guidance.</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --norsrc --noextattr --keepParent "$app" dist/skydive-macos.zip
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
ditto -x -k dist/skydive-macos.zip "$scratch"
codesign --verify --strict "$scratch/Open Source Skydive.app"
