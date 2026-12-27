#!/usr/bin/env bash
# Puts the compiler that the app includes on Windows into a folder:
#   scripts/toolchain.sh toolchain
# It is llvm-mingw: Clang, LLD, clangd, LLDB, libc++ and the Windows headers.
set -euo pipefail

version=20261215
name="llvm-mingw-$version-ucrt-x86_64"
checksum=3a8a99a53ba23f48e8f9c41214e3170a97aeb1b0b7d9dd2eb4e2c514669a2797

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
if command -v unzip > /dev/null; then
  unzip -q "$archive" -d "$unpacked"
else
  # Git Bash on Windows has no unzip, but the tar of Windows reads ZIP files.
  "$(cygpath "$SYSTEMROOT")/System32/tar.exe" -xf "$(cygpath -w "$archive")" -C "$(cygpath -w "$unpacked")"
fi
rm -rf "$folder"
mv "$unpacked/$name" "$folder"
