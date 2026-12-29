# Clover Notebook on a Mac

**[Download for Mac](https://clover-notebook.net/get.html#desktop)**: the `.dmg`, for Apple and Intel processors. For macOS 12 or newer.

## Install it

1. Open the file and drag Clover Notebook into **Applications**.
2. Open it. macOS refuses the first time, because the app isn’t signed yet.
3. Choose **System Settings > Privacy & Security > Open Anyway**. On macOS 12, it’s **System Preferences > Security & Privacy**.
4. Open a folder or make a new project, and press **Run**.

## What’s special here

- **No Xcode needed.** The compiler, the debugger, CMake and Ninja come with the app. [How we did that](book/3-compiler-and-libraries.md#macos)
- **macOS asks for your password** before the first debugging after you signed in, as it does for every debugger that isn’t from Apple.
- **Git and Make** still come from Apple’s Command Line Tools, which the app offers to install.
- **Programs that use Cocoa or Metal directly** need Xcode.

## Update it

The app tells you about a new version. Download it and drag it into **Applications** again.

---

[Windows](windows.md) · [Mac](mac.md) · [Linux](linux.md) · [Back to the start](../README.md)
