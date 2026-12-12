#!/bin/sh
set -eu

if [ "$#" -ne 2 ]; then
    echo "Usage: sh packaging/macos.sh BINARY OUTPUT_DIRECTORY" >&2
    exit 2
fi
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
bundle="$2/Climate Lab.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
install -m644 "$root/assets/climate-lab.icns" "$bundle/Contents/Resources/climate-lab.icns"
install -m755 "$1" "$bundle/Contents/MacOS/climate-lab"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")
cat > "$bundle/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>climate-lab</string>
    <key>CFBundleIconFile</key><string>climate-lab.icns</string>
    <key>CFBundleIdentifier</key><string>local.climate-lab</string>
    <key>CFBundleName</key><string>Climate Lab</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>${version}</string>
    <key>CFBundleShortVersionString</key><string>${version}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
codesign --force --sign - "$bundle"
