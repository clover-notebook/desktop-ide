# Clover Notebook on Linux

**[Download for Linux](https://clover-notebook.net/get.html#desktop)**, for a system from 2022 or newer with a 64-bit Intel or AMD processor:

| Your system                | The file      |
| -------------------------- | ------------- |
| Ubuntu, Debian and similar | the `.deb`    |
| Fedora, openSUSE           | the `.rpm`    |
| Any other                  | the `.tar.xz` |

## Install it

- **`.deb` or `.rpm`:** open it with your software center, or install it in a terminal, such as `sudo apt install ./clover-notebook-*.deb` or `sudo dnf install ./clover-notebook-*.rpm`.
- **`.tar.xz`:** unpack it and run `./install.sh`. It adds the app to your menu, only for you.

Then open a folder or make a new project, and press **Run**.

## What’s special here

- **The compiler and the debugger are those of your system.** They are installed together with the app, get your system’s security updates and find every library of your package manager. [Why](book/3-compiler-and-libraries.md#linux)
- **CMake and Ninja** are recommended packages. If you have none, the app offers to download them.
- **The window is drawn with Vulkan.** Almost every graphics card from the last ten years has it. For an older one, `mesa-vulkan-drivers` draws with the processor instead.
- **This is where the app was tried by hand,** so expect the fewest surprises.

## Update or remove it

The app tells you about a new version, and you install it like the first one. With the `.tar.xz`, `./install.sh --remove` takes the app away and leaves your settings and projects.

---

[Windows](windows.md) · [Mac](mac.md) · [Linux](linux.md) · [Back to the start](../README.md)
