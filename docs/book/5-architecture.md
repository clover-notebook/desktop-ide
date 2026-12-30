# 5. How it is built

## The toolkit that draws the window

This is the hardest choice to change later, so we compared them and tried one.

| Toolkit                                                                                      | Good                                                                                                                                  | Bad for us                                                                                                                                                                      |
| -------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **[GPUI](https://crates.io/crates/gpui) with [GPUI Kit](https://crates.io/crates/gpui-kit)** | Made for a code editor (Zed). Very fast. Kit has an editor, docking panels, tables, right-to-left text and support for screen readers | Young. Its interface can still change. No glass effect of its own                                                                                                               |
| [Iced](https://crates.io/crates/iced)                                                        | MIT, clean                                                                                                                            | No code editor or docking of this level. Screen readers not finished                                                                                                            |
| [egui](https://crates.io/crates/eframe)                                                      | Simple, MIT or Apache                                                                                                                 | Made for tools and games, hard to make look premium                                                                                                                             |
| [Slint](https://crates.io/crates/slint)                                                      | Mature                                                                                                                                | GPL, paid, or a special license                                                                                                                                                 |
| [Floem](https://crates.io/crates/floem)                                                      | MIT, made for an editor                                                                                                               | No release since November 2024                                                                                                                                                  |
| [Tauri](https://crates.io/crates/tauri)                                                      | Would reuse most of our web IDE                                                                                                       | A web page in a window. It uses a different browser on each system, and one IDE [left it for that reason](https://dev.to/brendonovich/moving-opencode-desktop-to-electron-4hip) |

**Decided on 26 December 2026: GPUI.** To limit the risk, only one part of our code may use it directly, and we stay on one tested version until we choose to move.

### What the experiment showed

A throwaway app drew all the pictures in this book.

| Question                  | Result on Linux                                                                                     |
| ------------------------- | --------------------------------------------------------------------------------------------------- |
| Can it draw liquid glass? | **Yes**, with our own addition of one shader. It is now in all three graphics systems, see `vendor` |
| Time to a drawn window    | **0.13 to 0.17 s** over 80 starts, without a graphics card                                          |
| Crashes while starting    | None in those 80                                                                                    |
| Size                      | 36 MB, without the compiler                                                                         |
| Memory                    | 200 MB, high because the processor also did the work of a graphics card                             |
| Parts pulled in           | About 690 Rust packages, counting those for other uses                                              |

Not tried: Windows, macOS, a real graphics card, very long files, typing. A real app does more, so expect a slower start. Our goal is under one second.

The number of packages is far from "only the most needed ones". Nearly all come with the window toolkit, which handles three graphics systems, fonts and input on three systems. Writing that ourselves would take years and be less stable. Everything above it, we choose one by one.

## Our own parts

Each is separate and has its own tests. Only `app` knows about windows.

| Part        | Job                                                                                              | Since |
| ----------- | ------------------------------------------------------------------------------------------------ | ----- |
| `workspace` | Files, folders, watching changes, saving safely, recovery, local history, search in files, ZIP   | 0.1   |
| `toolchain` | The included compiler, other compilers, options, building                                        | 0.1   |
| `run`       | Starting programs, terminal, who blocked a program                                               | 0.1   |
| `safe-box`  | The program that compiles and runs WebAssembly where Windows blocks new programs                 | 0.1   |
| `project`   | `clover-project.json`: the programs of a project, how they are built, tasks                      | 0.1   |
| `templates` | The files that a new project starts with, and new classes and headers                            | 0.1   |
| `cmake`     | Runs CMake: what a project builds, its presets, mistakes and builds                              | 0.1   |
| `make`      | Asks Make what a Makefile builds, and lets it build                                              | 0.1   |
| `meson`     | Asks Meson what a project builds, and lets Ninja build it                                        | 0.1   |
| `ides`      | Reads the projects of Code::Blocks and Visual Studio, which the app builds itself                | 0.2   |
| `settings`  | Settings, themes, shortcuts, and the list of everything the app can do                           | 0.1   |
| `comments`  | Spelling in comments and Markdown, and comments for Doxygen                                      | 0.7   |
| `pdf`       | Draws PDF files and reads their text, links and chapters                                         | 0.7   |
| `app`       | The window: editor, panels, buttons, ASCII scenes. It puts everything together                   | 0.1   |
| `words`     | The texts of the app in every language                                                           | 0.7   |
| `language`  | Talks to clangd                                                                                  | 0.1   |
| `debug`     | Talks to LLDB: breakpoints, steps, values                                                        | 0.3   |
| `wire`      | The form of the messages that clangd and LLDB share                                              | 0.3   |
| `git`       | Runs the Git of the computer: changes, commits, branches, servers                                | 0.4   |
| `github`    | Talks to GitHub: signing in, repositories, pull requests, issues                                 | 0.4   |
| `sync`      | Keeps folders and settings the same on several computers                                         | 0.4   |
| `together`  | Several people write in the same files, encrypted from computer to computer                      | 0.4   |
| `cells`     | Notebooks: their file, the program made of the cells, running it, charts, pictures and sound     | 0.5   |
| `tests`     | Finds tests in the code, runs them and reads the results                                         | 0.6   |
| `values`    | Colors, numbers and texts in code: what they are, and writing another color                      | 0.2   |
| `snippets`  | Pieces of code that a short word writes, their places to fill in, and files of VS Code with them | 0.7   |
| `coverage`  | Finds out which lines of a program ran, with the tools of Clang or GCC                           | 0.6   |
| `profile`   | Measures where a program spends its time, and finds the functions and lines                      | 0.6   |
| `libraries` | The list of libraries, downloading, checking and building them                                   | 0.1   |
| `vcpkg`     | Gets the list of vcpkg, builds libraries with it and says what a program needs of them           | 0.2   |
| `web`       | Downloads from the internet: GitHub, the libraries, CMake                                        | 0.1   |

The text itself, with undo, many cursors and very long files, is the editor of [GPUI Kit](https://crates.io/crates/gpui-kit), and colors come from Tree-sitter. The terminal uses [portable-pty](https://crates.io/crates/portable-pty) to start programs and [alacritty_terminal](https://crates.io/crates/alacritty_terminal) for the screen.

clangd and LLDB run as separate programs and speak standard protocols (LSP and DAP). If one crashes, the app restarts it and your work isn't touched. IDEs for other languages can later share everything except the parts for C and C++.

## Extensions

They come after 1.0, but the place for them is made at the start. Every command, panel, theme, language and setting is registered in one list, ours included. An extension will add to the same list, so it can change the whole app, not only a corner of it.

Extensions will be WebAssembly, as in [Zed](https://zed.dev/docs/extensions). They can be written in several languages, work on every system, and can't touch files or the internet until the person allows it.

## Stability

- **No lost work.** A file is written beside the old one, then swapped. Unsaved text is kept every moment.
- **Tested on Linux** at every change and on Windows every night, on all three systems before a release, also by a robot that clicks through the real app and compares pictures.
- **Broken input on purpose**: damaged files, huge files, full disk, no internet, compiler that hangs.
- **Rust without `unsafe`** in our parts, except in small, reviewed places.
- **Updates that can go back.** The last version stays until the new one has started well.
- **No tracking.** A crash report is shown first and sent only with a yes.

## Shared with the web IDE

The notebook format, the themes, translations, ASCII scenes, library examples and our C libraries are the same files. The TypeScript code itself can't be reused in Rust, but its tests can: the same notebook must give the same result in both.
