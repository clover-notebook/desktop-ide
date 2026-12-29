#!/usr/bin/env bash
# Installs the app from its disk image like a person would, runs a program in it, and
# removes it again:
#   packaging/macos/try.sh clover-notebook-0.1.0-macos.dmg pictures
set -euo pipefail

image=$1
mkdir -p "$2"
pictures=$(cd "$2" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
app="/Applications/Clover Notebook.app"

ok() { # words, command
  if "${@:2}"; then echo "ok: $1"; else echo "NOT ok: $1" >&2; exit 1; fi
}
wait_until() { # seconds, command
  for _ in $(seq $(($1 * 2))); do
    if "${@:2}"; then return 0; fi
    sleep 0.5
  done
  return 1
}
picture() { screencapture -x "$pictures/$1.png" || true; }
press() { osascript -e "tell application \"System Events\" to $1"; }

disk=$(mktemp -d)
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$disk" "$image"
ok "the image has a link to Applications" test -L "$disk/Applications"
cp -R "$disk/Clover Notebook.app" /Applications/
hdiutil detach -quiet "$disk"
ok "the app is complete" codesign --verify --strict "$app"
ok "the licenses are there" test -f "$app/Contents/Resources/licenses.html"
tools="$app/Contents/Resources/toolchain/$(uname -m)/bin"
archs() { [ "$("$tools/llvm-lipo" -archs "$app/Contents/MacOS/clover-notebook" | tr ' ' '\n' | sort | xargs)" = "arm64 x86_64" ]; }
ok "it is for both kinds of processors" archs
for tool in clang clangd lldb-dap; do ok "it has $tool" "$tools/$tool" --version; done

# A project with C++ and C, in a folder with a space and an accent.
project="$(mktemp -d)/Clover été"
mkdir "$project"
cp "$here"/../example/* "$project/"

# The way Finder opens a file with it.
open -a "$app" "$project/main.cpp"
running() { pgrep -x clover-notebook > /dev/null; }
closed() { ! running; }
ok "the app starts" wait_until 30 running
# macOS looks through the whole app before its first start. The helper for the code runs
# once the window is there and a compiler was found.
helped() { pgrep -x clangd > /dev/null; }
ok "it finds its compiler" wait_until 120 helped
sleep 5
picture 1-open
press 'key code 96 using control down' # Ctrl F5
sleep 3
picture 2-trust
press 'key code 36' # Enter
ran() { [ -n "$(find "$project" -name result.txt)" ]; }
ran=0
wait_until 90 ran || ran=1
sleep 3
picture 3-ran
report() {
  echo "What the app did:"
  ps -axo pid,etime,command | grep -i "[c]lover" | cut -c 1-250
  find "$project" "$HOME/Library/Application Support/Clover Notebook" "$HOME/Library/Caches/Clover Notebook" -type f | head -60
  cat "$HOME/Library/Application Support/Clover Notebook/"*.json | head -c 4000
  (cd "$project" && "$tools/clang" -v -c square.c -o square.o && "$tools/clang++" -v -std=c++20 main.cpp square.o -o by-hand && ./by-hand && rm result.txt) 2>&1 | tail -30
  sample clover-notebook 1 2> /dev/null | head -60
}
if [ "$ran" != 0 ]; then report || true; fi
ok "the program was built and ran" test "$ran" = 0
ok "the result is right" test "$(cat "$(find "$project" -name result.txt)")" = 55
ok "the app is still open" running
asks_for_tools() { pgrep -f "Install Command Line Developer Tools" > /dev/null; }
ok "nothing asked to install Apple's tools" eval '! asks_for_tools'
press 'keystroke "q" using command down'
ok "the app closes" wait_until 20 closed

# The way a browser opens a link to code. The app asks where the code should be.
open 'clover-notebook://open#name=clicked.c&code=aW50IG1haW4odm9pZCkgeyByZXR1cm4gMDsgfQo'
ok "a link starts the app" wait_until 30 running
sleep 10
picture 4-link
press 'key code 36' # Enter
ok "the code of a link is there" wait_until 20 test -f "$HOME/Clover Notebook/clicked/clicked.c"
picture 5-link-opened
press 'keystroke "q" using command down'
ok "the app closes again" wait_until 20 closed

rm -rf "$app"
ok "the settings of the person stay" test -d "$HOME/Library/Application Support/Clover Notebook"
ok "the project stays" test -f "$project/main.cpp"
