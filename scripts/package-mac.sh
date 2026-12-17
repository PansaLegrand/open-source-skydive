#!/bin/sh
# The managed local preview uses a pinned signer. CI ZIPs stay independent.
set -eu
cd "$(dirname "$0")/.."
output=dist
case "${1:-}" in
  --preview|--apps-only) exec node scripts/mac-preview/manage.mjs build ;;
  --stage-preview)
    output=$2
    identity=$3
    test -d "$output" && test ! -L "$output" && test -z "$(ls -A "$output")" || exit 1
    printf '%s' "$identity" | grep -Eq '^[A-F0-9]{40}$' || exit 1
    ;;
  "") identity=- ;;
  *) exit 2 ;;
esac
app="$output/Open Source Skydive.app"
sh scripts/m1-fixture/run.sh --build-only
fixture="$output/Skydive Reports.app"
ditto --norsrc --noextattr '.local/Skydive Reports.app' "$fixture"
if [ "$identity" != "-" ]; then
  /usr/bin/codesign --force --sign "$identity" --timestamp=none "$fixture"
fi
codesign --verify --strict "$fixture"
fixture_sha=$(shasum -a 256 "$fixture/Contents/MacOS/skydive-reports" | cut -d' ' -f1)
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp apps/desktop/src-tauri/icons/icon.icns "$app/Contents/Resources/"
# Packaging never fetches weights. The explicit developer setup step does.
if [ -e models/ggml-base.bin ]; then
  node scripts/prepare-voice.mjs --stage "$app/Contents/Resources"
elif [ -e "$app/Contents/Resources/ggml-base.bin" ]; then
  echo "Refusing to reuse old model resources. Run npm run voice:setup first." >&2
  exit 1
else
  cp docs/whisper-license.txt "$app/Contents/Resources/"
fi
cp apps/desktop/src-tauri/target/debug/open-source-skydive "$app/Contents/MacOS/"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Open Source Skydive</string>
<key>CFBundleIdentifier</key><string>io.github.pansalegrand.opensourceskydive</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>open-source-skydive</string>
<key>CFBundleVersion</key><string>25</string>
<key>NSSpeechRecognitionUsageDescription</key><string>Recognize spoken requests on this Mac while you are listening hands-free or using Window actions.</string>
<key>NSAppleEventsUsageDescription</key><string>Verify unsaved Pages documents or create a reviewed Mail draft with no recipients. Skydive cannot send mail.</string>
<key>NSMicrophoneUsageDescription</key><string>Listen for requests or interrupt spoken replies when you enable the local microphone. Only the separate voice and screen sharing feature sends audio to a service you approve.</string>
<key>NSScreenCaptureUsageDescription</key><string>Capture only the window you select for visual guidance.</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
if [ "${1:-}" = --stage-preview ]; then
  # Never match the ad-hoc CI bundle's privacy entry.
  plutil -replace CFBundleIdentifier -string io.github.pansalegrand.opensourceskydive.preview "$app/Contents/Info.plist"
  plutil -replace CFBundleName -string "Skydive Preview" "$app/Contents/Info.plist"
  plutil -insert CFBundleDisplayName -string "Skydive Preview" "$app/Contents/Info.plist"
fi
version=$(node -p 'require("./package.json").version')
plutil -insert CFBundleShortVersionString -string "${version%%-*}" "$app/Contents/Info.plist"
plutil -insert SkydivePreviewVersion -string "$version" "$app/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Add :SkydiveReportsSHA256 string $fixture_sha" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
/usr/bin/codesign --force --sign "$identity" --timestamp=none "$app"
codesign --verify --strict "$app"
if [ -f "$app/Contents/Resources/ggml-base.bin" ]; then
  "$app/Contents/MacOS/open-source-skydive" --verify-voice-model
fi
if [ "${1:-}" = --stage-preview ]; then exit 0; fi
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
