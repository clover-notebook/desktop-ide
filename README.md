# Clover Notebook for the desktop

A free, open source IDE for C and C++, made in Rust for Windows, macOS and Linux. The compiler, the debugger, notebooks and libraries come with it.

**[Download version 0.1](https://clover-notebook.net/get.html#desktop)**, the first preview, or see [all releases](https://github.com/clover-notebook/desktop-ide/releases). Clover Notebook also runs in your browser: [ide.clover-notebook.net](https://ide.clover-notebook.net).

![The app with a C++ project, its files, and the program running in the terminal below](docs/pictures/app-dark.webp)

## Install it

| System                             | File             |
| ---------------------------------- | ---------------- |
| Windows 10 or 11                   | the `-setup.exe` |
| macOS 12 or newer, Apple and Intel | the `.dmg`       |
| Ubuntu, Debian and similar         | the `.deb`       |
| Fedora, openSUSE                   | the `.rpm`       |
| Other Linux systems                | the `.tar.xz`    |

Then open a folder or make a new project, and press Run. The compiler and the debugger are ready.

**It is a preview.** It was tested by hand on Linux only. On Windows and macOS, automatic tests build, install and run it. It isn't signed yet, so your system warns at the first start, and [the download page](https://clover-notebook.net/get.html#desktop) says what to do then. Please [tell us what goes wrong](https://github.com/clover-notebook/desktop-ide/issues).

## What it can do

- **C90 to C23 and C++98 to C++26**, with completion, rename and corrections while you write.
- **Notebooks** with charts, pictures and sound, the same files as in the browser.
- **A debugger that draws the memory** of your program, with tests, coverage, a profiler and checks for memory mistakes.
- **Projects** with CMake, Make or Meson, or with nothing at all: it finds the source files by itself.
- **Libraries with one button**, such as raylib, SQLite and Dear ImGui.
- **Git and GitHub**, code as blocks, a map of your code, printing, Vim keys and eleven languages.

**[Read the book of the app →](docs/book/README.md)** It has every feature by version, how each screen looks, how the app is built and what we can't promise.

## Build it yourself

You need [Rust](https://rustup.rs) and Clang or GCC, because only the installers bring a compiler. Linux also needs the packages listed in [AGENTS.md](AGENTS.md#set-up-and-check).

```sh
cargo run --release -p clover-notebook
```

License: [MIT](LICENSE).
