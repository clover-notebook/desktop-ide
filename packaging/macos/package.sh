#!/usr/bin/env bash
# Makes the disk image for macOS from a folder with the program, its licenses and the
# compiler that `scripts/mac-toolchain.py` made:
#   packaging/macos/package.sh contents 0.1.0 packages
set -euo pipefail

contents=$1
version=$2
packages=$3
here=$(cd "$(dirname "$0")" && pwd)
disk=$(mktemp -d)
app="$disk/Clover Notebook.app/Contents"
mkdir -p "$packages" "$app/MacOS" "$app/Resources"

cp "$contents/clover-notebook" "$contents/clover" "$app/MacOS/"
cp "$contents/licenses.html" "$contents/LICENSE.txt" "$here/clover.icns" "$app/Resources/"
# Its files find each other from anywhere, as long as they stay together.
cp -R "$contents/toolchain" "$contents/build-tools" "$app/Resources/"
sed -e "s/VERSION/$version/" -e "s/MINIMUM/${MACOSX_DEPLOYMENT_TARGET:?}/" "$here/Info.plist" > "$app/Info.plist"
plutil -lint "$app/Info.plist"
# Without a membership at Apple this only says that nobody changed the files since.
# People still have to allow the app the first time.
# From the inside to the outside.
codesign --force --sign - "$app/MacOS/clover"
codesign --force --sign - "$disk/Clover Notebook.app"
codesign --verify --strict "$disk/Clover Notebook.app"

ln -s /Applications "$disk/Applications"
hdiutil create -quiet -volname "Clover Notebook" -srcfolder "$disk" -fs HFS+ -format ULMO \
  "$packages/clover-notebook-$version-macos.dmg"
