The third version of the Clover Notebook app for Windows, macOS and Linux. It is free, open source and made in Rust.

**This is a preview.** It was tried by hand mostly on Linux, and only briefly on a Mac. On Windows and macOS, automatic tests build, install and run it. Please [tell us what goes wrong](https://github.com/clover-notebook/desktop-ide/issues).

![A program measured before and after a change, with a time for each round](https://raw.githubusercontent.com/clover-notebook/desktop-ide/v0.3.0/docs/pictures/speed.webp)

## New since 0.2

- **Everything works without the mouse.** `Ctrl` `F6` goes from one part of the window to the next, and Tab from button to button. **Screen readers** know the whole window and say suggestions, mistakes and what a program prints.
- **Visual Studio joins in**: the app finds it, uses its libraries and builds CMake projects that ask for its compiler.
- **The compilers in WSL** too: build, run and debug in the Linux on your Windows computer.
- **Is it really faster?** Measure a program before and after a change, and compare the four levels of optimization.
- **Deleted by mistake?** Bring back any file that you saved in the app, whoever deleted it.
- **Eight more libraries with one button**: curses, FreeGLUT, GSL, LibTomMath, LMDB, MD4C, nanoflann and Recast. That makes 112.
- **Your enums learn their names**: the app writes the functions that turn each value into text and back.
- **Your private repositories on GitHub** can be libraries, and changes inside of Git submodules show in the code.
- **The function you are in stays at the top** while you scroll through it.
- **Nothing gets lost**: when a file changed while the app was closed, you choose between it and your unsaved text. When new commits or another program changed the same lines as you, the app asks whether to take that version, see the conflict, or ignore it for now. A version that is replaced stays in the history of the file.
- Very large projects open with much less memory, a click on a file name in the terminal opens it also when a build tool wrote it, and one Undo takes back a whole macro.

## Which file

| System                             | File                                          |
| ---------------------------------- | --------------------------------------------- |
| Windows 10 or 11                   | `clover-notebook-0.3.0-windows-x64-setup.exe` |
| macOS 12 or newer, Apple and Intel | the `.dmg`                                    |
| Ubuntu, Debian and similar         | the `.deb`                                    |
| Fedora, openSUSE                   | the `.rpm`                                    |
| Other Linux systems                | the `.tar.xz`                                 |

**It isn't signed yet**, so your system warns when you open it. Windows: _More info_, then _Run anyway_. macOS: _System Settings > Privacy & Security > Open Anyway_, or _System Preferences > Security & Privacy_ on macOS 12. If Smart App Control of Windows is on, it blocks the installer and has no exception for one program.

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
- On a Mac, Make still comes from Apple's Command Line Tools, which the app offers to install. Programs that use Cocoa or Metal directly need Xcode. Everything else works without both.
- On a Mac, a C++ program can crash at its start when an object outside of functions uses `std::cout` in its constructor. The next version corrects this.
- Updates: the app says when there is a new version and downloads it with one click. You start its installer yourself.

[The plan with everything that comes next](https://github.com/clover-notebook/desktop-ide/blob/main/docs/book/2-features.md)
