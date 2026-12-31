# 3. Compiler and libraries

The promise: install the app, press Run, it works. No second download to find, no path to set.

## What comes with the app

| Part                     | Job                                                  |
| ------------------------ | ---------------------------------------------------- |
| Clang and LLD            | Compile and link C and C++                           |
| libc++ and the C library | The standard libraries, the same C++ on every system |
| clangd                   | Completion, errors while typing, rename, formatting  |
| LLDB                     | The debugger                                         |
| CMake and Ninja          | Build projects                                       |

The app keeps them in its own folder, at one tested version, and updates them with itself. They never touch other compilers on the computer. On Windows the compiler takes about 380 MB once installed. CMake and Ninja come with the app on Windows and macOS, and as recommended packages on Linux. The app prefers those of the computer, from CMake 3.15 on. Only where there are none at all, such as with the archive for other Linux systems, it offers to download both, 31 MB, and keeps them for itself.

Linux is the exception: there, installing the app has the system install its own Clang, as described below. So a warning can differ a little between systems.

_Decided by Celeste on 29 December 2026: everything is ready once the app is installed, on every system. Nobody installs or downloads anything to run code._

### Windows

Complete, without Visual Studio. We build on [llvm-mingw](https://github.com/mstorsjo/llvm-mingw), a Clang toolchain that includes the Windows headers and makes normal Windows programs.

We leave out the programs of llvm-mingw under the GPL, such as BusyBox and Make, and those for other processors. `scripts/toolchain.sh` has the list.

The installer is for one user and needs no administrator. An update replaces the app and its compiler, and removing it leaves your projects and settings.

Its limit: ready-made C++ libraries that were built with Visual Studio don't fit it. If Visual Studio or its build tools are on the computer, the app finds them, and people choose **Clang with Visual Studio** in the menu beside Run or in Settings:

- Files and programs that the app builds itself still go through our Clang, so mistakes, corrections and the debugger work as always. But they use the C++ library, the Windows SDK and ATL of Visual Studio.
- Projects of CMake and Meson get its compiler `cl` itself, because many of them ask for it by name.
- Its C++ library needs C++14, so a program with an older standard is built as C++14.
- The checks only stop the program at a mistake. Coverage and the libraries of vcpkg need the included compiler.

The compilers in WSL, the Linux in Windows, are on the same list. A program that is built with one runs in that Linux and uses the terminal, the checks, the profiler and coverage of the app like every other. It also has what no compiler for Windows can do: find threads that use the same memory without a lock, and memory that a program never gives back. Projects of CMake, Meson and Make are built with the tools of that Linux. The debugger is LLDB in that Linux, and the app says how to get it when it is missing.

### macOS

Complete too, for Apple and Intel processors, without Xcode or its Command Line Tools. Their license doesn't let an app include them, so `scripts/mac-toolchain.py` puts a compiler together from other parts:

- **Clang, LLD and clangd** in the builds of [conda-forge](https://conda-forge.org), which run from macOS 11 on. LLD also signs programs, without which Macs with an Apple processor start none.
- **LLDB**, which we build ourselves (`scripts/mac-lldb.sh`). Nobody publishes it with its helper `debugserver`, which looks into programs.
- **The headers of macOS**, such as `stdio.h`, which Apple publishes under its open source license.
- **Lists of the names in the system's libraries**, which the linker needs. They are made from these headers.
- **libc++**, which becomes a part of each program. So the newest C++ also works on an older macOS.

raylib, SDL3, GLFW, FreeGLUT, Dear ImGui and miniaudio need more of Xcode to be compiled, so they come compiled with the app.

What stays out: programs that open windows with Apple's own Cocoa or Metal, and Git and Make, which macOS only has with Apple's tools. The Git panel opens their installer with one button. Whoever has Xcode can choose its compiler in the settings.

The app is one file to drag into Applications, for Apple and Intel processors, from macOS 12 on. Until it is signed by Apple (chapter 7), macOS refuses it the first time, and people allow it under Privacy & Security in the system settings.

### Linux

| Package   | For                                        | The compiler                                         |
| --------- | ------------------------------------------ | ---------------------------------------------------- |
| `.deb`    | Ubuntu, Debian, Mint and what is like them | Comes with it: the system installs its Clang as well |
| `.rpm`    | Fedora, openSUSE and what is like them     | Comes with it in the same way                        |
| `.tar.xz` | Every other desktop                        | `install.sh` has the system install what is missing  |

All need a system from 2022 or newer with a 64-bit Intel or AMD processor.

We planned to include our own compiler here too, and chose the one of the system for now. The headers that programs on Linux need are under the LGPL and the GPL, the second with an exception for programs that use them. None of that would touch what people build, but it isn't what "never GPL" promises. clangd, which completes and renames, and LLDB are packages of their own, which are installed in the same way. The system's own compiler also gets its security updates and finds every library that is installed with the package manager.

### Another compiler

**Settings, Building** lists every Clang and GCC that the app finds, also older ones such as `gcc-12` beside the usual one. One that is somewhere else is added by the place of its program. The app asks it what it is and says why when it can't be used, for example because it makes programs for another processor. A click on the compiler in the status bar opens the list.

![The compilers in the settings](../pictures/compilers.webp)

### Known traps, handled from the start

- Names with accents, spaces and very long paths
- Projects inside OneDrive, which locks files while it uploads
- "Permission denied" while linking, because the last run is still open: the app offers to stop it
- A stale build after a new compiler: the app cleans it by itself

## Libraries with one button

Today even CLion asks you to [set up vcpkg and edit the CMake file yourself](https://www.jetbrains.com/help/clion/package-management.html). Ours works like this:

1. You press **Install**, or tick several and install them together.
2. The app downloads the library from its official place, always in the same version, and checks its fingerprint.
3. It builds it with your compiler. This happens once and takes from a second to a minute.
4. Every program on the computer can use it now, as soon as it includes its header. **+** notes it in `clover-project.json` too and adds the include.
5. **Remove from the project** takes it out again, and the bin deletes it from the computer.

If a program includes a library that isn't there yet, **Run** says so and offers to get it and to note it in the project. The same happens on Linux when the system only has the header of a library and not the library itself. A header of the project with the same name always wins.

**In a CMake project**, the library goes into the files of the project, because CMake doesn't know ours. The app writes `cmake/fmt.cmake`, includes it in the main `CMakeLists.txt` and adds `fmt` to the program that needs it. CMake then downloads the same files with the same fingerprint, so the project also builds without this app, and on a server. The files belong to you, and removing the library takes all of it out again. Make and Meson have no common way for this, so there the app says what is missing and opens the page of the library.

A noted library has its version beside it, so the project builds the same on another computer. A library is downloaded once, then works offline.

Libraries can take a lot of space, so they and the downloaded tools can be in any folder on any disk. When someone chooses another one, the app copies everything there first, switches, and only then deletes the old files. If the disk is full, all stays as it was.

We planned to build them on our own servers and send them ready-made. Building them on your computer turned out better: each fits exactly your compiler, nobody has to trust files of ours, and nothing stops working if we do.

On Linux, the ones that open a window need a few packages of the system. The app names the command that installs them.

### Your own libraries

Libraries that you wrote, and small and medium ones from GitHub, work without a description. The app reads the files and finds out which headers programs include, what has to be compiled and in which version of C or C++. Tests, examples and tools beside the code are left out. When it guesses wrong, a file `clover-library.json` in the folder says it better. It is [the same one as in the web IDE](https://github.com/clover-notebook/website-ide/blob/main/docs/libraries.md).

- **A folder stays where it is.** When you change something there, the next run builds the library again. You can work on a library and on a program that uses it at the same time.
- **A ZIP file or a repository is copied.** One button gets the newest version from GitHub.
- **They can need others**, yours or ours. Ours are downloaded by themselves.
- **They aren't noted in the project**, because they are only on your computer. Someone who gets your project adds them too.
- **In a CMake project they are**, with the same button as the popular ones. The files of a library from a ZIP file or GitHub go into the folder `vendor` of the project, so everyone has them. A folder of yours stays where it is. `cmake/vec.cmake` says where, and on another computer `cmake -D vec_FOLDER=...` names another place. Files in `vendor` that you changed are never replaced or deleted.

Build steps such as `./configure` never run. Libraries that need one often work with a few names under `defines`.

### Two sources, one search

**The popular ones, chosen and tried by us.** A test builds each on the three systems and runs its example:

| For                  | Libraries now                                                                                                                                                                                                                                                                                                       | Later         |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------- |
| Games and graphics   | raylib, SDL3 with its pictures, text and sound, GLFW, Box2D, Chipmunk, Jolt Physics, EnTT, Flecs, cgltf, raylib-cpp, tinyobjloader, glad and FreeGLUT for OpenGL, Recast Navigation, NanoSVG, PlutoVG, FastNoise Lite, cute headers, meshoptimizer, Delaunator, ufbx                                                | SFML          |
| Windows with buttons | Dear ImGui, ImPlot, microui, raygui, Nuklear, Clay, ImGuizmo, ImNodes, rlImGui for raylib, ImPlot3D, FTXUI, Isocline and PDCursesMod for the terminal                                                                                                                                                               |               |
| Math and science     | Eigen, GLM, cglm, HandmadeMath, KISS FFT, Clipper2, TinyExpr, LibTomMath, nanoflann, units, autodiff                                                                                                                                                                                                                | OpenBLAS      |
| Data and files       | SQLite, nlohmann/json, cJSON, yyjson, yaml-cpp, toml++, zlib, Zstandard, LZ4, xxHash, libpng, stb, pugixml, TinyXML-2, cereal, miniz, inih, rapidcsv, RapidJSON, MPack, SQLiteC++, cpp-peglib, Inja, LMDB, MD4C, simdjson, Expat, QOI                                                                               |               |
| Internet             | cpp-httplib, Asio, ENet, libuv, Crow, CivetWeb                                                                                                                                                                                                                                                                      | curl, OpenSSL |
| Every day            | fmt, spdlog, CLI11, Lua, PCRE2, Taskflow, Magic Enum, uthash, utf8proc, QuickJS, cxxopts, range-v3, ConcurrentQueue, tabulate, argparse, CTRE, indicators, unordered_dense, STC, Wren, mimalloc, thread-pool, QR Code generator, pocketpy, minicoro, SML, SDS, hashmap.c, GSL, libsodium and Monocypher for secrets | Boost         |
| Neural networks      | KANN                                                                                                                                                                                                                                                                                                                | ONNX Runtime  |
| Text                 | FreeType, HarfBuzz                                                                                                                                                                                                                                                                                                  |               |
| Sound                | miniaudio, dr_libs for its files                                                                                                                                                                                                                                                                                    | TinySoundFont |
| Tests                | GoogleTest, Catch2, doctest, Unity, greatest, nanobench and Google Benchmark for speed                                                                                                                                                                                                                              |               |
| Ours                 | plot, picture, sound, stats                                                                                                                                                                                                                                                                                         | soundfont     |

**The rest, through [vcpkg](https://vcpkg.io)**, Microsoft's open source collection of [more than 2,800 libraries](https://devblogs.microsoft.com/cppblog/whats-new-in-vcpkg-oct-2026/). These are compiled on your computer the first time, which can take minutes.

The app gets their list, about 14 MB, once you ask for it. Everything of vcpkg stays in the folder for downloads, so nothing has to be set up and nothing else on your computer changes. A program that includes a header of an installed one is linked with it and with everything that it needs. CMake projects find it with `find_package`, and the card shows the lines for that.

Not all of them work with our Windows compiler, because vcpkg supports that kind (MinGW) [only through its community](https://learn.microsoft.com/en-us/vcpkg/users/platforms/mingw). Those that say themselves that they don't fit your system aren't shown. When another one can't be built, its card tells the first mistake.

### Licenses of libraries

The app shows each license before you add it. Some, such as FFTW and GSL (GPL), oblige you to publish your own program's source if you share it, so the app says that in one plain sentence.
