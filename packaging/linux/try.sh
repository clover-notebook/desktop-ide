#!/usr/bin/env bash
# Installs a package like a person would, runs a program in the app, and removes it
# again. It is for a fresh system without anything installed, such as a container:
#   packaging/linux/try.sh clover-notebook-0.1.0-linux-x64.deb pictures
# It also takes the .rpm for Fedora and the .tar.xz archive.
set -euo pipefail

package=$(realpath "$1")
mkdir -p "$2"
pictures=$(realpath "$2")
here=$(cd "$(dirname "$0")" && pwd)
export DEBIAN_FRONTEND=noninteractive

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
absent() { [ ! -e "$1" ]; }

if command -v apt-get > /dev/null; then apt-get update -qq; fi
case $package in
  *.deb)
    # Before anything else, so that a dependency that the package forgot is noticed.
    apt-get install -y -qq "$package" > "$pictures/install.log"
    program=/usr/bin/clover-notebook
    in_terminal=/usr/bin/clover
    installed=/usr/lib/clover-notebook
    entry=/usr/share/applications/clover-notebook.desktop
    remove() { apt-get remove -y -qq clover-notebook > /dev/null; }
    ;;
  *.rpm)
    dnf install -y -q "$package" > "$pictures/install.log"
    program=/usr/bin/clover-notebook
    in_terminal=/usr/bin/clover
    installed=/usr/lib/clover-notebook
    entry=/usr/share/applications/clover-notebook.desktop
    remove() { dnf remove -y -q clover-notebook > /dev/null; }
    ;;
  *)
    apt-get install -y -qq xz-utils desktop-file-utils libfontconfig1 libxkbcommon-x11-0 libasound2 mesa-vulkan-drivers > "$pictures/install.log"
    unpacked=$(mktemp -d)
    tar -xf "$package" -C "$unpacked"
    "$unpacked"/*/install.sh >> "$pictures/install.log"
    program=$HOME/.local/bin/clover-notebook
    in_terminal=$HOME/.local/bin/clover
    installed=$HOME/.local/lib/clover-notebook
    entry=$HOME/.local/share/applications/clover-notebook.desktop
    remove() { "$unpacked"/*/install.sh --remove; }
    ;;
esac
ok "the program is there" test -x "$program"
ok "the licenses are there" test -f "$installed/licenses.html"
ok "every library is found" sh -c "! ldd '$installed/clover-notebook' | grep 'not found'"

for tool in clang clang++ clangd lldb git; do ok "it has $tool" command -v "$tool"; done
if command -v apt-get > /dev/null; then
  apt-get install -y -qq xvfb xdotool imagemagick desktop-file-utils libglib2.0-bin > /dev/null
else
  dnf install -y -q xorg-x11-server-Xvfb xdotool ImageMagick desktop-file-utils glib2 findutils procps-ng > /dev/null
fi
ok "the menu entry is right" desktop-file-validate "$entry"

# A project with C++ and C, in a folder with a space and an accent.
project="$(mktemp -d)/Clover été"
mkdir "$project"
cp "$here"/../example/* "$project/"
# Without the window, from another folder.
"$in_terminal" run "$project/main.cpp" > "$pictures/terminal.log" 2>&1 || true
ok "a terminal builds and runs it" test "$(cat result.txt)" = 55
rm result.txt

export DISPLAY=:7
Xvfb :7 -screen 0 1440x900x24 -noreset > /dev/null 2>&1 &
ok "there is a screen" wait_until 20 sh -c 'xdotool getdisplaygeometry > /dev/null 2>&1'
picture() { import -window root "$pictures/$1.png"; }

"$program" "$project/main.cpp" > "$pictures/app.log" 2>&1 &
app=$!
window() { xdotool search --onlyvisible --name "Clover Notebook" > /dev/null 2>&1; }
ok "the window opens" wait_until 60 window
sleep 5
picture 1-open
# Ctrl F5, by the number of the key: from its name, xdotool also presses Alt on new
# systems.
xdotool key ctrl+71
sleep 3
picture 2-trust
xdotool key Return
ran() { [ -n "$(find "$project" -name result.txt)" ]; }
ran=0
wait_until 90 ran || ran=1
sleep 3
picture 3-ran
ok "the program was built and ran" test "$ran" = 0
ok "the result is right" test "$(cat "$(find "$project" -name result.txt)")" = 55
ok "the app is still open" kill -0 "$app"
# In the terminal, Ctrl Q belongs to the shell.
xdotool mousemove 800 300 click 1 key ctrl+q
closed() { ! kill -0 "$app" 2> /dev/null; }
ok "the app closes" wait_until 20 closed

# The way a browser opens a link to code. The app asks where the code should be.
gio open 'clover-notebook://open#name=clicked.c&code=aW50IG1haW4odm9pZCkgeyByZXR1cm4gMDsgfQo'
ok "a link opens the window" wait_until 60 window
sleep 5
picture 4-link
# Without a desktop, nothing gives the keys to the new window.
xdotool search --onlyvisible --name "Clover Notebook" windowfocus
sleep 1
xdotool key Return
clicked="$HOME/Clover Notebook/clicked/clicked.c"
ok "the code of a link is there" wait_until 20 test -f "$clicked"
sleep 2
picture 5-link-opened
# Debian comes without pkill.
kill "$(grep -lx clover-notebook /proc/[0-9]*/comm 2> /dev/null | cut -d / -f 3)"

remove
ok "nothing is left of the app" absent "$installed"
ok "its command is gone" absent "$program"
ok "the command for terminals is gone" absent "$in_terminal"
ok "the settings of the person stay" test -d "$HOME/.config/clover-notebook"
ok "the project stays" test -f "$project/main.cpp"
