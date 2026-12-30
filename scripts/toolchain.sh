#!/usr/bin/env bash
# Puts the compiler that the app includes on Windows into a folder:
#   scripts/toolchain.sh toolchain
# It is llvm-mingw, less what the app doesn't use: Clang, LLD, LLDB, clangd, libc++
# and the Windows headers, for 64-bit Windows.
set -euo pipefail

version=20261215
name="llvm-mingw-$version-ucrt-x86_64"
checksum=3a8a99a53ba23f48e8f9c41214e3170a97aeb1b0b7d9dd2eb4e2c514669a2797

folder=$1
archive=$(mktemp -d)/toolchain.zip
curl --fail --silent --show-error --location --connect-timeout 30 --speed-limit 1000 --speed-time 60 --retry 3 --output "$archive" \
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

# Only named programs are taken, for two reasons. The archive also has some under
# the GPL, such as BusyBox, Make and widl, which must not come with the app. And
# it is three times larger, mostly because it builds for four kinds of processors.
from=$unpacked/$name
rm -rf "$folder"
mkdir -p "$folder/bin" "$folder/lib/clang"
programs=(clang clang++ clang-23 clangd ld.lld llvm-ar llvm-cov llvm-profdata llvm-symbolizer lldb-dap lldb-server
  clang-scan-deps clang-scan-deps-real)
libraries=(liblldb libpython3.14 libLLVM-23 libclang-cpp libc++ libunwind libwinpthread-1 libomp libclang_rt.asan_dynamic-x86_64)
for program in "${programs[@]}"; do mv "$from/bin/$program.exe" "$folder/bin/"; done
# With this name, LLD speaks like the linker of Visual Studio, whose libraries Clang can use.
cp "$folder/bin/ld.lld.exe" "$folder/bin/lld-link.exe"
for library in "${libraries[@]}"; do mv "$from/bin/$library.dll" "$folder/bin/"; done
# The options that make Clang use its own libraries and linker.
mv "$from"/bin/{mingw32-common,x86_64-w64-windows-gnu,x86_64-pc-windows-gnu}.cfg "$folder/bin/"
mv "$from/include" "$from/x86_64-w64-mingw32" "$from/LICENSE.TXT" "$folder/"
mv "$from"/lib/clang/* "$folder/lib/clang/"
# The module `std`. CMake refuses every project in C++20 or newer without these files.
mkdir "$folder/share"
mv "$from/share/libc++" "$folder/share/"
rm -rf "$folder"/lib/clang/*/lib/linux
find "$folder"/lib/clang/*/lib/windows -type f ! -name '*x86_64*' -delete
# LLDB starts Python, whose library it looks for in this place. It needs only the
# base of it: no tools for making packages, no windows and no documentation.
mkdir -p "$folder/python/lib"
mv "$from/python/lib/python3.14" "$folder/python/lib/"
(
  cd "$folder/python/lib/python3.14"
  rm -rf config-3.14 ensurepip idlelib pydoc_data test tkinter turtle.py turtledemo venv
  # They need libraries that aren't here.
  rm -f lib-dynload/_ctypes* lib-dynload/_ssl* lib-dynload/_hashlib* lib-dynload/_sqlite3*
  # A second copy of liblldb.dll, under a name that Windows never looks for.
  rm -f site-packages/lldb/native/_lldb.*.so
)
# Only widl reads these.
find "$folder/include" -name '*.idl' -delete
# A copy of GCC's own header, under the GPL. Clang has its own and never reads it.
rm "$folder/include/stdarg.h"
# The license of Python mentions the GPL, but says that Python isn't under it.
if grep -rlI --exclude-dir=python 'GNU General Public License' "$folder"; then
  echo "These files are under the GPL, which must not come with the app" >&2
  exit 1
fi
