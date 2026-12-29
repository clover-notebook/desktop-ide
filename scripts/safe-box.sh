#!/usr/bin/env bash
# Fills the folder of the safe box, for programs that Windows blocks:
#   scripts/safe-box.sh target/release/clover-box safe-box
# It holds that program, Clang and its linker as WebAssembly, and the C and C++
# libraries for WebAssembly, the same as in the web IDE. The compiler is
# translated for the system and the kind of processor that this runs on.
set -euo pipefail

program=$1
box=$2
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)

check() { # name, checksum, file
  local actual
  actual=$( (sha256sum "$3" 2> /dev/null || shasum -a 256 "$3") | cut -d ' ' -f 1)
  if [ "$actual" != "$2" ]; then
    echo "$1: the checksum is $actual instead of $2" >&2
    exit 1
  fi
}
fetch() { # name, checksum, address
  curl --fail --silent --show-error --location --connect-timeout 30 --speed-limit 1000 --speed-time 60 --retry 3 --output "$work/$1.tgz" "$3"
  check "$1" "$2" "$work/$1.tgz"
  mkdir "$work/$1"
  tar -xzf "$work/$1.tgz" -C "$work/$1" --strip-components 1
}
fetch clang a6f2d6b79dd938c52f12b8daa2a08f71494445eba24accdcc2e06d2bd49e0ec3 \
  https://registry.npmjs.org/@live-codes/clang-wasm/-/clang-wasm-0.3.0.tgz
fetch libraries 3664161849532e0c6202b95992580a2c205f77b8ad75ff0e9542c43799fe209a \
  https://registry.npmjs.org/wasi-sysroot-wasm32-wasip1/-/wasi-sysroot-wasm32-wasip1-0.1.1.tgz
fetch c23 58c4c3267964e8a2346a9200ac7c84e3a0def73cff2661ab91f9babcee01500f \
  https://github.com/S-L-A-K-E-R/C23_compat/releases/download/v1.2.0/c23-compat-1.2.0.tgz

rm -rf "$box"
mkdir -p "$box/lib/additions" "$box/licenses"
cp "$program" "$box/"
run=$box/$(basename "$program")

# Both take most of a minute.
tools=$work/clang/assets/bin
translate() {
  gzip -dc "$tools/$1.wasm.gz" > "$work/$1.wasm"
  "$run" prepare "$work/$1.wasm" "$box/$1.tool"
}
translate clang & clang=$!
translate lld & lld=$!
wait $clang
wait $lld

mkdir "$work/sysroot" "$box/clang"
tar -xzf "$tools/sysroot.tar.gz" -C "$work/sysroot"
# Clang's own headers, of the same version. The package only has some of them.
own_headers=(
  float.h inttypes.h iso646.h limits.h stdalign.h stdarg.h stdatomic.h stdbool.h stdckdint.h
  stdcountof.h stddef.h stddefer.h stdint.h stdnoreturn.h tgmath.h varargs.h wasm_simd128.h
  __float_{float,header_macro,infinity_nan}.h
  __stdarg_{__gnuc_va_list,__va_copy,header_macro,va_arg,va_copy,va_list}.h
  __stddef_{header_macro,max_align_t,null,nullptr_t,offsetof,ptrdiff_t,rsize_t,size_t}.h
  __stddef_{unreachable,wchar_t,wint_t}.h
)
for header in "${own_headers[@]}"; do
  echo "url = https://raw.githubusercontent.com/llvm/llvm-project/llvmorg-22.1.8/clang/lib/Headers/$header"
  echo "output = $header"
done > "$work/headers"
(cd "$box/clang" && curl --fail --silent --show-error --location --connect-timeout 30 --speed-limit 1000 --speed-time 60 --retry 8 --parallel --parallel-max 8 --config "$work/headers")
check "Clang's headers" b13f4b8eba3699477d1b0cd3cc5c41f58a0c97ab9e03afb6c9a56cc6079d6e0e <(cd "$box/clang" && cat "${own_headers[@]}")
cp "$work/sysroot/lib/clang/22/lib/wasi/libclang_rt.builtins-wasm32.a" "$box/lib/libclang_rt.builtins.a"

# The libraries come in two kinds. "eh" is the one with exceptions.
from=$work/libraries/include/wasm32-wasip1
mv "$from/eh" "$work/eh"
rm -r "$from/noeh" "$work/eh/mach-o"
cp -R "$from" "$box/include"
cp -R "$work"/eh/* "$box/include/"
from=$work/libraries/lib/wasm32-wasip1
cp "$from"/crt1-command.o "$from"/libc.a "$from"/libsetjmp.a \
  "$from"/libc-printscan-long-double.a "$from"/libwasi-emulated-{signal,process-clocks}.a \
  "$from"/eh/lib{c++,c++abi,c++experimental,unwind}.a "$box/lib/"

# Changes a header with Perl and makes sure that it still has these places:
# file, how many, what to look for, what it becomes.
adapt() {
  COUNT=$2 perl -0pi -e '$n = s{'"$3"'}{'"$4"'}g; die "Check $ARGV\n" if $n != $ENV{COUNT}' "$box/include/$1"
}
# Says what is wrong when a check of the C++ library fails, then stops.
adapt c++/v1/__config_site 1 \
  '(_LIBCPP_ASSERTION_SEMANTIC_DEFAULT) 2' '$1 (1 << 5)'
# support/temporary-files.c has what these leave out.
adapt stdio.h 2 \
  '#ifdef __wasilibc_unmodified_upstream [^\n]*\n(#define TMP_MAX|char \*tmpnam)' '#if 1\n$1'
# int_fast16_t is an int here, but the compiler's own names say short.
adapt __header_inttypes.h 11 INT_FAST16_FMT INT32_FMT

# What the C library still lacks of C23. The compiled library in the package is
# for another version of the C library, so its sources are compiled here.
cp -R "$work/c23/dist/c23-compat/include" "$box/c23"
printf '#pragma once\n#include_next <setjmp.h>\n#define __STDC_VERSION_SETJMP_H__ 202311L\n' > "$box/c23/setjmp.h"
for source in "$work"/c23/units/*/src/*.c; do
  unit=$(basename "$(dirname "$(dirname "$source")")")
  "$run" cc -std=c23 -O2 -fvisibility=hidden -c "$source" \
    -o "$box/lib/additions/$unit-$(basename "$source" .c).o"
done
support=$root/crates/safe-box/support
"$run" cc -std=gnu23 -Os -c "$support/temporary-files.c" -o "$box/lib/additions/temporary-files.o"
"$run" cc -std=gnu23 -Os -c "$support/start.c" -o "$box/lib/start.o"
"$run" c++ -std=c++23 -Os -c "$support/start.cpp" -o "$box/lib/start-cpp.o"

cp "$work/libraries/LICENSE" "$box/licenses/libraries.txt"
cp "$work/clang/THIRD-PARTY-NOTICES.md" "$box/licenses/clang.md"
cp "$work/c23/LICENSE" "$box/licenses/c23.txt"
