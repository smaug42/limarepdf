#!/usr/bin/env bash
# Makes LimarePDF-<version>.dmg holding a universal LimarePDF.app (Apple Silicon and Intel), on macOS.
#
#   packaging/macos/make-dmg.sh <output folder>
#
# Run from the repository root after building both targets:
#   cargo build --release --target aarch64-apple-darwin --target x86_64-apple-darwin
# (CI's macos-dmg job puts the two Mac build jobs' programs there instead.)
# It needs cargo-about, for the crates' licences (packaging/package-notices.sh says which version).
# The app is signed ad hoc only (no Apple Developer ID), so Gatekeeper asks once.
set -euo pipefail

out=$1
here=$(cd "$(dirname "$0")" && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$(mktemp -d)
# The work folder goes however the script ends, a failed step included.
trap 'rm -rf "$work"' EXIT
app="$work/stage/LimarePDF.app"

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for bin in limarepdf limarepdf-cli; do
    lipo -create -output "$app/Contents/MacOS/$bin" \
        "target/aarch64-apple-darwin/release/$bin" "target/x86_64-apple-darwin/release/$bin"
done
sed "s/VERSION/$version/g" "$here/Info.plist" > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# The icon: every size iconutil wants up to the source's 256 px.
iconset="$work/limarepdf.iconset"
mkdir "$iconset"
for size in 16 32 128 256; do
    sips -z $size $size docs/images/icon.png --out "$iconset/icon_${size}x${size}.png" > /dev/null
done
for size in 16 32 128; do
    sips -z $((size * 2)) $((size * 2)) docs/images/icon.png --out "$iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/limarepdf.icns"

# The README, changelog and security notes, linking to the online guide (package-docs.sh), and the licences.
res="$app/Contents/Resources"
bash "$here/../package-docs.sh"
cp target/package-docs/README.md target/package-docs/CHANGELOG.md target/package-docs/SECURITY.md "$res/"
cp LICENSE-MIT LICENSE-APACHE "$res/"
# The crates' licences, for both kinds of Mac.
bash "$here/../package-notices.sh" aarch64-apple-darwin x86_64-apple-darwin
cp target/package-notices/THIRD-PARTY-LICENSES.html "$res/"
cp crates/limarepdf-core/models/README.md "$res/OCR-MODEL.md"
cp crates/limarepdf-gui/assets/fonts/OFL.txt "$res/FONT-LICENSE-Inter.txt"
cp crates/limarepdf-gui/assets/fonts/LICENSE-Phosphor.txt "$res/FONT-LICENSE-Phosphor.txt"
for f in OFL-Liberation OFL-OldStandardTT OFL-CrimsonPro OFL-ArchivoNarrow OFL-Caveat OFL-CedarvilleCursive \
  LICENSE-HomemadeApple OFL-Zeyada; do
  cp "crates/limarepdf-core/assets/fonts/$f.txt" "$res/FONT-LICENSE-${f#*-}.txt"
done
cp crates/limarepdf-core/assets/dictionaries/README_en_CA.txt "$res/DICTIONARY-LICENSE-English.txt"
cp crates/limarepdf-core/assets/dictionaries/README_dict_fr.txt "$res/DICTIONARY-LICENSE-French.txt"
cp crates/limarepdf-core/assets/dictionaries/LICENSE-MPL-2.0.txt "$res/LICENSE-MPL-2.0.txt"

# lipo drops the linker's ad hoc signatures; Apple Silicon won't run unsigned code.
codesign --force --sign - "$app/Contents/MacOS/limarepdf-cli"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ln -s /Applications "$work/stage/Applications"
mkdir -p "$out"
hdiutil create -volname "LimarePDF $version" -srcfolder "$work/stage" -fs HFS+ -format UDZO -ov \
    "$out/LimarePDF-$version.dmg"
