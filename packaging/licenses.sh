#!/usr/bin/env bash
# Writes the page behind Help > Licenses:
#   packaging/licenses.sh x86_64-pc-windows-msvc licenses.html [toolchain]
# It needs cargo-about. With the folder of the included compiler, that is listed too.
set -euo pipefail

target=$1
page=$2
toolchain=${3:-}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)

cargo about generate --locked --fail --target "$target" \
  --manifest-path "$root/crates/app/Cargo.toml" --config "$root/packaging/about.toml" \
  "$root/packaging/licenses.hbs" > "$work/parts.html"

add() { # title, license, file
  echo "<details><summary>$1 <span>· $2</span></summary>"
  echo "<pre>$(sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g' "$3")</pre></details>"
}
assets=$root/crates/app/assets
{
  if [ -n "$toolchain" ]; then
    echo "<h2>The compiler</h2>"
    add "Clang, LLD, clangd and libc++" "Apache License 2.0 with LLVM Exceptions" "$toolchain/LICENSE.TXT"
    add "MinGW-w64" "Several free licenses" "$root/packaging/windows/mingw-w64-license.txt"
  fi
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
  add "Lucide" "ISC License" "$assets/icons/LICENSE"
} > "$work/more.html"
awk -v more="$work/more.html" '/<!-- more -->/ { while ((getline line < more) > 0) print line; next } { print }' "$work/parts.html" > "$page"
