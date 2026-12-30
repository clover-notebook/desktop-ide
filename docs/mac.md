# Clover Notebook on a Mac

**[Download for Mac](https://clover-notebook.net/get.html#desktop)**: the `.dmg`, for Apple and Intel processors. For macOS 12 or newer.

## Install it

1. Open the file and drag Clover Notebook into **Applications**. Don’t start it from the window of the `.dmg`.
2. In **Applications**, hold Control, click Clover Notebook and choose **Open**. macOS warns you, because the app isn’t signed by Apple yet, not because it found something. Click **Open** once more.
3. Is there no **Open** button? Close the warning, go to **System Settings > Privacy & Security** and click **Open Anyway**. On macOS 12, it’s **System Preferences > Security & Privacy**. You only do this once.
4. Open a folder or make a new project, and press **Run**.

## What’s special here

- **No Xcode needed.** The compiler, the debugger, CMake and Ninja come with the app. [How we did that](book/3-compiler-and-libraries.md#macos)
- **macOS asks for your password** before the first debugging after you signed in, as it does for every debugger that isn’t from Apple.
- **Make** still comes from Apple’s Command Line Tools, which the app offers to install. Git comes with one click when it is missing.
- **Programs that use Cocoa or Metal directly** need Xcode.

## Update it

The app tells you about a new version. Download it and drag it into **Applications** again.

---

[Windows](windows.md) · [Mac](mac.md) · [Linux](linux.md) · [Back to the start](../README.md)
