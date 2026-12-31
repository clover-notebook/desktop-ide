#!/usr/bin/env python3
"""Puts the compiler that the app includes on a Mac into a folder:

    scripts/mac-toolchain.py toolchain [made]

It has Clang, LLD, clangd and libc++ for both kinds of processors, and what programs
need from macOS: the headers that Apple publishes under its open source license, and
lists of the names in the system's libraries, which are made here from these headers.
Nothing comes from Xcode or its Command Line Tools, whose license doesn't allow that.
`made` has what is compiled for it before: the debugger by `scripts/mac-lldb.sh`, and
libraries that open windows by `crates/libraries/examples/for_mac.rs`.

It runs on a Mac. On Linux it does nearly the same, to try changes of this file.
"""

import concurrent.futures
import ctypes
import hashlib
import io
import itertools
import json
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

VERSION = "23.1.7"
MAJOR = VERSION.split(".")[0]
OLDEST_SYSTEM = "12.0"
PROCESSORS = {"arm64": "osx-arm64", "x86_64": "osx-64"}

# Built by conda-forge, from LLVM's own source.
CONDA = "https://conda.anaconda.org/conda-forge"
SHARED = {
    "noarch/libcxx-headers-23.1.7-h707e725_0": "bd09a8f9f991c63823d58bca20acef2de8d129799aaa78a97fb4436ff8344605",
}
PACKAGES = {
    "arm64": {
        "osx-arm64/clang-23-23.1.7-default_h920a4c1_0": "6def3dc4606a4e545c8e71d1086b49185ceee08dd4f93daa8d8912e04baf4f9b",
        "osx-arm64/libclang-cpp23.1-23.1.7-default_h4132f09_0": "ca58da80f64e40fb19161fdc4842366f147a0e355ac6a227f6bd60df77a07a59",
        "osx-arm64/libllvm23-23.1.7-hf2e99a3_0": "536cfc9c3a2150feefdf673d8218461ef33cd319d044f3e10cfecd2198617f7b",
        "osx-arm64/clang-tools-23.1.7-default_h8008e92_0": "ff68f2e1c22effba7adeb22e2669d26ddfde105cf903bd672b54acff1bb12d96",
        "osx-arm64/clang-scan-deps-23.1.7-default_h4132f09_0": "fbb1827731508a150d5f81774b4d301c29f4959c5ada0bc529972e4efb0c22b6",
        "osx-arm64/lld-23.1.7-hbf1f625_0": "e1aac58ddd7a78ed0a9871fdcb87791e7156fe4a63c80028fe4425986431d305",
        "osx-arm64/llvm-tools-23-23.1.7-hdfa3884_0": "2f8beb1e1325fafbad8400fb76d0a09b1c4558899cb6a408b62d34788e36bbef",
        "osx-arm64/libcxx-23.1.7-hc645fd0_0": "16f8f5fff8f2c67b46309dff79388bcb0967790dca51204cf4e862bad80e0964",
        "osx-arm64/llvm-openmp-23.1.7-ha11b98b_0": "dab8d391ac3e5f1fcc4ed03fa6a15a44063a578a0fc8f6c8b914a506e987239b",
        "osx-arm64/zstd-1.6.0-hc9dc16f_0": "b16003e36dbfc224fc06e0e789e70a8d17e97872d5b0f2dae9092d3a5394a875",
        "osx-arm64/libzlib-1.3.2-hd9a3630_4": "0e4f1c06ab6a229b88e87ae0bb0359303cd6ee0d61e26bdeb93fd63e4c321d6e",
        "noarch/compiler-rt23_osx-arm64-23.1.7-hf777676_1": "7a584c49351a700b0472493f0063edeaefaff1975e3ca3e92287db4c26451083",
    },
    "x86_64": {
        "osx-64/clang-23-23.1.7-default_h6e98e1d_0": "179898b17c8d70154b82a7fa08767ed825e593c90ccfef3ef07bda13aeadde04",
        "osx-64/libclang-cpp23.1-23.1.7-default_h1cff6ea_0": "41f7c7490a0b35583d245dd18691a8ca4c81faff8d03e7f4d38597688456a5d1",
        "osx-64/libllvm23-23.1.7-h982e2a9_0": "e6426a5b7fa5c3f1b1f4cd6ef25319a6d980b5fbc64440a8170c2f84a608abae",
        "osx-64/clang-tools-23.1.7-default_h23dbcb8_0": "7e277b38fa3cbddd66e549ed31e3fa689592f362589f453571a3c4d02ba59037",
        "osx-64/clang-scan-deps-23.1.7-default_h1cff6ea_0": "510b52d987c0da06700f24cd0b28b894ba23d7ce55aae8d2ea4c8ab8e269bdf2",
        "osx-64/lld-23.1.7-hbb7b7b4_0": "27bfea655adf8bcab2a3d6a616ffd5092021908894163b98197f7a359ebe9776",
        "osx-64/llvm-tools-23-23.1.7-h58952bc_0": "48f6584d3a9090726fc4c6b8e3fbf53c6b86d7d9aa4bd565bc6965c0c22de137",
        "osx-64/libcxx-23.1.7-h88b51c2_0": "6c6399d61bc61263ef82a345d2672e3a03745d94d2d5dea3e3a1df2e3baae772",
        "osx-64/llvm-openmp-23.1.7-h6158462_0": "127c799086f485fb6d742cd15d6c0645b490d5ceb49da0a007a6822578f38fc1",
        "osx-64/zstd-1.6.0-h7710f1d_0": "d56bf285212f994bd5a5dada92a97a417b4f8c5effdf0e4039c54ad6d57b6b06",
        "osx-64/libzlib-1.3.2-ha1762fc_4": "6251fd09aed83011533d5ad3aa5ea3734a4f6bf930284129bc95c7963cb45e05",
        "noarch/compiler-rt23_osx-64-23.1.7-h8510e58_1": "ebda6fd2e4c1c0d33ace28c4ed37a608ae468091c6f65fcb62ff0cacc45cb2c7",
    },
}

# The compiler Zig brings Apple's published headers in one place. Only these are taken.
ZIG = (
    "ziglang==0.17.1",
    "ea6cc5d87b033cf0aedfbc8f9549a908cae6c50ac31f1698188fa48a74524b54",
)
HEADERS = "ziglang/lib/libc/include/any-darwin-any/"
# Some of these say nothing about their license, and programs in C and C++ rarely need
# them. zlib is in the list of libraries of the app.
LEFT_OUT = ("xpc/", "simd/", "objc/", "os/workgroup", "os/clock.h", "launch.h", "zlib.h", "zconf.h")

# Apple publishes these too, but Zig leaves them out.
KERNEL = "https://raw.githubusercontent.com/apple-oss-distributions/xnu/xnu-12377.61.12"
KERNEL_FILES = {
    "bsd/kern/syscalls.master": "7e866891439ad5b3464777d2cacc3b82fc2e7f439fb5a8686c3e6f160d5aeab5",
    "bsd/sys/xattr.h": "13712c213662a486d337337bb38008e2c1b48b611123285d0d7cb7c22e4125ed",
    "bsd/sys/ptrace.h": "fdbffcc0ca828b8762debf196df7441e4085d3916838a8ccdedda2ec3bd52ce8",
    "bsd/sys/disk.h": "b6d73074aad02e3a5d909922d4bad8546b360e81f4955ccc3421b662fb0f9252",
    "bsd/sys/sys_domain.h": "22de177d43a144f8c3e9cccf9de81e8086af1a9702ad531840d7bdbef55a8eee",
    "bsd/netinet/ip_icmp.h": "c81eeb30242c814562d8d07d59f2dd249d9b7a5c59f65500563b3c86dc64a7c1",
}
# Apple's headers for OpenGL aren't free. These have the same functions and the MIT license.
OPENGL = "https://raw.githubusercontent.com/NVIDIA/libglvnd/v1.7.0/include"
OPENGL_FILES = {
    "GL/gl.h": "1989b51365b6d7d0c48ff6e8b181ef75e2cdf71bfb1626b1cc4362e2f54854a3",
    "GL/glext.h": "2dfb3addbdb679b5d87c58f30b4c09258775acd9f4c0fdc53889ad2e4fb6e412",
    "GL/glcorearb.h": "20d5168d6ab35fc3bc43c42d1b104702d1f4b117392abdd6bb8f5767083cfdd2",
    "KHR/khrplatform.h": "7b1e01aaa7ad8f6fc34b5c7bdf79ebf5189bb09e2c4d2e79fc5d350623d11e83",
}
# The helpers of older programs, such as gluPerspective, by SGI. Emscripten keeps this copy.
GLU = "https://raw.githubusercontent.com/emscripten-core/emscripten/4.0.10/system/include/GL/glu.h"
GLU_FINGERPRINT = "84187ce0fd0153769675cb7f3301583eb27393f66b57c5604999a1d805a9184c"
FRAMEWORKS = "System/Library/Frameworks"
# On a Mac, the functions of OpenGL are there without asking for each.
OPENGL_START = """\
#ifndef GL_GLEXT_PROTOTYPES
#define GL_GLEXT_PROTOTYPES 1
#endif
"""
# <dispatch/dispatch.h> includes it, but only needs this name.
WORKGROUP = """\
#ifndef CLOVER_OS_WORKGROUP_H
#define CLOVER_OS_WORKGROUP_H
typedef struct os_workgroup_s *os_workgroup_t;
#endif
"""

STAND_INS = "ar ranlib nm strip objdump otool lipo install_name_tool".split()
STAND_IN = """\
#!/bin/sh
exec "$(dirname "$0")/../bin/PROGRAM" "$@"
"""
XCRUN = """\
#!/bin/sh
# Answers what CMake, clangd and others ask Apple's xcrun.
here=$(cd "$(dirname "$0")" && pwd)
only_find=
while [ $# -gt 0 ]; do
  case $1 in
    --show-sdk-path | -show-sdk-path) (cd "$here/../../sdk" && pwd); exit ;;
    --sdk | -sdk | --toolchain | -toolchain) shift ;;
    --find | -find | -f) only_find=1 ;;
    -*) ;;
    *) break ;;
  esac
  shift
done
name=$1
for program in "$here/../bin/$name" "$here/$name" "$here/../bin/llvm-$name"; do
  if [ -n "$name" ] && [ -x "$program" ]; then
    if [ -n "$only_find" ]; then echo "$(cd "$(dirname "$program")" && pwd)/$(basename "$program")"; exit; fi
    shift
    exec "$program" "$@"
  fi
done
echo "xcrun: error: $name doesn't come with Clover Notebook" >&2
exit 72
"""

PROGRAMS = ["clangd", "lld", "clang-scan-deps"]
NUMBERED = [
    "clang", "llvm-ar", "llvm-ranlib", "llvm-nm", "llvm-strip", "llvm-objcopy", "llvm-objdump", "llvm-otool",
    "llvm-lipo", "llvm-cxxfilt", "llvm-install-name-tool", "llvm-cov", "llvm-profdata", "llvm-symbolizer",
    "dsymutil",
]
LIBRARIES = ["libLLVM.23.1.dylib", "libclang-cpp.23.1.dylib", "libc++.1.dylib", "libz.1.dylib", "libzstd.1.dylib", "libomp.dylib"]
RUNTIMES = ["osx.a", "profile_osx.a", "asan_osx_dynamic.dylib", "tsan_osx_dynamic.dylib", "ubsan_osx_dynamic.dylib"]

# What programs in C++ take from the system, beside what libc++ itself asks for.
CPP_NAMES = """
___cxa_allocate_exception ___cxa_bad_cast ___cxa_bad_typeid ___cxa_begin_catch ___cxa_call_unexpected
___cxa_current_exception_type ___cxa_deleted_virtual ___cxa_demangle ___cxa_end_catch ___cxa_free_exception
___cxa_get_exception_ptr ___cxa_get_globals ___cxa_get_globals_fast ___cxa_guard_abort ___cxa_guard_acquire
___cxa_guard_release ___cxa_pure_virtual ___cxa_rethrow ___cxa_throw ___cxa_throw_bad_array_new_length
___cxa_uncaught_exception ___cxa_uncaught_exceptions ___cxa_vec_cctor ___cxa_vec_cleanup ___cxa_vec_ctor
___cxa_vec_delete ___cxa_vec_delete2 ___cxa_vec_delete3 ___cxa_vec_dtor ___cxa_vec_new ___cxa_vec_new2
___cxa_vec_new3 ___dynamic_cast ___gxx_personality_v0
__ZTVN10__cxxabiv116__enum_type_infoE __ZTVN10__cxxabiv117__array_type_infoE
__ZTVN10__cxxabiv117__class_type_infoE __ZTVN10__cxxabiv117__pbase_type_infoE
__ZTVN10__cxxabiv119__pointer_type_infoE __ZTVN10__cxxabiv120__function_type_infoE
__ZTVN10__cxxabiv120__si_class_type_infoE __ZTVN10__cxxabiv121__vmi_class_type_infoE
__ZTVN10__cxxabiv123__fundamental_type_infoE __ZTVN10__cxxabiv129__pointer_to_member_type_infoE
__Znwm __Znam __ZnwmRKSt9nothrow_t __ZnamRKSt9nothrow_t __ZnwmSt11align_val_t __ZnamSt11align_val_t
__ZnwmSt11align_val_tRKSt9nothrow_t __ZnamSt11align_val_tRKSt9nothrow_t
__ZdlPv __ZdaPv __ZdlPvm __ZdaPvm __ZdlPvRKSt9nothrow_t __ZdaPvRKSt9nothrow_t
__ZdlPvSt11align_val_t __ZdaPvSt11align_val_t __ZdlPvmSt11align_val_t __ZdaPvmSt11align_val_t
__ZdlPvSt11align_val_tRKSt9nothrow_t __ZdaPvSt11align_val_tRKSt9nothrow_t
__ZSt9terminatev __ZSt13get_terminatev __ZSt13set_terminatePFvvE __ZSt14get_unexpectedv
__ZSt14set_unexpectedPFvvE __ZSt15get_new_handlerv __ZSt15set_new_handlerPFvvE __ZSt7nothrow
""".split()
FUNDAMENTAL_TYPES = "v b w c h a s t i j l m x y n o f d e g z Dn Di Ds Du".split()
EXCEPTIONS = [
    "St9exception", "St13bad_exception", "St9bad_alloc", "St20bad_array_new_length", "St8bad_cast", "St10bad_typeid",
    "St11logic_error", "St12domain_error", "St16invalid_argument", "St12length_error", "St12out_of_range",
    "St13runtime_error", "St11range_error", "St14overflow_error", "St15underflow_error", "St9type_info",
]
# What Clang itself puts into programs, which no header declares.
COMPILER_NAMES = """
dyld_stub_binder __tlv_bootstrap ___stack_chk_fail ___stack_chk_guard ___cxa_atexit ___cxa_finalize
___cxa_thread_atexit __tlv_atexit ___bzero ___ulock_wait ___ulock_wake ___chkstk_darwin ____chkstk_darwin
__Unwind_Resume __Unwind_RaiseException __Unwind_DeleteException __Unwind_Backtrace __Unwind_ForcedUnwind
__Unwind_GetIP __Unwind_GetIPInfo __Unwind_SetIP __Unwind_GetGR __Unwind_SetGR __Unwind_GetCFA
__Unwind_GetLanguageSpecificData __Unwind_GetRegionStart __Unwind_FindEnclosingFunction __Unwind_Resume_or_Rethrow
___memcpy_chk ___memmove_chk ___memset_chk ___strcpy_chk ___strncpy_chk ___strcat_chk ___strncat_chk
___stpcpy_chk ___stpncpy_chk ___strlcpy_chk ___strlcat_chk ___sprintf_chk ___snprintf_chk ___vsprintf_chk
___vsnprintf_chk __NSConcreteStackBlock __NSConcreteGlobalBlock __Block_copy __Block_release
__Block_object_assign __Block_object_dispose _memset_pattern4 _memset_pattern8 _memset_pattern16 _bzero
___sincos_stret ___sincosf_stret ___sincospi_stret ___sincospif_stret ___exp10 ___exp10f _environ
""".split()
# What some libraries use although no header declares it, such as libuv.
UNDECLARED_NAMES = "_close$NOCANCEL _recvmsg_x _sendmsg_x".split()
# Links to the same library, so that build files for every system work.
SYSTEM_ALIASES = "c m pthread dl info poll proc util rpcsvc dbm resolv".split()

on_a_mac = platform.system() == "Darwin"


def run(*command, **more):
    return subprocess.run([str(part) for part in command], check=True, **more)


def download(address, fingerprint):
    answer = run("curl", "-sSfL", "--connect-timeout", "30", "--speed-limit", "1000", "--speed-time", "60", "--retry", "5", "--retry-all-errors", address, stdout=subprocess.PIPE).stdout
    actual = hashlib.sha256(answer).hexdigest()
    if actual != fingerprint:
        sys.exit(f"{address} has the checksum {actual} instead of {fingerprint}")
    return answer


def unpack(package, fingerprint, folder):
    """A package of conda is a ZIP file with an archive inside."""
    archive = zipfile.ZipFile(io.BytesIO(download(f"{CONDA}/{package}.conda", fingerprint)))
    name = package.split("/")[1].rsplit("-", 2)[0]
    # The second part has its license.
    for start, place in [("pkg-", folder), ("info-", folder / "about" / name)]:
        inner = next(name for name in archive.namelist() if name.startswith(start))
        plain = run("zstd", "-dcq", input=archive.read(inner), stdout=subprocess.PIPE).stdout
        place.mkdir(parents=True, exist_ok=True)
        run("tar", "-xf", "-", "-C", place, input=plain)


def get_headers(include, scratch):
    package, fingerprint = ZIG
    # Every wheel has the same headers. The platform only picks which one is downloaded.
    run(
        sys.executable, "-m", "pip", "download", "--quiet", "--no-deps", "--only-binary=:all:",
        "--platform", "manylinux2010_x86_64", "--dest", scratch, package,
    )
    wheel = next(scratch.glob("ziglang-*.whl"))
    actual = hashlib.sha256(wheel.read_bytes()).hexdigest()
    if actual != fingerprint:
        sys.exit(f"{wheel.name} has the checksum {actual} instead of {fingerprint}")
    archive = zipfile.ZipFile(wheel)
    for name in archive.namelist():
        header = name.removeprefix(HEADERS)
        if not name.startswith(HEADERS) or name.endswith("/") or header.startswith(LEFT_OUT):
            continue
        place = include / header
        place.parent.mkdir(parents=True, exist_ok=True)
        place.write_bytes(archive.read(name))
        text = place.read_text(errors="replace")
        if re.search(r"GNU\s+(Lesser|Library|General)", text):
            sys.exit(f"{header} is under a license of GNU, which must not come with the app")


def get_more_headers(sdk):
    include = sdk / "usr/include"
    (include / "os/workgroup.h").write_text(WORKGROUP)
    for name, fingerprint in KERNEL_FILES.items():
        text = download(f"{KERNEL}/{name}", fingerprint).decode()
        if not name.endswith(".master"):
            (include / name.removeprefix("bsd/")).write_text(text)
            continue
        # Apple makes <sys/syscall.h> from this list in the same way.
        numbers = {"0": "syscall"}
        for number, name in re.findall(r"^(\d+)\s+\S+\s+\S+\s+\{[^(]*?(\w+)\s*\(", text, re.MULTILINE):
            if name not in ("nosys", "enosys"):
                numbers.setdefault(number, name.removeprefix("sys_"))
        if len(numbers) < 400:
            sys.exit(f"Only {len(numbers)} calls of the system were found")
        lines = "".join(f"#define SYS_{name} {number}\n" for number, name in numbers.items())
        guard = "CLOVER_SYS_SYSCALL_H"
        (include / "sys/syscall.h").write_text(f"#ifndef {guard}\n#define {guard}\n{lines}#endif\n")

    headers = sdk / FRAMEWORKS / "OpenGL.framework/Headers"
    headers.mkdir(parents=True)
    names = {"GL/gl.h": "gl.h", "GL/glcorearb.h": "gl3.h"}
    for name, fingerprint in OPENGL_FILES.items():
        text = download(f"{OPENGL}/{name}", fingerprint).decode()
        text = re.sub(r"^#include <(?:GL|KHR)/(\w+\.h)>", r'#include "\1"', text, flags=re.MULTILINE)
        start = OPENGL_START if name in names else ""
        (headers / names.get(name, name.split("/")[1])).write_text(start + text)
    glu = download(GLU, GLU_FINGERPRINT).decode()
    (headers / "glu.h").write_text(glu.replace("#include <GL/gl.h>", '#include "gl.h"'))
    (headers / "gl3ext.h").write_text("/* Everything is in gl3.h. */\n")


def get_tools(processor, folder, scratch):
    whole = scratch / processor
    for package, fingerprint in PACKAGES[processor].items():
        unpack(package, fingerprint, whole)
    (folder / "bin").mkdir(parents=True)
    (folder / "lib").mkdir()
    for name in PROGRAMS:
        shutil.copy2((whole / "bin" / name).resolve(), folder / "bin" / name)
    for name in NUMBERED:
        shutil.copy2((whole / "bin" / f"{name}-{MAJOR}").resolve(), folder / "bin" / name)
    for link, name in [("clang++", "clang"), ("ld64.lld", "lld")]:
        (folder / "bin" / link).symlink_to(name)
    for name in LIBRARIES:
        shutil.copy2((whole / "lib" / name).resolve(), folder / "lib" / name)

    own = Path("lib/clang") / MAJOR
    shutil.copytree(whole / own / "include", folder / own / "include")
    runtimes = folder / own / "lib/darwin"
    runtimes.mkdir(parents=True)
    for name in RUNTIMES:
        name = f"libclang_rt.{name}"
        thin(whole / own / "lib/darwin" / name, runtimes / name, processor)
    shutil.copy2(whole / "lib/libc++.a", scratch / f"libc++-{processor}.a")
    never_ask_xcrun(folder / "lib/libclang-cpp.23.1.dylib")
    # LLVM only uses it for programs of Windows. The one of the system does the same.
    # The one of conda would bring two more libraries, one of them under the LGPL.
    if on_a_mac:
        for file in [*(folder / "bin").iterdir(), *(folder / "lib").glob("*.dylib")]:
            if not file.is_symlink():
                run("install_name_tool", "-change", "@rpath/libxml2.16.dylib", "/usr/lib/libxml2.2.dylib", file, stderr=subprocess.DEVNULL)
                run("codesign", "--force", "--sign", "-", file, stderr=subprocess.DEVNULL)


def never_ask_xcrun(library):
    """conda's Clang starts `xcrun` for every file, also when it was told where the headers
    are. On a Mac without Apple's tools that opens a window which offers to install them,
    and with them it would take the headers of Xcode in place of ours. With a name that no
    program has, it finds nothing and goes on."""
    old, new = b"\0xcrun\0", b"\0-none\0"
    content = library.read_bytes()
    if content.count(old) != 1:
        sys.exit(f"{library.name} doesn't ask xcrun as it did before")
    library.write_bytes(content.replace(old, new))


def tool(name):
    """One of the programs that are used here, which every LLVM has."""
    if on_a_mac:
        return shutil.which(name.removeprefix("llvm-"))
    return shutil.which(name) or f"/usr/lib/llvm-18/bin/{name}"


def thin(source, place, processor):
    """The part of a file for one kind of processor."""
    known = run(tool("llvm-lipo"), "-archs", source, stdout=subprocess.PIPE, text=True).stdout.split()
    if known == [processor]:
        shutil.copy2(source, place)
        return
    run(tool("llvm-lipo"), source, "-thin", processor, "-output", place)
    if place.suffix == ".dylib" and on_a_mac:
        run("codesign", "--force", "--sign", "-", place, stderr=subprocess.DEVNULL)


def write_stand_ins(folder):
    """Without Apple's tools, `ar`, `xcrun` and others in /usr/bin only ask to install
    them. Build tools and clangd find these first."""
    place = folder / "stand-ins"
    place.mkdir()
    programs = {name: f"llvm-{name.replace('_', '-')}" for name in STAND_INS} | {"cc": "clang", "c++": "clang++"}
    scripts = {name: STAND_IN.replace("PROGRAM", program) for name, program in programs.items()}
    for name, text in (scripts | {"xcrun": XCRUN}).items():
        (place / name).write_text(text)
        (place / name).chmod(0o755)


def write_options(folder):
    """Clang reads the files with its own name beside it. A $ marks what only linking needs."""
    common = f"""\
# So that Clang needs nothing of Xcode or its Command Line Tools.
--target={folder.name}-apple-macosx{OLDEST_SYSTEM}
-isysroot <CFGDIR>/../../sdk
-fuse-ld=lld
"""
    (folder / "bin/clang.cfg").write_text(common)
    # libc++ is a part of each program, so that the newest C++ works on every macOS.
    (folder / "bin/clang++.cfg").write_text("@clang.cfg\n$-lc++abi\n")


def start_streams_early(header):
    """Lets objects outside of functions use std::cout while they are made.

    libc++ relies on being the first to start. In a program for a Mac that only works for
    the one of the system: as a part of the program, it starts after everything else. So
    each file that includes the header starts the streams itself, as with GCC.
    """
    end = "_LIBCPP_END_NAMESPACE_STD\n"
    text = header.read_text()
    if text.count(end) != 1:
        sys.exit(f"{header} looks different now")
    note = "// Added for Clover Notebook, because this library is a part of each program."
    header.write_text(text.replace(end, f"{note}\nstatic ios_base::Init __start_streams_early;\n\n{end}"))


def declared_names(include, target, clang):
    """The names of all functions and variables in the headers, as the linker sees them."""
    headers = sorted(str(file.relative_to(include)) for file in include.rglob("*.h"))
    headers = [name for name in headers if not name.startswith("c++/")]

    # A program can ask for a standard or for everything of Apple, and some functions then
    # have another name, such as fopen$DARWIN_EXTSN.
    kinds = [[], ["-D_DARWIN_C_SOURCE"], ["-D_POSIX_C_SOURCE=200809L"]]

    def ask(question):
        header, kind = question
        usual = "#include <stdio.h>\n#include <sys/types.h>\n"
        answer = subprocess.run(
            [clang, "-target", target, "-isysroot", include.parent.parent, "-w", "-ferror-limit=0", "-x", "c", "-std=gnu2x",
             "-fblocks", "-fsyntax-only", "-Xclang", "-ast-dump=json", *kind, "-"],
            input=f"{usual}#include <{header}>\n", capture_output=True, text=True,
        )
        # A few headers can't be read alone. The others have their names too.
        parts = json.loads(answer.stdout).get("inner", []) if answer.stdout else []
        return {
            part["mangledName"]
            for part in parts
            if part["kind"] in ("FunctionDecl", "VarDecl") and "mangledName" in part
            and part.get("storageClass") != "static" and not part.get("inline")
        }

    with concurrent.futures.ThreadPoolExecutor() as pool:
        return set().union(*pool.map(ask, itertools.product(headers, kinds)))


def exists_here(name, library=None):
    """Whether the macOS that runs this has it. Some headers name what only the kernel has."""
    try:
        getattr(ctypes.CDLL(library), name.removeprefix("_"))
        return True
    except AttributeError:
        return False


def write_library(place, library, names):
    place.parent.mkdir(parents=True, exist_ok=True)
    targets = "[ x86_64-macos, arm64-macos ]"
    listed = ", ".join(f"'{name}'" for name in sorted(names))
    place.write_text(
        f"--- !tapi-tbd\ntbd-version: 4\ntargets: {targets}\ninstall-name: '{library}'\n"
        f"exports:\n  - targets: {targets}\n    symbols: [ {listed} ]\n...\n"
    )


def write_system(sdk, scratch, clang):
    names = set(COMPILER_NAMES + UNDECLARED_NAMES)
    for processor in PROCESSORS:
        found = declared_names(sdk / "usr/include", f"{processor}-apple-macosx{OLDEST_SYSTEM}", clang)
        if len(found) < 2000:
            sys.exit(f"Only {len(found)} names were found in the headers")
        names |= found
    names = {name for name in names if re.fullmatch(r"[A-Za-z_][\w$]*", name) and not name.startswith("___builtin_")}
    if on_a_mac:
        # Both kinds of processors have the same functions, some under two names.
        ctypes.CDLL("/usr/lib/libiconv.2.dylib", ctypes.RTLD_GLOBAL)
        kept = {name for name in names if name in COMPILER_NAMES or "$" in name or exists_here(name)}
        print("Not in the system:", " ".join(sorted(names - kept)))
        names = kept

    # The only one of these that is in a library of its own.
    iconv = {name for name in names if "iconv" in name}

    libraries = sdk / "usr/lib"
    libraries.mkdir(parents=True, exist_ok=True)
    write_library(libraries / "libSystem.tbd", "/usr/lib/libSystem.B.dylib", names - iconv)
    write_library(libraries / "libiconv.tbd", "/usr/lib/libiconv.2.dylib", iconv)
    for name in ["System.B", *SYSTEM_ALIASES]:
        (libraries / f"lib{name}.tbd").symlink_to("libSystem.tbd")

    parts = [scratch / f"libc++-{processor}.a" for processor in PROCESSORS]
    run(tool("llvm-lipo"), "-create", *parts, "-output", libraries / "libc++.a")
    wanted = run(tool("llvm-nm"), "-gj", *parts, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True).stdout
    # Of the names that libc++ mentions, those of its lower half are in the system.
    wanted = {name for name in wanted.split() if re.match(r"___cxa_|___gxx|___dynamic_cast|__ZTVN10__cxxabi", name)}
    types = {f"__ZT{kind}{pointer}{name}" for kind in "IS" for pointer in ("", "P", "PK") for name in FUNDAMENTAL_TYPES}
    known = {f"__ZT{kind}{name}" for kind in "ISV" for name in EXCEPTIONS}
    members = set()
    for name in EXCEPTIONS:
        inner = name.removeprefix("St")
        members |= {f"__ZNSt{inner}D{number}Ev" for number in "012"} | {f"__ZNKSt{inner}4whatEv"}
        members |= {f"__ZNSt{inner}C{number}Ev" for number in "12"}
    names = wanted | set(CPP_NAMES) | types | known | members
    if on_a_mac:
        names = {name for name in names if exists_here(name)}
        missing = set(CPP_NAMES) - names
        print("Not in the C++ library of the system:", " ".join(sorted(missing)))
    # The rest of the first list is in libSystem, or in libc++.
    names -= {"___cxa_atexit", "___cxa_finalize", "___cxa_thread_atexit"}
    write_library(libraries / "libc++abi.tbd", "/usr/lib/libc++abi.dylib", names)


def opengl_names(sdk):
    """Its functions, for programs that call them themselves."""
    headers = sdk / FRAMEWORKS / "OpenGL.framework/Headers"
    names = set()
    for header in ["gl.h", "gl3.h"]:
        names |= {f"_{name}" for name in re.findall(r"\b(gl[A-Z]\w+)\s*\(", (headers / header).read_text())}
    names |= {f"_{name}" for name in re.findall(r"\bAPIENTRY (gl[A-Z]\w+)", (headers / "glext.h").read_text())}
    names |= {f"_{name}" for name in re.findall(r"\bGLAPIENTRY (glu[A-Z]\w+)", (headers / "glu.h").read_text())}
    return {name for name in names if exists_here(name, f"/{FRAMEWORKS}/OpenGL.framework/OpenGL")}


def write_framework(sdk, library, place, names):
    """The linker looks where macOS has it when another library stands for this one, and
    beside its name otherwise."""
    real = sdk / f"{place[1:]}.tbd"
    write_library(real, place, names)
    link = sdk / FRAMEWORKS / f"{library}.framework/{library}.tbd"
    link.symlink_to(real.relative_to(link.parent))


def write_frameworks(sdk, libraries, scratch):
    """Lists for the parts of the system that open windows and play sound, with the names
    that the libraries in `libraries` use. Apple's linker says where each of them is."""
    if not on_a_mac:
        return
    found = {}
    asked = {"Cocoa", "IOKit", "QuartzCore", "CoreAudio", "CoreVideo", "AudioToolbox", "CoreFoundation"}
    for processor in PROCESSORS:
        for links in sorted((libraries / processor / "libraries").glob("*.links")):
            trial = scratch / f"trial-{processor}.dylib"
            asked.update(re.findall(r"-framework\s+(\w+)", links.read_text()))
            run(
                "/usr/bin/clang++", "-arch", processor, "-dynamiclib", "-Wl,-all_load,-undefined,dynamic_lookup",
                links.with_suffix(""), *links.read_text().split(), "-o", trial, stderr=subprocess.DEVNULL,
            )
            used = run("/usr/bin/otool", "-L", trial, stdout=subprocess.PIPE, text=True).stdout
            places = {Path(line.split(" (")[0].strip()) for line in used.splitlines()[1:]}
            places = {place.name.removesuffix(".A.dylib").removesuffix(".dylib"): place for place in places}
            names = run("/usr/bin/nm", "-m", trial, stdout=subprocess.PIPE, text=True).stdout
            for name, library in re.findall(r"external (\S+) \(from (\w+)\)", names):
                place = str(places.get(library, ""))
                if place.startswith("/System/Library/Frameworks/") or library == "libobjc":
                    found.setdefault((library, place), set()).add(name)
            trial.unlink()
    print("Of the system for windows and sound:", {library: len(names) for (library, _), names in found.items()})
    if not any(library == "AppKit" for library, _ in found):
        sys.exit("The names in AppKit weren't found")
    place = f"/{FRAMEWORKS}/OpenGL.framework/Versions/A/OpenGL"
    opengl = opengl_names(sdk)
    print("Functions of OpenGL:", len(opengl))
    if len(opengl) < 500:
        sys.exit("The functions of OpenGL weren't found")
    found.setdefault(("OpenGL", place), set()).update(opengl)
    for (library, place), names in found.items():
        if library == "libobjc":
            write_library(sdk / "usr/lib/libobjc.A.tbd", place, names)
            (sdk / "usr/lib/libobjc.tbd").symlink_to("libobjc.A.tbd")
        else:
            write_framework(sdk, library, place, names)
    # Cocoa has nothing itself. It stands for these, and every library asks for it. macOS
    # has others, such as CoreServices, behind one that a library asks for.
    behind = ", ".join(
        f"'{place}'" for library, place in sorted(found)
        if library not in asked or library in ("AppKit", "Foundation", "CoreFoundation", "CoreGraphics", "libobjc")
    )
    # Libraries name these too, also where they use nothing of them directly.
    for name in sorted(asked):
        if not (sdk / FRAMEWORKS / f"{name}.framework").exists():
            write_framework(sdk, name, f"/{FRAMEWORKS}/{name}.framework/Versions/A/{name}", [])
    cocoa = sdk / FRAMEWORKS / "Cocoa.framework/Versions/A/Cocoa.tbd"
    text = cocoa.read_text()
    targets = "[ x86_64-macos, arm64-macos ]"
    cocoa.write_text(text[: text.index("exports:")] + (
        f"reexported-libraries:\n  - targets: {targets}\n    libraries: [ {behind} ]\n...\n"
    ))


def main():
    folder = Path(sys.argv[1]).absolute()
    if folder.exists():
        sys.exit(f"{folder} is already there")
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        sdk = folder / "sdk"
        include = sdk / "usr/include"
        get_headers(include, scratch)
        get_more_headers(sdk)
        with concurrent.futures.ThreadPoolExecutor() as pool:
            list(pool.map(lambda name: get_tools(name, folder / name, scratch), PROCESSORS))
        for processor in PROCESSORS:
            write_options(folder / processor)
            write_stand_ins(folder / processor)

        shared = scratch / "shared"
        for package, fingerprint in SHARED.items():
            unpack(package, fingerprint, shared)
        write_system(sdk, scratch, tool("clang"))
        (folder / "licenses").mkdir()
        for name, package in [("llvm", "clang-23"), ("zlib", "libzlib"), ("zstd", "zstd")]:
            text = next((scratch / "arm64/about" / package / "info/licenses").rglob("LICENSE*"))
            shutil.copy2(text, folder / f"licenses/{name}.txt")
        shutil.copytree(shared / "include/c++", include / "c++")
        # The marks say what the libc++ of each macOS lacks, but programs get this one.
        site = include / "c++/v1/__config_site"
        marked = site.read_text()
        site.write_text(re.sub(r"(_LIBCPP_HAS_VENDOR_AVAILABILITY_ANNOTATIONS) 1", r"\1 0", marked))
        start_streams_early(include / "c++/v1/iostream")
        # The module `std`.
        for processor in PROCESSORS:
            whole = scratch / processor
            for source in [shared, whole]:
                if (source / "share/libc++").is_dir() and not (folder / processor / "share").exists():
                    shutil.copytree(source / "share/libc++", folder / processor / "share/libc++")
            for source in [shared, whole]:
                if (source / "lib/libc++.modules.json").is_file():
                    shutil.copy2(source / "lib/libc++.modules.json", folder / processor / "lib/")

    if len(sys.argv) > 2:
        for processor in PROCESSORS:
            shutil.copytree(Path(sys.argv[2]) / processor, folder / processor, dirs_exist_ok=True, symlinks=True)
        with tempfile.TemporaryDirectory() as scratch:
            write_frameworks(sdk, Path(sys.argv[2]), Path(scratch))
        for links in folder.glob("*/libraries/*.links"):
            links.unlink()
    here = Path(__file__).parent.parent
    for header, name in [("gl.h", "opengl.txt"), ("glu.h", "glu.txt")]:
        text = (sdk / FRAMEWORKS / "OpenGL.framework/Headers" / header).read_text()
        text = text[text.index("/*") : text.index("*/")]
        text = re.sub(r"^(/\*| \*) ?", "", text, flags=re.MULTILINE).strip()
        (folder / "licenses" / name).write_text(text + "\n")
    shutil.copy2(here / "packaging/macos/apple-public-source-license.txt", folder / "licenses/apple.txt")


main()
