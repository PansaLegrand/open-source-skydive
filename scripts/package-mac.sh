#!/bin/sh
# Local development bundle for the current CPU. No developer identity required.
set -eu
cd "$(dirname "$0")/.."
app="dist/Open Source Skydive.app"
mkdir -p "$app/Contents/MacOS"
cp apps/desktop/src-tauri/target/debug/open-source-skydive "$app/Contents/MacOS/"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Open Source Skydive</string>
<key>CFBundleIdentifier</key><string>io.github.pansalegrand.opensourceskydive</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>open-source-skydive</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" dist/skydive-macos.zip
