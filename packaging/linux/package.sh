#!/usr/bin/env bash
# Makes the packages for Linux from a folder with the program and its licenses:
#   packaging/linux/package.sh contents 0.1.0 packages
# One is for Debian, Ubuntu and what is built on them, one for Fedora and openSUSE, and
# the archive is for all others. With each, the system installs the compiler, the
# debugger and what libraries with windows need, so that everything works at once.
set -euo pipefail

contents=$1
version=$2
mkdir -p "$3"
packages=$(cd "$3" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)

root=$work/deb
app=$root/usr/lib/clover-notebook
install -D -m 755 "$contents/clover-notebook" "$app/clover-notebook"
install -m 755 "$contents/clover" "$app/clover"
install -m 644 "$contents/licenses.html" "$app/licenses.html"
install -D -m 644 "$contents/LICENSE.txt" "$root/usr/share/doc/clover-notebook/copyright"
install -D -m 644 "$here/clover-notebook.desktop" "$root/usr/share/applications/clover-notebook.desktop"
install -D -m 644 "$here/clover-notebook.svg" "$root/usr/share/icons/hicolor/scalable/apps/clover-notebook.svg"
mkdir -p "$root/usr/bin" "$root/DEBIAN"
ln -s ../lib/clover-notebook/clover-notebook "$root/usr/bin/clover-notebook"
ln -s ../lib/clover-notebook/clover "$root/usr/bin/clover"
# The newest function of the C library that the program uses decides how old a
# system can be.
libc=$(objdump -T "$contents/clover-notebook" "$contents/clover" | grep -o 'GLIBC_[0-9.]*' | cut -d _ -f 2 | sort -uV | tail -1)
cat > "$root/DEBIAN/control" <<END
Package: clover-notebook
Version: $version
Architecture: amd64
Maintainer: Clover Notebook <noreply@clover-notebook.net>
Homepage: https://clover-notebook.net
Section: devel
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f 1)
Depends: libc6 (>= $libc), libgcc-s1, libfontconfig1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libasound2t64 | libasound2, clang, clangd, lldb, git, libx11-dev, libxext-dev, libxrandr-dev, libxinerama-dev, libxcursor-dev, libxi-dev, libxfixes-dev, libgl-dev, libasound2-dev
Recommends: cmake, make, ninja-build, llvm, mesa-vulkan-drivers | vulkan-icd, libvulkan1, xdg-desktop-portal
Description: IDE for C and C++
 Write, build and run C and C++ programs. It finds the files that belong to a
 program by itself, explains the mistakes that the compiler finds, and has a
 terminal, search and themes. The compiler is installed with it.
END
dpkg-deb --build --root-owner-group -Zxz "$root" "$packages/clover-notebook-$version-linux-x64.deb" > /dev/null

# `pkgconfig(…)` and paths have the same names on Fedora and openSUSE, unlike packages.
cat > "$work/clover-notebook.spec" <<END
Name: clover-notebook
Version: $version
Release: 1
Summary: IDE for C and C++
License: MIT
URL: https://clover-notebook.net
# What rpm finds in the program itself is added to these.
Requires: fontconfig, clang, lldb, git, /usr/bin/clangd
Requires: pkgconfig(x11), pkgconfig(xext), pkgconfig(xrandr), pkgconfig(xinerama), pkgconfig(xcursor), pkgconfig(xi), pkgconfig(xfixes), pkgconfig(gl), pkgconfig(alsa)
Recommends: cmake, make, llvm, mesa-vulkan-drivers, vulkan-loader, xdg-desktop-portal
%global _build_id_links none
%global _binary_payload w19.zstdio
%global __strip /bin/true
%description
Write, build and run C and C++ programs. It finds the files that belong to a program by
itself, explains the mistakes that the compiler finds, and has a terminal, search and
themes. The compiler is installed with it.
%install
cp -a "$root/usr" %{buildroot}/
%files
/usr/bin/clover
/usr/bin/clover-notebook
/usr/lib/clover-notebook
/usr/share/applications/clover-notebook.desktop
/usr/share/icons/hicolor/scalable/apps/clover-notebook.svg
%license /usr/share/doc/clover-notebook/copyright
END
rpmbuild -bb --quiet --target x86_64 --define "_topdir $work/rpm" --define "_rpmdir $packages" \
  --define "_rpmfilename clover-notebook-%{version}-linux-x64.rpm" "$work/clover-notebook.spec"

name=clover-notebook-$version-linux-x64
mkdir "$work/$name"
cp "$contents"/* "$here"/{install.sh,clover-notebook.desktop,clover-notebook.svg} "$work/$name/"
tar --owner=0 --group=0 -C "$work" -cJf "$packages/$name.tar.xz" "$name"
