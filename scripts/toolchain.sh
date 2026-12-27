#!/usr/bin/env bash
# Puts the compiler that the app includes on Windows into a folder:
#   scripts/toolchain.sh toolchain
# It is llvm-mingw: Clang, LLD, clangd, LLDB, libc++ and the Windows headers.
set -euo pipefail

version=20261215
name="llvm-mingw-$version-ucrt-x86_64"
checksum=UNKNOWN

folder=$1
archive=$(mktemp -d)/toolchain.zip
curl --fail --silent --show-error --location --retry 3 --output "$archive" \
  "https://github.com/mstorsjo/llvm-mingw/releases/download/$version/$name.zip"

actual=$(sha256sum "$archive" | cut -d ' ' -f 1)
if [ "$actual" != "$checksum" ]; then
  echo "The download has the checksum $actual instead of $checksum" >&2
  exit 1
fi

unpacked=$(mktemp -d)
unzip -q "$archive" -d "$unpacked"
rm -rf "$folder"
mv "$unpacked/$name" "$folder"
