#!/usr/bin/env bash
# Makes the packages for Linux from a folder with the program and its licenses:
#   packaging/linux/package.sh contents 0.1.0 packages
# One is for Debian, Ubuntu and what is built on them. The archive is for all others.
set -euo pipefail

contents=$1
version=$2
packages=$3
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
mkdir -p "$packages"

root=$work/deb
app=$root/usr/lib/clover-notebook
install -D -m 755 "$contents/clover-notebook" "$app/clover-notebook"
install -m 644 "$contents/licenses.html" "$app/licenses.html"
install -D -m 644 "$contents/LICENSE.txt" "$root/usr/share/doc/clover-notebook/copyright"
install -D -m 644 "$here/clover-notebook.desktop" "$root/usr/share/applications/clover-notebook.desktop"
install -D -m 644 "$here/clover-notebook.svg" "$root/usr/share/icons/hicolor/scalable/apps/clover-notebook.svg"
mkdir -p "$root/usr/bin" "$root/DEBIAN"
ln -s ../lib/clover-notebook/clover-notebook "$root/usr/bin/clover-notebook"
# The newest function of the C library that the program uses decides how old a
# system can be.
libc=$(objdump -T "$contents/clover-notebook" | grep -o 'GLIBC_[0-9.]*' | cut -d _ -f 2 | sort -uV | tail -1)
cat > "$root/DEBIAN/control" <<END
Package: clover-notebook
Version: $version
Architecture: amd64
Maintainer: Clover Notebook <noreply@clover-notebook.net>
Homepage: https://clover-notebook.net
Section: devel
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f 1)
Depends: libc6 (>= $libc), libgcc-s1, libfontconfig1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libasound2t64 | libasound2, clang | g++
Recommends: clangd, git, lldb, libx11-dev, libxrandr-dev, libxinerama-dev, libxcursor-dev, libxi-dev, libgl-dev, mesa-vulkan-drivers | vulkan-icd, libvulkan1, xdg-desktop-portal
Description: IDE for C and C++
 Write, build and run C and C++ programs. It finds the files that belong to a
 program by itself, explains the mistakes that the compiler finds, and has a
 terminal, search and themes. The compiler is installed with it.
END
dpkg-deb --build --root-owner-group -Zxz "$root" "$packages/clover-notebook-$version-linux-x64.deb" > /dev/null

name=clover-notebook-$version-linux-x64
mkdir "$work/$name"
cp "$contents"/* "$here"/{install.sh,clover-notebook.desktop,clover-notebook.svg} "$work/$name/"
tar --owner=0 --group=0 -C "$work" -cJf "$packages/$name.tar.xz" "$name"
