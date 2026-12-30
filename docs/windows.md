# Clover Notebook on Windows

**[Download for Windows](https://clover-notebook.net/get.html#desktop)**: the file that ends in `-setup.exe`. For Windows 10 or 11, 64-bit.

## Install it

1. Open the file. It needs no administrator.
2. Windows warns you, because the app isn’t signed yet. Choose **More info**, then **Run anyway**.
3. Open a folder or make a new project, and press **Run**.

If Smart App Control is on, it blocks the installer, and it has no exception for a single program. [What you can do then](book/4-windows-blocking.md#turning-smart-app-control-off)

## What’s special here

- **No Visual Studio needed.** The compiler, the debugger, CMake and Ninja come with the app.
- **When Windows blocks your own program,** you aren’t stuck. The app says who blocked it, and the **safe box** still runs most programs that work in a terminal. [How it works](book/4-windows-blocking.md)
- **Accents and signs of every language** show as you wrote them in the terminal, from Windows 11 24H2 on. Older versions show some of them wrong, as in every other terminal with their usual settings.
- **Libraries built with Visual Studio** need its own headers and libraries. If it is installed with its tools for C++, choose **Clang with Visual Studio** in the menu beside Run.
- **Compilers in WSL** are found by themselves, once one is installed there, such as with `sudo apt install g++`. Programs then run in that Linux. Projects of CMake, Meson and Make are built with the tools there, which `sudo apt install cmake ninja-build meson make` gets. The debugger needs the one of that Linux: `sudo apt install lldb`.

## Update or remove it

The app tells you about a new version. Install it over the old one. Removing the app leaves your projects and settings.

---

[Windows](windows.md) · [Mac](mac.md) · [Linux](linux.md) · [Back to the start](../README.md)
