#!/bin/bash
# Produce a self-contained, locally signed application and a versioned ZIP.
set -euo pipefail
cd "$(dirname "$0")/.."
# Keep local account names and build roots out of embedded Rust source locations.
sep=$(printf '\037')
flags="--remap-path-prefix=$HOME=/home/build${sep}--remap-path-prefix=$PWD=/src/tapecraft${sep}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --release --locked --package tapecraft
version=$(target/release/tapecraft --version | cut -d ' ' -f 2)
arch=$(uname -m)
mkdir -p dist
stage=$(mktemp -d "$PWD/target/macos.XXXXXX")
app="$stage/TapeCraft.app"
resources="$app/Contents/Resources"
mkdir -p "$resources/docs" "$app/Contents/MacOS" "$stage/TapeCraft.iconset"
cp target/release/tapecraft "$app/Contents/MacOS/tapecraft"
cp LICENSE README.md CONTRIBUTING.md AGENTS.md ROADMAP.md CHANGELOG.md "$resources/"
mkdir -p "$resources/docs/decisions" "$resources/memory/sessions"
cp docs/*.md docs/workspace.png docs/settings.png "$resources/docs/"
cp docs/decisions/*.md "$resources/docs/decisions/"
cp memory/BOARD.md "$resources/memory/"
cp memory/sessions/*.md "$resources/memory/sessions/"
mkdir -p "$resources/crates/tapecraft-archive" "$resources/.github/workflows"
cp crates/tapecraft-archive/README.md "$resources/crates/tapecraft-archive/"
mkdir -p "$resources/crates/tapecraft-catalog"
cp crates/tapecraft-catalog/README.md "$resources/crates/tapecraft-catalog/"
cp .github/workflows/ci.yml "$resources/.github/workflows/"
python3 scripts/notices.py > "$resources/THIRD_PARTY.txt"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" assets/tapecraft.png --out "$stage/TapeCraft.iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size*2))
    sips -z "$double" "$double" assets/tapecraft.png --out "$stage/TapeCraft.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$stage/TapeCraft.iconset" -o "$resources/TapeCraft.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>TapeCraft</string>
<key>CFBundleDisplayName</key><string>TapeCraft</string>
<key>CFBundleExecutable</key><string>tapecraft</string>
<key>CFBundleIconFile</key><string>TapeCraft.icns</string>
<key>CFBundleIdentifier</key><string>technology.maierhofer.tapecraft</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>TapeCraft selection</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Owner</string>
<key>LSItemContentTypes</key><array><string>technology.maierhofer.tapecraft.reference</string></array>
</dict></array>
<key>UTExportedTypeDeclarations</key><array><dict>
<key>UTTypeIdentifier</key><string>technology.maierhofer.tapecraft.reference</string>
<key>UTTypeDescription</key><string>TapeCraft selection</string>
<key>UTTypeConformsTo</key><array><string>public.json</string></array>
<key>UTTypeTagSpecification</key><dict>
<key>public.filename-extension</key><array><string>tapecraft</string></array>
</dict></dict></array>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --deep --strict --verbose=2 "$app"
if LC_ALL=C grep -rFql "$HOME/" "$app"; then
    echo "Local home directory found in release bundle" >&2
    exit 1
fi
zip="TapeCraft-$version-macos-$arch.zip"
ditto -c -k --norsrc --keepParent "$app" "$stage/$zip"
mv "$stage/$zip" "dist/$zip"
(cd dist && shasum -a 256 "$zip" > "$zip.sha256")
echo "Bundle: $app"
echo "Package: dist/$zip"
