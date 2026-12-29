#!/usr/bin/env bash
# Builds LLDB for the compiler that the app includes on a Mac, for one kind of processor:
#   scripts/mac-lldb.sh lldb arm64
# Nobody publishes it without Python and with its helper `debugserver`, which everywhere
# else comes from Xcode. It needs a Mac with Xcode, CMake and Ninja, and about 20 minutes.
set -euo pipefail

version=23.1.7
source_checksum=dad1251bcc0b96000c6dc68097b571b7de9794cb77c30c0adbd35d297de6923c
packages=https://conda.anaconda.org/conda-forge
folder=$1
processor=$2
# The libraries of LLVM that `mac-toolchain.py` takes, and the files to build with them.
case $processor in
  arm64)
    parts=(
      osx-arm64/llvmdev-23.1.7-hdfa3884_0 c1f3ec53b112053cee77500fea39b4db09495cdcdebe0ed3f5a415f8f4429c16
      osx-arm64/clangdev-23.1.7-default_h2afcb06_0 30544e9d2720730ef9ebc59f21d35896a3bfaff26f6d5b90c9f92fbcdf2bdf64
      osx-arm64/libllvm23-23.1.7-hf2e99a3_0 536cfc9c3a2150feefdf673d8218461ef33cd319d044f3e10cfecd2198617f7b
      osx-arm64/libclang-cpp23.1-23.1.7-default_h4132f09_0 ca58da80f64e40fb19161fdc4842366f147a0e355ac6a227f6bd60df77a07a59
      osx-arm64/clang-23-23.1.7-default_h920a4c1_0 6def3dc4606a4e545c8e71d1086b49185ceee08dd4f93daa8d8912e04baf4f9b
      osx-arm64/llvm-tools-23-23.1.7-hdfa3884_0 2f8beb1e1325fafbad8400fb76d0a09b1c4558899cb6a408b62d34788e36bbef
      osx-arm64/libcxx-23.1.7-hc645fd0_0 16f8f5fff8f2c67b46309dff79388bcb0967790dca51204cf4e862bad80e0964
      osx-arm64/zstd-1.6.0-hc9dc16f_0 b16003e36dbfc224fc06e0e789e70a8d17e97872d5b0f2dae9092d3a5394a875
      osx-arm64/libzlib-1.3.2-hd9a3630_4 0e4f1c06ab6a229b88e87ae0bb0359303cd6ee0d61e26bdeb93fd63e4c321d6e
    ) ;;
  x86_64)
    parts=(
      osx-64/llvmdev-23.1.7-h58952bc_0 67f5cdded6cf5704bcfd1ced27f6a0bc6eece78fc16d070b3c00faed70ddbf6e
      osx-64/clangdev-23.1.7-default_h17ce2c0_0 305f2f00a06b3be0e4bcc25c7c7006df0116201e49cbd6e305f076a22b554cef
      osx-64/libllvm23-23.1.7-h982e2a9_0 e6426a5b7fa5c3f1b1f4cd6ef25319a6d980b5fbc64440a8170c2f84a608abae
      osx-64/libclang-cpp23.1-23.1.7-default_h1cff6ea_0 41f7c7490a0b35583d245dd18691a8ca4c81faff8d03e7f4d38597688456a5d1
      osx-64/clang-23-23.1.7-default_h6e98e1d_0 179898b17c8d70154b82a7fa08767ed825e593c90ccfef3ef07bda13aeadde04
      osx-64/llvm-tools-23-23.1.7-h58952bc_0 48f6584d3a9090726fc4c6b8e3fbf53c6b86d7d9aa4bd565bc6965c0c22de137
      osx-64/libcxx-23.1.7-h88b51c2_0 6c6399d61bc61263ef82a345d2672e3a03745d94d2d5dea3e3a1df2e3baae772
      osx-64/zstd-1.6.0-h7710f1d_0 d56bf285212f994bd5a5dada92a97a417b4f8c5effdf0e4039c54ad6d57b6b06
      osx-64/libzlib-1.3.2-ha1762fc_4 6251fd09aed83011533d5ad3aa5ea3734a4f6bf930284129bc95c7963cb45e05
    ) ;;
  *)
    echo "The processor is arm64 or x86_64, not $processor" >&2
    exit 1
    ;;
esac

work=$(mktemp -d)
llvm=$work/llvm
mkdir -p "$llvm" "$work/source"
download() { # address, checksum, file
  curl --fail --silent --show-error --location --retry 5 --output "$3" "$1"
  echo "$2  $3" | shasum -a 256 -c - > /dev/null
}

for ((i = 0; i < ${#parts[@]}; i += 2)); do
  download "$packages/${parts[i]}.conda" "${parts[i + 1]}" "$work/part.zip"
  # Through a file, because tar stops at the end of the archive, a little before the end of
  # what zstd writes, and a pipe that closes early sometimes ends the script.
  unzip -p "$work/part.zip" 'pkg-*' | zstd -dcq > "$work/part.tar"
  tar -xf "$work/part.tar" -C "$llvm"
  rm "$work/part.zip" "$work/part.tar"
done
# conda names most programs with their version and has some elsewhere. CMake wants to see
# every file, also those that this build never uses.
grep -ho '_IMPORT_PREFIX}/[^" ;]*' "$llvm"/lib/cmake/llvm/LLVMExports-*.cmake "$llvm"/lib/cmake/clang/ClangTargets-*.cmake |
  sed 's/_IMPORT_PREFIX}//' | sort -u | while read -r file; do
  if [ -e "$llvm$file" ]; then continue; fi
  mkdir -p "$(dirname "$llvm$file")"
  if [ -e "$llvm$file-23" ]; then ln -s "$(basename "$file")-23" "$llvm$file"; else : > "$llvm$file"; fi
done
# LLVM only uses this library for programs of Windows, and the system has one too.
install_name_tool -change @rpath/libxml2.16.dylib /usr/lib/libxml2.2.dylib "$llvm/lib/libLLVM.23.1.dylib"
codesign --force --sign - "$llvm/lib/libLLVM.23.1.dylib"

download "https://github.com/llvm/llvm-project/releases/download/llvmorg-$version/llvm-project-$version.src.tar.xz" \
  "$source_checksum" "$work/source.tar.xz"
tar -xf "$work/source.tar.xz" -C "$work/source" --strip-components 1 \
  "llvm-project-$version.src/"{lldb,cmake,llvm/cmake,llvm/utils,third-party,libunwind/include}
# Without Apple's tools, `xcrun` only opens a window that offers to install them, and LLDB
# starts it whenever it reads what a program was made from. It works well without its answer.
(cd "$work/source" && patch -p1 --fuzz 0) << 'PATCH'
--- a/lldb/source/Host/macosx/objcxx/HostInfoMacOSX.mm
+++ b/lldb/source/Host/macosx/objcxx/HostInfoMacOSX.mm
@@ -428,6 +428,17 @@
 static llvm::Expected<std::string>
 xcrun(const std::string &sdk, llvm::ArrayRef<llvm::StringRef> arguments,
       llvm::StringRef developer_dir = "") {
+  static const bool has_tools = [] {
+    int status = -1, signo = -1;
+    std::string output;
+    lldb_private::Status error = Host::RunShellCommand(
+        "/usr/bin/xcode-select --print-path", FileSpec(), &status, &signo,
+        &output, nullptr, std::chrono::seconds(10), false);
+    return error.Success() && status == 0;
+  }();
+  if (!has_tools)
+    return "";
+
   Args args;
   if (!developer_dir.empty()) {
     args.AppendArgument("/usr/bin/env");
PATCH

system=$(xcrun --sdk macosx --show-sdk-path)
cmake -S "$work/source/lldb" -B "$work/build" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_OSX_ARCHITECTURES="$processor" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=12.0 \
  -DCMAKE_OSX_SYSROOT="$system" \
  -DCMAKE_PREFIX_PATH="$llvm" \
  -DLLVM_DIR="$llvm/lib/cmake/llvm" \
  -DClang_DIR="$llvm/lib/cmake/clang" \
  -DLLVM_LINK_LLVM_DYLIB=ON \
  -DCLANG_LINK_CLANG_DYLIB=ON \
  -DLLVM_INCLUDE_TESTS=OFF \
  -DLLDB_INCLUDE_TESTS=OFF \
  -DLLDB_BUILD_FRAMEWORK=OFF \
  -DLLDB_ENABLE_PYTHON=OFF \
  -DLLDB_ENABLE_LUA=OFF \
  -DLLDB_ENABLE_LIBEDIT=OFF \
  -DLLDB_ENABLE_CURSES=OFF \
  -DLLDB_ENABLE_LZMA=OFF \
  -DLLDB_ENABLE_LIBXML2=ON \
  -DLIBXML2_INCLUDE_DIR="$system/usr/include/libxml2" \
  -DLIBXML2_LIBRARY="$system/usr/lib/libxml2.tbd" \
  -DLLDB_ENABLE_ARM64E_DEBUGSERVER=OFF \
  -DLLDB_USE_SYSTEM_DEBUGSERVER=OFF
cmake --build "$work/build" --target lldb-dap debugserver liblldb lldb-argdumper

place=$folder/$processor
mkdir -p "$place/bin" "$place/lib"
for program in lldb-dap debugserver lldb-argdumper; do cp "$work/build/bin/$program" "$place/bin/"; done
cp -L "$work/build/lib/liblldb.23.1.dylib" "$place/lib/"
for file in "$place"/bin/* "$place"/lib/*; do
  strip -x "$file"
  # The folders of this build are of no use to anyone else.
  otool -l "$file" | awk '/LC_RPATH/ { found = 1 } found && $1 == "path" { print $2; found = 0 }' | while read -r old; do
    install_name_tool -delete_rpath "$old" "$file"
  done
  install_name_tool -add_rpath @loader_path/../lib "$file"
done
# macOS lets only programs with this right look into others.
for file in "$place"/lib/* "$place"/bin/{lldb-dap,lldb-argdumper}; do codesign --force --sign - "$file"; done
codesign --force --sign - \
  --entitlements "$work/source/lldb/tools/debugserver/resources/debugserver-macosx-entitlements.plist" "$place/bin/debugserver"
otool -L "$place"/bin/* "$place"/lib/*
# Its libraries come with the compiler, so here it uses those of the build.
DYLD_LIBRARY_PATH="$llvm/lib" "$place/bin/lldb-dap" --version
rm -rf "$work"
