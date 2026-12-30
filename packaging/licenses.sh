#!/usr/bin/env bash
# Writes the page behind Help > Licenses:
#   packaging/licenses.sh x86_64-pc-windows-msvc licenses.html [toolchain safe-box]
# It needs cargo-about. With the folders of the included compiler and of the safe
# box, those are listed too, and CMake and Ninja if they are beside the page.
set -euo pipefail

target=$1
page=$2
toolchain=${3:-}
safe_box=${4:-}
root=$(cd "$(dirname "$0")/.." && pwd)
build_tools=$(dirname "$page")/build-tools
work=$(mktemp -d)

parts=(--manifest-path "$root/crates/app/Cargo.toml")
# The safe box is a program of its own, with parts of its own.
if [ -n "$safe_box" ]; then parts=(--manifest-path "$root/Cargo.toml" --workspace); fi
cargo about generate --locked --fail --target "$target" \
  "${parts[@]}" --config "$root/packaging/about.toml" \
  "$root/packaging/licenses.hbs" > "$work/parts.html"

add() { # title, license, file
  echo "<details><summary>$1 <span>· $2</span></summary>"
  echo "<pre>$(sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g' "$3")</pre></details>"
}
assets=$root/crates/app/assets
{
  if [ -d "$toolchain/licenses" ]; then
    # The one for the Mac, see `scripts/mac-toolchain.py`.
    echo "<h2>The compiler</h2>"
    add "Clang, LLD, LLDB, clangd and libc++" "Apache License 2.0 with LLVM Exceptions" "$toolchain/licenses/llvm.txt"
    add "Headers of macOS, as Apple publishes them" "Apple Public Source License 2.0" "$toolchain/licenses/apple.txt"
    add "Headers of OpenGL, by Mesa and Khronos" "MIT License" "$toolchain/licenses/opengl.txt"
    add "Header of GLU, by SGI" "SGI Free Software License B 2.0" "$toolchain/licenses/glu.txt"
    add "zlib" "zlib License" "$toolchain/licenses/zlib.txt"
    add "Zstandard" "BSD License" "$toolchain/licenses/zstd.txt"
    add "FreeGLUT" "MIT License" "$toolchain/arm64/libraries/freeglut-license.txt"
    add "GLFW" "zlib License" "$toolchain/arm64/libraries/glfw-license.txt"
    add "Dear ImGui" "MIT License" "$toolchain/arm64/libraries/imgui-license.txt"
    add "miniaudio" "MIT No Attribution" "$toolchain/arm64/libraries/miniaudio-license.txt"
    add "raylib" "zlib License" "$toolchain/arm64/libraries/raylib-license.txt"
    add "SDL" "zlib License" "$toolchain/arm64/libraries/sdl3-license.txt"
  elif [ -n "$toolchain" ]; then
    echo "<h2>The compiler</h2>"
    add "Clang, LLD, LLDB, clangd and libc++" "Apache License 2.0 with LLVM Exceptions" "$toolchain/LICENSE.TXT"
    add "MinGW-w64" "Several free licenses" "$root/packaging/windows/mingw-w64-license.txt"
    add "Python, which LLDB uses" "Python Software Foundation License" "$toolchain/python/lib/python3.14/LICENSE.txt"
  fi
  if [ -n "$safe_box" ]; then
    echo "<h2>The safe box</h2>"
    add "Clang and LLD for WebAssembly" "Apache License 2.0 with LLVM Exceptions, and others" "$safe_box/licenses/clang.md"
    add "The C and C++ libraries for WebAssembly" "Apache License 2.0" "$safe_box/licenses/libraries.txt"
    add "C23_compat" "MIT No Attribution" "$safe_box/licenses/c23.txt"
  fi
  if [ -d "$build_tools" ]; then
    echo "<h2>Build tools</h2>"
    add "CMake" "BSD 3-Clause License" "$(echo "$build_tools"/cmake-*/LICENSE.rst)"
    add "Ninja" "Apache License 2.0" "$(echo "$build_tools"/ninja-*/LICENSE)"
  fi
  echo "<h2>Libraries for your programs</h2>"
  add "plot, picture, sound and stats" "MIT" "$root/libraries/clover/LICENSE"
  add "Logos of libraries" "Several free licenses" "$root/crates/libraries/catalog/LOGOS.md"
  echo "<h2>Fonts and icons</h2>"
  add "Inter" "SIL Open Font License" "$assets/fonts/Inter-OFL.txt"
  add "JetBrains Mono" "SIL Open Font License" "$assets/fonts/JetBrainsMono-OFL.txt"
  add "Fira Code" "SIL Open Font License" "$assets/fonts/FiraCode-OFL.txt"
  add "Cascadia Code" "SIL Open Font License" "$assets/fonts/CascadiaCode-OFL.txt"
  add "Maple Mono" "SIL Open Font License" "$assets/fonts/MapleMono-OFL.txt"
  add "Victor Mono" "SIL Open Font License" "$assets/fonts/VictorMono-OFL.txt"
  add "Geist Mono" "SIL Open Font License" "$assets/fonts/GeistMono-OFL.txt"
  add "IBM Plex Mono" "SIL Open Font License" "$assets/fonts/IBMPlexMono-OFL.txt"
  add "Source Code Pro" "SIL Open Font License" "$assets/fonts/SourceCodePro-OFL.txt"
  add "Atkinson Hyperlegible Mono" "SIL Open Font License" "$assets/fonts/AtkinsonHyperlegibleMono-OFL.txt"
  add "KaTeX fonts, for formulas" "SIL Open Font License" "$assets/fonts/KaTeX-OFL.txt"
  add "Foxit fonts, for PDF files that lack their own" "BSD License" "$root/packaging/foxit-fonts-license.txt"
  add "English dictionaries, for spelling" "MIT and BSD Licenses" "$root/crates/comments/data/en.license.txt"
  add "French dictionary, for spelling" "Mozilla Public License 2.0" "$root/crates/comments/data/fr.license.txt"
  add "Lucide" "ISC License" "$assets/icons/LICENSE"
} > "$work/more.html"
awk -v more="$work/more.html" '/<!-- more -->/ { while ((getline line < more) > 0) print line; next } { print }' "$work/parts.html" > "$page"
