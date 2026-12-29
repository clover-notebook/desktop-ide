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
# `open` gives it to the app, which would then look in another place for its compiler.
unset CLOVER_TOOLCHAIN

ok() { # words, command
  if "${@:2}"; then echo "ok: $1"; else echo "NOT ok: $1" >&2; report || true; exit 1; fi
}
# Nobody can look at the screen of this Mac, so this says what the app was doing.
report() {
  local data="$HOME/Library/Application Support/Clover Notebook"
  picture failed
  echo "== What asked for Apple's tools"
  # macOS writes down which program asked and who started that one.
  log show --last 5m --style compact 2> /dev/null | grep "installation request from" | cut -c 1-300 > asked.txt || true
  cat asked.txt
  sed -n 's/.*parent PID \([0-9]*\).*/\1/p' asked.txt | while read -r parent; do
    echo "== Started around $parent"
    sort -un "$starts" | awk -v parent="$parent" '$1 > parent - 40 && $1 < parent + 20' | cut -c 1-300
  done
  echo "== What runs"
  ps -axo pid,ppid,etime,stat,command | grep -i "[c]lover\|[C]oreServicesUIAgent\|[S]ecurityAgent" | cut -c 1-250
  echo "== Its files"
  find "${project:-/nothing}" "$data" "$HOME/Library/Caches/Clover Notebook" -type f -not -name "*.idx" 2> /dev/null | head -60
  head -c 2000 "$data"/*.json 2> /dev/null
  echo "== Where it stands"
  sample clover-notebook 1 -file /dev/stdout 2> /dev/null | head -90
  echo "== Crashes"
  for crash in "$HOME"/Library/Logs/DiagnosticReports/clover*; do [ -f "$crash" ] && head -c 6000 "$crash"; done
  echo "== Started from a terminal"
  pkill -x clover-notebook
  sleep 2
  "$app/Contents/MacOS/clover-notebook" "${project:-}/main.cpp" > "$pictures/said.txt" 2>&1 &
  sleep 15
  head -50 "$pictures/said.txt"
  ps -axo pid,ppid,etime,stat,command | grep -i "[c]lover" | cut -c 1-250
  echo "== The program built by hand"
  (cd "$project" && "$tools/clang" -c square.c -o square.o && "$tools/clang++" -std=c++20 main.cpp square.o -o by-hand && ./by-hand) 2>&1 | tail -20
  pkill -x clover-notebook
}
# On a Mac without Apple's tools, many programs in /usr/bin only open a window that offers
# to install them. People must never see it.
asks_for_tools() { sleep 1; pgrep -f "Install Command Line Developer Tools" > /dev/null; }
quiet() { ok "nothing asked for Apple's tools $1" eval '! asks_for_tools'; }
wait_until() { # seconds, command
  for _ in $(seq $(($1 * 2))); do
    if "${@:2}"; then return 0; fi
    sleep 0.5
  done
  return 1
}
picture() { screencapture -x "$pictures/$1.png" || true; }
press() { osascript -e "tell application \"System Events\" to $1"; }

# Everything that runs, to find out later who asked.
starts=$(mktemp)
while true; do ps -axo pid,ppid,command >> "$starts" || true; done &
watcher=$!
trap 'kill "$watcher"' EXIT
quiet "before the installation"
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

for tool in cmake ninja; do ok "it has $tool" "$app"/Contents/Resources/build-tools/"$tool"-*/bin/"$tool" --version; done
quiet "when its tools start"

# A project with C++ and C, in a folder with a space and an accent.
project="$(mktemp -d)/Clover été"
mkdir "$project"
cp "$here"/../example/* "$project/"
# Without the window, through a link and from another folder, as someone would set it up.
ln -s "$app/Contents/MacOS/clover" "$disk.clover"
"$disk.clover" run "$project/main.cpp" > "$pictures/terminal.log" 2>&1 || cat "$pictures/terminal.log"
ok "a terminal builds and runs it" test "$(cat result.txt)" = 55
rm result.txt
quiet "when a terminal builds"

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
quiet "when the app starts"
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
ok "the program was built and ran" test "$ran" = 0
ok "the result is right" test "$(cat "$(find "$project" -name result.txt)")" = 55
ok "the app is still open" running
quiet "when it builds a program"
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
