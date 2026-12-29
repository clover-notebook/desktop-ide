The first version of the Clover Notebook app for Windows, macOS and Linux. It is free, open source and made in Rust.

**This is a preview.** It was tested by hand on Linux only. On Windows and macOS, automatic tests build, install and run it, but no person has used it there yet. Please [tell us what goes wrong](https://github.com/clover-notebook/desktop-ide/issues).

![The app with a C++ project and its program in the terminal](https://raw.githubusercontent.com/clover-notebook/desktop-ide/v0.1.0/docs/pictures/app-dark.webp)

## Which file

| System | File |
| --- | --- |
| Windows 10 or 11 | `clover-notebook-0.1.0-windows-x64-setup.exe` |
| macOS 12 or newer, Apple and Intel | the `.dmg` |
| Ubuntu, Debian and similar | the `.deb` |
| Fedora, openSUSE | the `.rpm` |
| Other Linux systems | the `.tar.xz` |

**It isn't signed yet**, so your system warns when you open it. Windows: *More info*, then *Run anyway*. macOS: *System Settings > Privacy & Security > Open Anyway*, or *System Preferences > Security & Privacy* on macOS 12. If Smart App Control of Windows is on, it blocks the installer and has no exception for one program.

## What it can do

- **Write and run C and C++** from C90 to C23 and C++98 to C++26. The compiler and the debugger are ready as soon as the app is installed. On Linux, they are packages of your system that are installed with the app. macOS asks for your password before the first debugging after you signed in, as it does for every debugger that isn't from Apple.
- **Notebooks** with charts, pictures and sound, the same files as on [ide.clover-notebook.net](https://ide.clover-notebook.net).
- **A debugger that draws the memory** of your program at each step, with tests, coverage, a profiler and checks for memory mistakes.
- **Projects** with CMake, Make or Meson, or with nothing at all: it finds the source files by itself. CMake and Ninja come with the app.
- **Libraries with one button**, such as raylib, SQLite and Dear ImGui, also in CMake projects.
- **Code as blocks**, which you can drag and change, and **a map** of what calls what. Both follow your text.
- **Git and GitHub**: sign in once, pick a repository from a list, with the history as a graph, changes marked in the code, and conflicts solved side by side.
- **Help while you write**: completion, rename, new functions from selected code, moving code to other files, advice, spelling in comments, and a search for mistakes on every way through a program.
- **Printing** with four designs, as a PDF, a web page or pictures.
- **The same files and settings on several computers**, through a private repository of yours on GitHub.
- **Eleven languages**, also Arabic from right to left: English, French, Spanish, Italian, German, Portuguese, Russian, Chinese, Japanese and Korean are the others.
- 13 themes, liquid glass, Vim keys, your own shortcuts. All of it can be turned off.

If Windows blocks the programs that you make, the **safe box** in the menu beside Run still runs most of them.

## Not there yet

- No native speaker has checked the ten translations yet.
- On a Mac, Git and Make still come from Apple's Command Line Tools, which the app offers to install. Programs that use Cocoa or Metal directly need Xcode. Everything else works without both.
- Updates: the app says when there is a new version, and you install it by hand.

[The plan with everything that comes next](https://github.com/clover-notebook/desktop-ide/blob/main/docs/book/2-features.md)
