# 2. Features by version

Each version must be stable and useful alone before the next one starts. Where a feature comes from: **W** web IDE, **V** VS Code, **C** CLion, **N** new.

The web IDE keeps growing. This list follows it as it was on 27 December 2026, and whatever it gains is added here.

## 0.1 Write and run

The base has to be excellent, because everything stands on it.

Version 0.1 is out since 29 December 2026, as a preview. **State** says what the app has. It was tried by hand on Linux only. On Windows and macOS, automatic tests build and run programs, but nobody has used the window yet.

| Feature                                                                                                                                | From  | State |
| -------------------------------------------------------------------------------------------------------------------------------------- | ----- | ----- |
| Installers for Windows, macOS and Linux, made and tried on GitHub. They aren't signed yet                                              | N     | done  |
| Says when a new version is out, and opens its page                                                                                     | V C   | done  |
| Editor: very long files, many cursors, folding, bracket pairs, indentation, find and replace with patterns                             | W V C | done  |
| Vim keys, off at first: modes, motions, registers, macros and the line after a colon, in files and cells                               | V C   | done  |
| Block selection, by dragging with Alt                                                                                                  | V C   | done  |
| Colors for C, C++, CMake, Make, JSON, Markdown and other common files                                                                  | W V   | done  |
| Tabs, side-by-side editors, breadcrumbs, minimap (notebooks too), focus view, zoom, back and forward, from source to header            | W V C | done  |
| Files panel: folders, drag and drop, changes made outside the app                                                                      | W V   | done  |
| Moving or renaming a file also changes the `#include` lines, the project file, CMake files and Makefiles that name it                  | W C   | done  |
| The included compiler: C90 to C23, C++98 to C++26, warning levels in plain words, sanitizers                                           | W C N | done  |
| Any other Clang or GCC of the computer, also several versions side by side                                                             | V C   | done  |
| Run, stop, build, arguments, working folder, environment variables. It finds the source files a program needs                          | W C   | done  |
| **Run with checks**: stops at a mistake with memory or arithmetic and names the line                                                   | W C   | done  |
| Several programs in one project, each with its arguments, from the same `clover-project.json` as on the web                            | W C   | done  |
| Settings for each project: standard, warnings, speed, folders, macros and options                                                      | W C   | done  |
| A real terminal with your own shell, in tabs                                                                                           | V C   | done  |
| The terminal in its own window                                                                                                         | V C   | done  |
| Find words in the output of a program, and open the files and pages that it names                                                      | V C   | done  |
| Errors in the code after a build, with a plain explanation of who blocked a program                                                    | W N   | done  |
| Mistakes shown while you type, what a name means under the pointer, corrections with one click                                         | W V C | done  |
| Code that an `#if` leaves out is paler, with the options of now                                                                        | V C   | done  |
| Macros, fields, parameters and types have colors by their meaning, also in notebooks                                                   | V C   | done  |
| Every use of the name at the cursor is marked, those that change it more strongly                                                      | V C   | done  |
| Names of parameters before values in calls: never, before numbers and texts, or always                                                 | V C   | done  |
| The safe box: run a program when Windows refuses it                                                                                    | N     | done  |
| Completion, go to definition, find references, rename across files                                                                     | W V C | done  |
| Parameter hints, formatting of a file, of some lines or when you save, in the style of the project                                     | W V C | done  |
| Search and replace in all files, and search everything with Ctrl K                                                                     | W V C | done  |
| The 13 themes, animation speed, plants and scenes                                                                                      | W     | done  |
| Project garden: files as plants that move, and grow again through the commits                                                          | new   | done  |
| Your own colors, 9 code fonts, ligatures, liquid glass with the transparency you like                                                  | W     | done  |
| The colors of any VS Code theme, found on the computer or from a file                                                                  | V     | done  |
| Automatic saving, recovery after a crash                                                                                               | W C   | done  |
| Local history of every file, with a view to compare and go back, also for deleted files                                                | W C   | done  |
| Settings with search, also as a text file. Shortcuts you can change, with VS Code and CLion sets                                       | V C   | done  |
| Start page and the source file tutorial                                                                                                | W     | done  |
| First-use setup, guided tour                                                                                                           | W     | done  |
| Warning before building or running a stranger's code                                                                                   | W V   | done  |
| New project: program, game, app with buttons, library, notebook. With tests, Git and CMake if you like                                 | C N   | done  |
| New class, or header with its source file, written like the rest of the project and added to its CMake file, Makefile or `meson.build` | C     | done  |
| CMake projects: their programs, presets, Debug and Release, mistakes, and the options of each file in the editor                       | V C   | done  |
| CMake and Ninja with one button, for computers that don't have them                                                                    | N     | done  |
| Suggestions, explanations and jumps in CMake files                                                                                     | V C   | done  |
| The same libraries in CMake projects, written into their files                                                                         | N     | done  |
| Projects with a Makefile: their programs, options, builds and mistakes. Needs GNU Make                                                 | C     | done  |
| Meson projects: their programs, Debug and Release, builds and mistakes. Needs Meson and Ninja                                          | C     | done  |
| Projects of other build tools, through their list of commands (`compile_commands.json`)                                                | V C   | done  |
| Projects of Code::Blocks and Visual Studio as they are: their programs, options and libraries of their own                             | N     | done  |
| **Popular libraries with one button**, with an example and documentation for each                                                      | N     | done  |
| Your own libraries, from a folder, a ZIP file or GitHub                                                                                | W     | done  |
| Several libraries at once, ready for every project                                                                                     | N     | done  |
| Thousands more through vcpkg, from the same search                                                                                     | V N   | done  |
| Libraries and downloaded tools in a folder of your choice, on any disk                                                                 | N     | done  |

## 0.2 Projects and libraries

| Feature                                                               | From | State |
| --------------------------------------------------------------------- | ---- | ----- |
| Open work from the web IDE, through your private repository on GitHub | N    | done  |
| The headers, libraries and compiler of Visual Studio                  | V C  | done  |
| The compilers in WSL, its CMake, Meson and Make, and its debugger     | V C  | done  |

## 0.3 Debugger

| Feature                                                                               | From  | State |
| ------------------------------------------------------------------------------------- | ----- | ----- |
| Breakpoints, also with conditions, counts and messages                                | V C   | done  |
| Breakpoints on functions and on data                                                  | V C   | done  |
| Step, run to the cursor, pause, start again                                           | V C   | done  |
| Attach to a program that already runs                                                 | V C   | done  |
| Values beside the code and under the pointer, variables, watches, changing a value    | W V C | done  |
| Call stack, threads, stopping at crashes and exceptions                               | V C   | done  |
| Containers such as `std::vector` and `std::map` shown clearly                         | V C   | done  |
| A console for questions and commands to LLDB                                          | V C   | done  |
| Registers                                                                             | V C   | done  |
| Memory and disassembly                                                                | V C   | done  |
| The memory as a drawing, with every step of a run and a timeline to go back and forth | W     | done  |
| Class layout: size, gaps and offsets, and an order that needs less                    | C     | done  |

## 0.4 Git and GitHub

The app uses the Git of the computer, as VS Code and CLion do. Without one, it downloads one with a click.

| Feature                                                                          | From  | State |
| -------------------------------------------------------------------------------- | ----- | ----- |
| Commit all changes or chosen files, replace the last commit                      | W V C | done  |
| Commit a part of a file                                                          | W V C | done  |
| Undo the changes of one file or all. The history of the app keeps what was there | W V C | done  |
| Put changes aside and bring them back                                            | W V C | done  |
| Branches: switch, create, rename, delete, merge                                  | W V C | done  |
| Tags                                                                             | V C   | done  |
| Pull, also when both sides went on, and push, with any server                    | W V C | done  |
| What changed in a file since the last commit, in one or two columns              | W V C | done  |
| Changes marked in the editor. A click shows, undoes or commits one               | W V C | done  |
| Who wrote a line                                                                 | W V C | done  |
| The history as a graph, and what each commit changed                             | W V C | done  |
| New branch from a commit, bring its change here, undo it, take back the last one | V C   | done  |
| Tidy up commits before pushing: order, two in one, message, leave one out        | V C   | done  |
| Conflicts: take one side, or edit the file                                       | V C   | done  |
| Conflicts solved with three versions in view                                     | V C   | done  |
| Colors in the files panel for what is new or changed                             | V C   | done  |
| Sign in to GitHub in the browser. The key stays in the system's own safe         | W V C | done  |
| Open or create a repository from a list, never an address                        | W     | done  |
| Pull requests and issues: read, review, open, merge                              | V C   | done  |
| Worktrees and submodules                                                         | V C   | done  |
| Sync workspaces and settings between computers, through your private repository  | W V   | done  |

## 0.5 Notebooks

| Feature                                                          | From | State |
| ---------------------------------------------------------------- | ---- | ----- |
| `.ccnb` and `.cppcnb`, the same files as on the web              | W    | done  |
| Free and Top to bottom, declarations, notes, chapters that close | W    | done  |
| Input for a cell, find and replace in all cells                  | W    | done  |
| Notebooks that use the project's code and libraries              | N    | done  |
| Cells in the search and replace of the whole project             | W V  | done  |
| Formulas and diagrams in notes                                   | W    | done  |
| Charts, pictures and sound from a cell                           | W    | done  |
| Charts, pictures and sound from any other program                | W    | done  |
| Completion, Rename and Go to definition in cells                 | W V  | done  |
| Debug a cell                                                     | V    | done  |
| Export to PDF, web page or source file                           | W V  | done  |
| The notebook tutorial                                            | W    | done  |

## 0.6 Tests and quality

| Feature                                                                                       | From  | State |
| --------------------------------------------------------------------------------------------- | ----- | ----- |
| Tests panel: GoogleTest, Catch2, doctest, Boost.Test, Unity and programs                      | W V C | done  |
| A button beside each test in the code, which then says how it went                            | V C   | done  |
| Tests that a CMake or Meson project lists itself                                              | V C   | done  |
| New test, for the code in front, in the framework that the project uses                       | C     | done  |
| Inputs for a program, with what it has to print                                               | new   | done  |
| Coverage in the editor, for programs, tests and notebooks                                     | W V C | done  |
| Profiler, with flame graph                                                                    | W C   | done  |
| Speed of a program before and after a change, and at every optimization                       | C     | done  |
| Profiler for memory: who asks for it, the peak, leaks, and a curve over time                  | V C   | done  |
| Memory mistakes, races and undefined behavior, shown at the right line                        | C     | done  |
| Clang-Tidy checks with quick fixes, and a check of the whole project                          | V C   | done  |
| The slow Clang-Tidy checks, which follow every way through a program                          | V C   | done  |
| Extract a function or a variable, inline one, create missing functions                        | V C   | done  |
| Constructor, getters, setters, comparisons and printing for a class or structure              | C     | done  |
| Names of an enum as texts and back, and a list of its values                                  | C     | done  |
| Change the parameters of a function everywhere it is used                                     | V C   | done  |
| Move code between files                                                                       | V C   | done  |
| Tidy up the includes of a file                                                                | V C   | done  |
| Outline of a file, going to any name in it or in the project                                  | W V C | done  |
| Call and type hierarchies, includes of a file                                                 | W V C | done  |
| To do panel: comments with TODO, FIXME and BUG                                                | W C   | done  |
| Colors in the code are shown, and changed in a window with sliders                            | V C   | done  |
| Hidden and misleading characters show, and one click corrects them                            | V C   | done  |
| Numbers in other forms, and the bytes of a text, under the mouse                              | V     | done  |
| What the usual functions of C do and what to watch out for, under the mouse, in your language |       | done  |
| Words behind a value, such as `list.for`                                                      | C     | done  |
| Machine code of a file beside its text, at every speed, without running it                    | N     | done  |
| Functions that nothing uses                                                                   | C     | done  |
| Code map: a drawing of what calls and uses what, for files, notebooks and projects            | W C   | done  |
| Visual editor: C and C++ as blocks, which change the text at once                             | W C   | done  |
| Result of macros and `constexpr`, step by step                                                | C     | done  |

## 0.7 Every file and every language

| Feature                                                                    | From |
| -------------------------------------------------------------------------- | ---- |
| Viewers for PDF, pictures, Markdown, JSON, CSV and bytes. Done             | W V  |
| Designs for printed code, with borders, titles and a first page. Done      | W    |
| Projects as one ZIP file, links that open code: done                       | W    |
| A program packed for others, with its files and libraries. Done            | N    |
| The interface in the 11 languages of the web IDE, also right to left. Done | W    |
| Spelling in comments, Doxygen comments and preview. Done                   | V C  |
| Bookmarks with notes. Done                                                 | V C  |
| Compare any two files or folders, or a file with what you copied. Done     | V C  |
| Snippets, also your own and those of VS Code. Done                         | V C  |
| Find next without the bar, the cursor stays at the match. Done             | V C  |
| Macros of keys. Done                                                       | V C  |
| Tasks you define, before or after a build. Done                            | V C  |
| Selection menu: grow it, select what is alike, sort, join, comments. Done  | V C  |
| Finish the line: its brackets, semicolon or braces with one key. Done      | C    |
| Numbers of a project: lines of code, comments, the largest files. Done     | N    |
| The same file twice side by side, with one Undo for both. Done             | V C  |
| First lines of functions, classes and loops stay at the top. Done          | V C  |
| Pinned tabs, and folders in tabs with the same name. Done                  | V C  |
| Go to types and implementations, definitions in place. Done                | V C  |
| What you copied earlier, to paste again. Done                              | C    |
| `clover` in a terminal: builds, runs and tests without the window. Done    | N    |
| `.editorconfig` files. Done                                                | V C  |
| A line after the column where lines should end. Done                       | V C  |

## 0.8 and 0.9 Make it solid

No large features. Screen readers and keyboard for everything (done), huge projects (done), slow computers, old computers, translations, security review, and what people report.

## 1.0

Everything the web IDE has, and a tool someone can use every day instead of CLion for a normal desktop project in C or C++.

## After 1.0

| Feature                                                                                                                                                                         | From |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---- |
| **Extensions that can change the whole app**, kept apart from your files unless you allow it. The app is prepared for them from 0.1 ([chapter 5](5-architecture.md#extensions)) | V C  |
| Work on another computer, in WSL or in a container                                                                                                                              | V C  |
| Arduino and other small boards, as something that people install when they want it, like a library                                                                              | V C  |
| Writing live in the same file with several people                                                                                                                               | V C  |
| CUDA and other special languages                                                                                                                                                | V C  |

**"All of VS Code"** is honest only with extensions. VS Code itself is small, and most of what people love in it comes from its thousands of extensions, which are made for a web browser and can't run in a Rust app. We bring what C and C++ need ourselves, and our own extensions open the rest.

**AI assistants** are now a large part of VS Code and CLion. They are left out on purpose for now, since an IDE for AI agents is a separate idea. They could come as an extension.

## What the desktop gives that a browser can't

Full speed and all processor cores, real windows for games, real threads, the network, any library, a true debugger, files that are simply on your disk, no memory limit of a tab.
