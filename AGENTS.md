# Working on the Clover Notebook desktop app

These are the instructions for every AI working in this repository, whichever tool you run in. Human contributors can follow them too.

Celeste owns the project and makes the product decisions. If Celeste's request conflicts with this file, follow the request. If this file or the book describes the code incorrectly, trust the code and correct the text in the same pull request.

## The rules that matter most

1. **Work on a branch and open a pull request**, one for each feature or fix.
2. **Merge your own pull request only if Celeste has allowed it, and only when every check is green, except those of the Mac.** Claude has this permission. Ask first about anything bigger, such as another toolkit, a new storage format or a large dependency. Never merge someone else's.
3. **Never lose a user's work.** Save through `clover_workspace::save`, and keep unsaved text with `recovery`.
4. **Never claim something works unless you ran it.** Say which systems you tried and which you didn't.
5. **Do what was asked, completely, and nothing unrelated.** Report other problems instead of mixing them in.

## What this is

A free, open source (MIT) IDE for C, C++ and notebooks on Windows, macOS and Linux, written in Rust. It should feel like CLion or VS Code with the compiler already inside. It is for people building real programs and **not a learning product**. [The book](docs/book/README.md) has the plan: screens, features by version, the compiler, blocked programs, architecture and licenses. Read the chapter about your work first.

The web IDE is [website-ide](https://github.com/clover-notebook/website-ide). Both share themes, file formats and behavior, so look there before you design something that it already has.

## Set up and check

Rust comes from [rustup](https://rustup.rs). `rust-toolchain.toml` picks the version. Tests build real programs, so they also need `clang` or `gcc`.

```sh
cargo test --workspace            # all tests
cargo clippy --workspace --all-targets
cargo fmt --all
cargo deny check licenses bans sources
```

On Linux the window and the sound need `sudo apt install libfontconfig-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libasound2-dev mesa-vulkan-drivers`, or what these are called elsewhere. Libraries that open a window also need `libx11-dev libxrandr-dev libxinerama-dev libxcursor-dev libxi-dev libgl-dev`.

`cargo run -p clover-notebook -- folder` opens the app. Set `CLOVER_NOTEBOOK_HOME` to an empty folder first, so that your tests don't touch the settings and unsaved text of your own app. Without a screen, use `Xvfb :11 -noreset`, `GPUI_X11_SCALE_FACTOR=2` and `xdotool`, and look at the screenshots.

For every pull request, GitHub runs all of these on Linux and checks that the code compiles for Windows (`checks.yml`). `every-system.yml` has the slow ones: the tests on Windows, the installers, the libraries and the test frameworks. It runs at night when `main` changed, by hand, and for pull requests with the label **every system**. `mac.yml` runs the tests on a Mac for every pull request, and the rest for those with the label. GitHub often has no free Mac, so a pull request can be merged without it once everything else is green. Look at it afterwards, and fix what failed there in a pull request of its own. Give a bigger feature that label, and everything that behaves differently on each system, such as processes, paths and the debugger. A failure at night comes before new work, and before a release everything has to pass. The tests on Windows use the compiler that the app includes, which `scripts/toolchain.sh` downloads. Set `CLOVER_TOOLCHAIN` to its folder to test with it.

`.github/workflows/installers.yml` makes the installers for the three systems with what is in `packaging/`. It installs each and runs a program in it (`try.ps1`, `try.sh`). It runs with the slow checks, or by hand. Its page keeps the installers and pictures of the window. **Publishing one needs Celeste's yes.** The packages for Linux can be tried here too, in a container with a fresh system, as the workflow does.

**To prepare a release:** set the version in `Cargo.toml`, write its text in `packaging/release.md`, merge both and start **Every system** and **Mac** and wait until both are green for that commit of `main`. Celeste then starts `release.yml`, which puts the text and the installers of those runs into a draft, and presses Publish. Never start it yourself. Its tag is `v` and three numbers.

## Find your way around

| Part               | Responsibility                                                                                |
| ------------------ | --------------------------------------------------------------------------------------------- |
| `crates/workspace` | Files: text formats, safe saving, recovery, local history, comparing, search, trash, watching, ZIP files |
| `crates/toolchain` | Finds compilers, turns choices into options, finds the source files of a program, diagnostics |
| `crates/run`       | Terminals, how programs end, who blocked one                                                  |
| `crates/cells`     | Notebooks: their file, one program made of the cells, running it and what it needs for that   |
| `crates/markdown`  | Formulas and diagrams of Markdown texts as SVG pictures, names of headings, notes and warnings |
| `crates/formats`   | Reads JSON as a tree, CSV as a table, exactly as they are written, and any file as bytes      |
| `crates/pdf`       | Draws the pages of PDF files, and reads their text, links and chapters                        |
| `crates/page`      | Notebooks, Markdown and code as one web page with everything inside, also for printing        |
| `crates/print`     | Code on pages with a design: divides it into pages and makes a PDF or a web page of them      |
| `crates/language`  | Talks to clangd: starts it, asks it, turns its answers into ours                              |
| `crates/snippets`  | Snippets: the ones we have, their form, their places to fill in, files of VS Code with them   |
| `crates/vim`       | What each key of Vim does with a text, without an editor                                      |
| `crates/debug`     | Talks to LLDB: finds it, breakpoints, steps, values, which values belong beside a line, the memory as a drawing |
| `crates/tests`     | Finds the tests in the code, runs their programs and reads the results                        |
| `crates/coverage`  | Finds out which lines of a program ran, with the tools of Clang or GCC                        |
| `crates/profile`   | Measures where a program spends its time, and finds the functions and lines                   |
| `crates/git`       | Runs the Git of the computer: what changed, commits, branches, servers                        |
| `crates/github`    | Talks to GitHub: signing in, the account, repositories, pull requests, issues                 |
| `crates/sync`      | Keeps folders and settings the same on several computers, through a private repository        |
| `crates/libraries` | The libraries that people add with one button: the list, downloading and building them        |
| `crates/web`       | Downloads from the internet: GitHub, the libraries, CMake                                     |
| `crates/wire`      | The form of the messages that clangd and LLDB share                                           |
| `crates/safe-box`  | The program `clover-box`: compiles and runs WebAssembly where Windows blocks new programs     |
| `crates/project`   | `clover-project.json`, the same file as in the web IDE                                        |
| `crates/templates` | The files that a new project starts with, and new classes and headers                         |
| `crates/cmake`     | Runs CMake: which programs a project has, how each file is compiled, builds, mistakes. Helps to write its files |
| `crates/blocks`    | Reads C and C++ as nested blocks, and turns a change of a block into a new text               |
| `crates/comments`  | Spelling in comments and Markdown, and comments for Doxygen: their commands, templates, preview |
| `crates/map`       | Reads which functions the code has and what calls what, and arranges them as a drawing        |
| `crates/words`     | The texts of the app in every language: the catalogs, the plural forms, the language in use  |
| `crates/make`      | Finds out what a Makefile builds, with which options, and lets Make build it                  |
| `crates/meson`     | Reads what a Meson project builds, and builds it with Ninja                                   |
| `crates/settings`  | Settings and their file, themes, the list of commands, shortcuts                              |
| `crates/app`       | The window, made with GPUI Kit: editor, panels, terminal, start page, settings page           |

Only `app` knows anything about windows, so every other part can be tested alone. Keep it that way.

**How a program is built:** `build.rs` compiles the file to run and reads which names the object file still needs. `outline.rs` finds the source files that could define them without compiling, and only those are compiled and checked. So nobody has to list files, and unrelated broken files don't matter. Compiled files are kept with a record of everything they were made from.

**How the Mac gets its compiler:** nothing of Xcode may be included, so `scripts/mac-toolchain.py` puts a compiler together: LLVM from conda-forge at fixed versions, Apple's open source headers, a static libc++, and lists of what macOS has instead of its libraries (`.tbd`). `clang.cfg` beside each Clang names its headers and its linker. conda has no debugger, so `scripts/mac-lldb.sh` builds LLDB, and what needs headers that we can't include, such as raylib, is compiled on GitHub by the example `for_mac` of `crates/libraries` and comes ready (`included_archive`). `.github/actions/mac-compiler` does all of it and keeps the result, and `mac-compiler.yml` tries it on both kinds of Mac after hiding Apple's tools (`scripts/hide-apple-tools.sh`). For a new version of a library in `COMPILED_FOR_MAC`, nothing else has to change. Never include a file from Xcode or the Command Line Tools.

**How the languages work:** the English text in the code is also the key of its translations, `crates/words/catalogs/*.json`. Every text that people read goes through `t("…")`, or `t!("Delete {name}?", name)` with values, `plural` for a number of things and `msg` for a constant that is translated where it is shown. Never build a sentence from pieces, because the order of words differs. Where one English word needs two translations, tell them apart with `t("Open||adjective")`, which shows "Open". Words of compilers and Git, code, names and commit messages stay in English, and so does everything written into the person's files. After a change of a text, this adds the new lines to every catalog and removes the old ones:

```sh
cargo test -p clover-words --test catalogs -- --ignored
```

Then fill in the empty lines of **every** catalog, with the words that it already uses. A test finds what is missing, and values that differ. The list of commands also finds each by its English name.

**How Arabic is arranged:** GPUI has a direction, but its `left` and `right` stay where they are. `sides.rs` in the app has `ps`, `pe`, `start`, `end`, `border_start` and others that follow the language, and `row()` in `widgets.rs` turns itself around. Use these, and `code_row()` for what is always read from the left, such as code. Text is drawn by `text()`, which also picks a font that has the letters. GPUI breaks long Arabic lines at the wrong end, so `flowing` and `in_lines` break them. Look at anything new in Arabic, and in German, which has long words.

**How compilers are found:** `find_all` in `crates/toolchain/src/compiler.rs` has the usual ones, the best first, which the tests also use. `find_others` adds those with a version in their name and the places in the settings. Compare compilers by their real files, because one often has several names.

**How a project with several programs works:** `clover-project.json` lists them, with their arguments, input and folder. The menu beside Run (`workbench/programs.rs`) chooses one, and `program_form.rs` changes its options. Without a choice, Run starts the open file. When a file moves, `Project::moved` keeps the list right, `includes.rs` beside it repairs the `#include` lines that would not find it anymore, and `builds.rs` the names in CMake files, Makefiles and `meson.build`. That one never guesses: where a name can mean several files, the person gets a warning instead. A program that reads its input from a file is started through the shell of the system (`crates/run/src/input.rs`).

**How the settings of a project work:** `Project::options` puts the choices of the project over those of the user, and everything that builds, checks or explains code asks it. Only the desktop app knows `build` in that file, while `include` and `defines` are shared with the web IDE. `project_settings.rs` is the window. A missing choice must stay missing in the file, so that it follows the user.

**How new projects are made:** `crates/templates/files` has the files themselves, with marks such as `@name@`, and `sets.rs` says which kind of project gets which. `cmake.rs` beside it writes the CMakeLists.txt, with the same versions of the libraries that the app builds itself. In the app, `project_form.rs` is the window and `workbench/new_project.rs` makes and opens the project. Tests build every choice without a warning, also in C90 and C++11. Games and apps with buttons need the network:

```sh
cargo test -p clover-templates -- --ignored
```

**How new classes and headers are made:** `code.rs` in `crates/templates` writes them. `Style` looks at the project for the endings, `#pragma once` and capitals in names, and `Folders` for where headers and sources go. `code_form.rs` in the app is the window. In a CMake project, `sources.rs` in `crates/cmake` adds the source file to the list of the program that someone chose, written like the lines around it. It doesn't run CMake, so it also works in a folder that isn't trusted, and where the list isn't clear it changes nothing.

**How CMake projects work:** `crates/cmake` runs the CMake of the computer and asks its file API what the project builds. The folder that CMake fills is always one in our cache, another for each compiler, kind and preset, for the debugger and for checks. The compiler, the build tool and our options go in as environment variables, so that the project and its presets can choose others. Reading a project already runs its code, so nothing starts before its folder is trusted. `app/src/builder.rs` reads it again when one of its files changes and has the last answer ready at once after a start. `workbench/builder.rs` decides what CMake builds: a file that belongs to none of its programs is built by the app as always. clangd gets the commands of CMake (`known` in `crates/language/src/database.rs`). A computer without CMake or Ninja gets them from PyPI (`own.rs`), at a fixed version whose archives have to match a fingerprint. Stopping sends Ninja a signal that it passes on, because it starts each compiler in a group of its own. The tests need CMake.

**How projects with a Makefile work:** nothing in a Makefile says what is a program, so `crates/make` has Make print the commands of a whole build without running them (`make -n -B -k`), and `steps.rs` reads them like a shell would. The answer is the same `Model` as for CMake, so everything in the app after that is shared (`System` in `app/src/builder.rs`). What one Makefile needs from another isn't there during such a question, so it is asked again with an empty rule for each missing file. Make has no other folder for debugging: `is_only_ours` in `workbench/builder.rs` says when the app builds the program itself, with the options that `options.rs` takes from the Makefile. GNU Make is under the GPL, so we only use the one of the computer.

**How Meson projects work:** like those of CMake, with a build folder in our cache for each compiler and kind. Meson leaves files about the project in `meson-info` there, which `answer.rs` in `crates/meson` turns into the same `Model`. Ninja builds, and lets Meson read changed files by itself. The tests need Meson and Ninja: `pip install meson ninja`. Without any of the three tools, `list.rs` in `crates/make` reads a `compile_commands.json` that another one left. It has no programs, so the app builds by itself, with these options.

**How the help in CMake files works:** `help.rs` in `crates/cmake` asks the CMake of the computer for its own documentation, so that it fits the version that builds, and turns it into short Markdown. `script.rs` reads a file as commands without running anything, also while it is unfinished, and `assist.rs` decides what can come at a place, what a word means and where it comes from. `app/src/code/build_files.rs` connects this to the editor, like `Helper` in `code.rs` does for clangd.

**How notebooks work:** the file is the one of the web IDE, which `file.rs` in `crates/cells` reads and writes. The whole text of an open notebook is this file, so saving, recovery and the history work as for every other. `plan.rs` makes one program of the cells that take part. In Free mode these are all cells that ran before, whose output is thrown away while they run again, and then the new one. What someone typed and what the clocks said is kept and given to them again (`session.rs` and `support.c`, linked into each program), so that they do the same as before. But a cell that writes a file writes it again. `run.rs` starts the program and says which cell its output belongs to. In the app, `notebook/mod.rs` has the cells and what changes them, `running.rs` what happens while they run, `finding.rs` Find and Replace, and `workbench/notebook.rs` builds them with everything of the project that they use. Only the cells near the screen are drawn, and a cell gets its editor when it is drawn first.

**How the tutorials work:** `crates/app/assets/tutorial.c` is the one for source files. The one for notebooks is one Markdown text, `crates/cells/src/tutorial.md`: blocks that start with ` ```c cell ` or ` ```c declarations ` become cells, and each heading starts new notes. A test runs all of it. Both explain Clover Notebook, not C, and name shortcuts as `{run}`, so that they are right for everyone. Their translations, in the folders `tutorial` beside them, only have the text, with an `@` for each block of code or between two comments. Change them too.

**How charts, pictures and sound of a notebook work:** `plot.h`, `picture.h` and `sound.h` are made in [clover-libraries](https://github.com/clover-notebook/clover-libraries). `scripts/clover-libraries.sh` takes them from there into `libraries/clover`, so never change them here. The app puts them in its cache folder, where every compiler looks last (`headers.rs` in `crates/toolchain`), so a header of the project with the same name wins. In a notebook they call functions of `drawings.c`, which send everything through the terminal, hidden in a sequence that no terminal shows. `recorder.rs` checks it and keeps the limits of the web IDE, `drawing.rs` makes an SVG of a chart, and `media.rs` has pictures and sounds. In the app, `chart_view.rs` and `media_view.rs` show them, and `sound.rs` plays one at a time on a thread of its own.

**How every other program draws:** its output belongs to the terminal, so `alone.c` before `drawings.c` writes into a file that `CLOVER_DRAWINGS` names, and `alone.rs` in `crates/cells` reads that while the program runs and removes it at the end. `Options::drawings` links this into each program that the app builds itself. `Plan::draw` in `workbench/run.rs` makes the file before a start, `terminal_view.rs` follows it, and `drawn_panel.rs` shows it. Tests get an empty name, so they draw nothing. Small parts that we link into programs are all built by `part.rs` in `crates/toolchain`.

**How libraries work:** each folder of `crates/libraries/catalog` is one library: `library.json` says where its official files are, how to build them and what they need, beside an example. `fetch.rs` downloads a fixed version and compares its fingerprint, and `make.rs` builds it with the compiler of the person. The result stays in the cache folder, once for each compiler. `clover-project.json` only has names and versions, and a name must be in our list, so a stranger's project can't bring a library of its own. `Ready` in `crates/toolchain` is what a build gets of a library. A program can use every one that is on the computer, noted or not: `prepare` in `own/mod.rs` finds them by the headers that it includes. In the app, `libraries.rs` knows what is there and what is being built, `library_page.rs` shows it, and `workbench/libraries.rs` changes the project and offers what a program lacks.

**How libraries get into CMake projects:** `cmake.rs` in `crates/libraries` writes a CMake file from `library.json`, which downloads and builds the library like `make.rs` does, so change both together. `uses.rs` in `crates/cmake` includes it in the main file and links it to a target, or removes it, and changes nothing where the place isn't clear. `workbench/cmake_libraries.rs` in the app does both. It only replaces or deletes files in `cmake/` that start with our line.

To add one, write its folder, let `cargo run -p clover-libraries --example note -- name` fill in the size and the fingerprint, and try it. `.github/workflows/libraries.yml` does the same on the three systems, with the slow checks:

```sh
CLOVER_LIBRARIES=name cargo test -p clover-libraries --test every_library -- --ignored --nocapture
CLOVER_LIBRARIES=name cargo test -p clover-libraries --test cmake -- --ignored --nocapture
```

**Where downloads are:** in `places::downloads()`, which is the cache folder until someone chooses another one. Anything new that is large and downloaded goes there too. `move_downloads` in `app/src/libraries.rs` moves it: `relocate.rs` in `crates/workspace` copies everything, then the app switches and saves the setting, and only then the old files go. It takes only folders that `Shelf::versions` and `own::kept` know as ours. Ask for the folder each time instead of keeping it.

**How the libraries of the person work:** `own/read.rs` in `crates/libraries` works out from the files what a library is, by the rules of `src/userLibraries/read.ts` in the web IDE. Change both together. `own/mod.rs` keeps the list in the data folder and finds the libraries whose headers a project includes. One that can't be built doesn't stop a program unless its header is missing, and then `workbench/own_libraries.rs` shows the mistakes of the library. `Ready::version` makes programs compile again when a header of a library changed, because compilers don't name such headers. This tries real ones from GitHub:

```sh
cargo test -p clover-libraries --test own -- --ignored --nocapture
```

**How the safe box works:** `clover-box` takes the options of Clang and gives them to Clang and LLD, which are WebAssembly too and run in Wasmtime. So for `crates/toolchain` it is one more `Compiler`, with `boxed` set, and every test of real builds also runs in it. `scripts/safe-box.sh` fills its folder, from fixed versions, and `support/` has what is linked into each program. The web IDE has the same compiler and libraries: update both together. Set `CLOVER_SAFE_BOX` to the folder to try or test it.

```sh
cargo build --release -p clover-box
scripts/safe-box.sh target/release/clover-box safe-box
```

**How the app understands code:** clangd does the thinking, as a program of its own. `crates/language` speaks its protocol and writes the list of files and options in the cache folder, never in the project. `app/src/code.rs` keeps clangd in step with the editors, answers their questions and starts it again after a crash. clangd reads closed files only once, so the app also opens those there that changed on the disk. `app/src/workbench/code.rs` has the commands, such as Rename, and joins its mistakes with those of the last build. `app/src/hints.rs` shows the parameters of a call. clangd also formats: without a `.clang-format` file in the project, `crates/language/src/format.rs` shows it the text under a name in the cache folder, beside our own style. The options of a project only count once its folder is trusted.

**How the outline works:** `outline.rs` in `crates/language` turns clangd's answer into a list of names with their depth and adds the macros, which clangd leaves out. `workbench/outline.rs` in the app puts the headings of Markdown between them and keeps the panel (`app/src/outline.rs`) about the file in front. The search over everything gets its names from the same place, through `Finder`. For names in the project, clangd has to be asked without a limit, because it counts those of the system too.

**How the code map works:** `crates/map` reads the code with Tree-sitter, in the version that the toolkit already has, without asking clangd. So it works for unfinished code and for a whole project at once. `read.rs` notes what each file or notebook declares and uses, and `link.rs` finds out what the names mean, by the rules of `src/codeMap` in the web IDE. It never guesses: a doubt becomes `Kind::Unclear`. `layout.rs` arranges the blocks and leads the arrows between them, and the window and the SVG picture of `drawing.rs` both draw that. In the app, `code_map/` is the page and `workbench/code_map.rs` reads again after a pause in typing, only while the page is seen.

**How the visual editor works:** the text is the only copy of a program. `read.rs` in `crates/blocks` reads it with Tree-sitter as nested blocks, whose parts are places in the text. What it doesn't know becomes a block of plain code. `change.rs` answers each change with a whole new text, reads that again and refuses it if it has more mistakes or if anything else became another block. So comments and layout stay, and there is no draft that could get lost. `rows.rs` puts the blocks into lines. In the app, `blocks/` is the page and `workbench/blocks.rs` gives it the text after each change and takes its new one, but only if the text is still the one that the blocks were made from. New names go through clangd like every Rename, except those that nothing uses yet. After a change in the crate, let it change real code:

```sh
CLOVER_CODE=folder cargo test --release -p clover-blocks -- --ignored --nocapture
```

**How the To do panel works:** `todos.rs` in `crates/project` finds the words in comments, by the kind of comments that a file has, and remembers the answer for each file until it changes. `workbench/todos.rs` in the app looks again after a pause in typing, only while the panel is shown, and leaves out what isn't the project's own (`is_of_others`). `color_tags` in `todo_panel.rs` colors the words in every editor.

**How hierarchies work:** `app/src/hierarchy.rs` is a tree that asks for a branch when someone opens it. clangd tells who calls a function and which types belong together (`code/hierarchy.rs`). Which functions one calls, clangd only knows since version 20, so we find these ourselves: `hierarchy.rs` in `crates/language` picks the calls from the words that clangd explains. A closed file is shown to clangd for a moment for that. Includes need no clangd: `includes.rs` in `crates/project` reads them.

**How the layout of a type is known:** nothing is compiled for it. `layout.rs` in `crates/language` asks clangd for the names inside of the type and what it says about each, which has the offset and the size. clangd leaves the offset out for unions and parts without a name, so these are worked out. It only advises another order of the fields when its own calculation of the order now agrees with the compiler. `app/src/type_layout.rs` draws it, and `workbench/type_layout.rs` asks again after each change.

**How clangd learns about files:** it reads the list of files that `database.rs` in `crates/language` writes, and looks at it again only when it reads another file. A list that lacks files makes a rename incomplete. So clangd starts once all files of the folder are known, and `Order` keeps an older list from replacing a newer one.

**How macros are explained:** `macros/` in `crates/toolchain` has the compiler list all macros at a line of the unsaved text. `expand.rs` replaces them one after the other by the rules of the standard, so that each step can be shown. The compiler also makes the end of it, and where both differ, its words win: `__LINE__` and mistakes are only known to it. For the value, the compiler compares the code with a number that nobody uses, and its complaint names both. `code/macros.rs` in the app finds the options of the file, also those of CMake, and `macro_form.rs` is the window.

**How spelling works:** `words.rs` in `crates/comments` picks the words of a comment or a Markdown text that are worth looking up, so no names, paths or code, and `spelling.rs` looks them up with spellbook in dictionaries of Hunspell. A text with more than half of its words unknown is in another language and gets no marks. The dictionaries only come into memory once someone turns it on. It is off at first, because nobody should get more marks than they asked for. `app/src/spelling.rs` marks the words after a pause in typing and offers others, with a right click and among the corrections. To see what it finds in real code:

```sh
CLOVER_CODE=folder cargo test -p clover-comments --test real_code -- --ignored --nocapture
```

**How comments for Doxygen work:** `template.rs` in `crates/comments` reads a function without clangd, also an unfinished one, and writes its comment in the style that the file already has. `doxygen.rs` turns such a comment into Markdown for the explanations. In the app, `code/comments.rs` offers the commands after `@` and shows a comment under the mouse, and `workbench/comments.rs` has the command and what Enter does inside of a comment.

**How changes to code work:** `refactor` in `crates/language` makes them itself, because clangd has nearly none for C. It asks clangd for the tree of the function around the selection (`textDocument/ast`), and every decision comes from there: what each name belongs to, what is read or changed, and all types. When something isn't certain, it refuses and says why. Only a function of a class that is written apart from it goes to clangd, which also has the smaller changes in `known.rs`. A command of clangd answers with a change of its own (`change_of`), which gets the layout of the file afterwards. The tests change real programs and compare what they print before and after. `workbench/refactoring.rs` has the commands.

**How the parameters of a function change:** `code/signature.rs` in the app asks clangd for every place that names the function and for its tree there. `refactor/signature.rs` in `crates/language` decides from the tree whether a place is a declaration, the definition or a call, and refuses anything else, such as a pointer to the function. It rewrites a file from its end, so that calls inside of calls stay right. `look_for_more` in `workbench/code.rs` warns, for this and for Rename, when clangd may not know every use.

**How code moves to another file:** `refactor/moving` in `crates/language` does it. `read.rs` asks clangd where every name in the moved code is declared, which header has it and who uses what moves, and takes helpers along that nothing else uses. `mod.rs` then makes the new texts of all files without clangd, so the window can try each file while someone writes its name. `layout.rs` finds the place in a file: inside a namespace, `extern "C"` or the lines that keep a header from being read twice. Everything that would lack a name afterwards is refused with the reason. The tests in `tests/moving.rs` build and run real programs before and after.

**How advice works:** clangd has Clang-Tidy inside and takes its rules only from a `.clang-tidy` file near the code. `advice.rs` in `crates/language` reads and changes that file, and refuses when it would lose something that a person wrote. A notebook has another name for clangd, so the rules of its place are copied there. Advice is always a note, never a warning, so that nobody gets more warnings than they chose. `code/survey.rs` in the app checks files that nobody has open, by showing each to clangd for a moment, and `workbench/advice.rs` has the commands.

**How snippets work:** they have the form of VS Code, which `body.rs` in `crates/snippets` turns into a text and its places, and `session.rs` keeps these places right while someone writes. Ours are in `builtin.rs`, and a test compiles each in C90, C23, C++14 and C++23. `app/src/snippets.rs` offers them beside the names of clangd. The editor only tells which text was written, so a chosen snippet is known by its text. The same places in a snippet are several cursors of the editor. `workbench/snippets.rs` gets Tab and Escape before the editor does, and there Tab also takes a name from the suggestions.

**How Find goes on without its bar:** the bar of the toolkit keeps the cursor where it was. `follow` in `workbench/finding.rs` sees it close and selects the match, and remembers the words for Find next. Notebooks have a finder of their own, in `notebook/finding.rs`.

**How tasks work:** `tasks.rs` in `crates/project` has the tasks of a project, reads those of VS Code and fills in places such as `${file}`. `Command::line` in `crates/run` gives a line to the shell of the system. `workbench/tasks.rs` in the app runs them in terminals: `prepare_build` before every build of a file or program and `finish_build` after it, both as a part of the build, so that Stop works and nothing else starts. A build that has to wait for CMake goes on with `run_prepared`, or its tasks would run twice. A program with tests is one build of many, so tasks before a build run once for all of them. Cells don't run any.

**How ZIP files work:** `zip.rs` in `crates/workspace` reads and writes them and checks every file. CMake and the libraries of the person come through it too. `pack.rs` beside it knows what belongs to a project. A ZIP file can be anyone's, so names that would leave the new folder, links and `.git`, whose hooks are programs, are refused, and there are limits. `workbench/archive.rs` in the app has the two commands.

**How links that open code work:** `links.rs` in `crates/github` reads and makes them, in the form of `src/links/link.ts` in the web IDE. Change both together. Nothing in an address of GitHub tells where the name of a branch ends, so `Place` keeps every choice until the branches are known. `workbench/links.rs` in the app opens them. The installers tell the system that addresses with `clover-notebook:` belong to the app, which gets them as its first argument, or on a Mac through `open_when_asked`. Only a copy that was just downloaded goes to the branch of the link: one that someone works with stays as it is. A link can be anyone's, so its code gets a new folder, which nobody trusts yet, and paths that would leave it are refused.

**How macros work:** `workbench/macros.rs` sees each key before everything else, also before Vim and the snippets. It sends the keys again one after the other, each in an update of its own, and only while a text or a field has them. Never let one reach the terminal. Anything that opens by itself after a while has to ask `macros::is_active` first, or a macro does something else on a slow computer.

**How the keys of Vim work:** `crates/vim` gets a key, the text and the selection, and answers with changes, a cursor and at most one wish for the window, such as saving. `app/src/vim.rs` gives it each key before the shortcuts, applies the answer and draws the cursor, and `workbench/vim.rs` fulfils the wishes. Letters with Ctrl that the app needs stay with it (`LEFT_TO_APP`). While letters are commands, `vim.rs` also takes the place of the editor for composed ones, such as `^` on a French keyboard. The tests compare with what the real Vim did (`tests/cases.json`). With Vim installed, this compares thousands of new random commands. One to four in a hundred differ, mostly where Vim itself is odd:

```sh
cargo test -p clover-vim --test like_vim -- --ignored does_the_same_as_vim
```

**How formulas and diagrams in notes work:** the toolkit reads Markdown and asks `markdown.rs` in the app about formulas and blocks of code. `crates/markdown` decides what is a formula, by the rules of GitHub that the web IDE follows too, and draws it with RaTeX, and Mermaid diagrams with Merman, in the colors of the window. Both give an SVG picture, which the app turns into pixels in the background for the exact size on the screen. A text can be anyone's, so keep the limits there.

**How files are shown as something else than text:** `pages.rs` says which kinds of files have a page (`Kind`). A `Document` has a `page` only while it is seen, alone or beside the text (`Shown`), and the text in the editor stays the only copy. `tree_page.rs` shows JSON and `table_page.rs` CSV, which `crates/formats` reads in the background. `bytes_page.rs` shows the bytes of any file as they are on the disk, in parts and without keeping the file open, which could stop a compiler on Windows. It draws and scrolls by itself, because the lists of the toolkit become inexact in large files. `workbench/page.rs` has the commands.

**How designs for printed code work:** `crates/print` has no window. `text.rs` turns texts and their colors into lines, `pages.rs` divides them into pages by counting columns, and `drawing.rs` says what is on a page as a list of shapes and texts. `pdf.rs` and `web.rs` both write that list, so a PDF and a web page look the same, and pictures are drawn from the PDF. Decorations such as line numbers are marked in the PDF, so that copied code comes without them. `src/print` in the web IDE has the same designs and sizes: change both together. In the app, `print_form/` is the window. Its preview is the PDF that Save writes, shown by `PdfPage::preview`. The choices are in the settings (`Print`), and `workbench/printing.rs` says which files can be chosen.

**How PDF files work:** `crates/pdf` reads and draws them with hayro, which is all Rust, so a file that is broken on purpose can't reach memory that isn't its own. Everything there goes through `careful`, because such a file may still make it panic. Its answers are in points from the upper left corner of a page, also for turned pages. `pdf_page/` in the app draws only what is near the screen, in bands and in the background, and `layout.rs` beside it knows where each page is at each size. A PDF is not a text, so its page is all the content of its `Document`. Links that would start a program are left out.

**How the page of a Markdown file works:** `markdown_page.rs` follows the editor's text and scrolls with it. Commands of the Edit menu show the text first, because an editor that isn't drawn gets no keys. `Folders` in `markdown.rs` decides where a link or a picture leads. A text can be anyone's, so it never loads anything from the internet, never opens a file on another computer, which would tell its owner who reads, and only gives `http`, `https` and `mailto` to the system.

**How export and printing work:** `crates/page` writes one HTML page with its styles, pictures, charts and formulas inside. `workbench/export.rs` in the app collects what goes in it and gives it the colors of code. The app has no printing of its own: for notebooks and Markdown, Print writes the page in the light theme to the cache folder and opens it in the browser, which asks for a printer or a PDF. A text can be anyone's, so HTML in it only keeps the tags that `html.rs` lists, without their attributes, and links only lead to `http`, `https`, `mailto` and places beside the page. `source.rs` in `crates/cells` makes the source file of a notebook. It is for people, while `plan.rs` is for the compiler. When the look of notebooks changes, change `page.css` too.

**How clangd helps in notebooks:** for clangd, a notebook is one program, which `reading.rs` in `crates/cells` makes of all its cells as they are now, also those that didn't run. It only exists in clangd's memory, under a name in the cache folder. `app/src/code/cells.rs` turns every answer about it into one about cells, which have names such as `notes.ccnb/cell-3.c`, as in the messages of the compiler. A change that would reach the lines around the cells is refused as a whole. `notebook/texts.rs` uses the same names for Search, so that a cell is found and changed like a file, also in notebooks that aren't open.

**How the debugger works:** LLDB runs as a program of its own, `lldb-dap`, and speaks the protocol of VS Code. `crates/debug` starts it and asks it. The program runs in a terminal of ours, which LLDB asks for, so that input and colors work. `app/src/debugger.rs` keeps the breakpoints, also while no program runs, and moves them with the text. After each stop it asks for everything at once and shows it only when it is complete, so that the panel never flickers. `debug_marks.rs` draws the signs beside the line numbers and the values after the code. Every start gets its own build without optimization, in a folder apart. Values are only read: showing them must never run code of the program. On Windows LLDB brings Python, which it can't start without. On a Mac without Apple's tools, macOS asks for the person's password before LLDB may look into a program, and says nothing to us, so the app tells about it when nothing happens for three seconds (`QUESTION`). `scripts/allow-debugging.sh` answers that question on the machines of GitHub.

**How the other ways to stop work:** `debugger/more_stops.rs` in the app has them. Functions are kept with the project like breakpoints. Values that stop the program when they change only live as long as it runs, and one of a function only as long as that. `followed.rs` in `crates/debug` asks for them with LLDB's own commands, because versions before 19 end when they get the question of the protocol. `running.rs` lists the programs of the computer that the person may debug. One that the debugger only joined must go on when it leaves (`has_joined`).

**How marks follow the code:** breakpoints and bookmarks belong to a line of a file, or of a cell, which has a path inside of its notebook. `app/src/anchors.rs` moves both while someone edits, when cells move and when a file gets another name. Anything new that people put on a line should be `Anchored` too.

**How memory and machine code work:** `memory.rs` and `machine.rs` in `crates/debug` read what LLDB's commands print, for the same reason: version 18 ends when the protocol asks for memory. In the app, `debugger/inside.rs` asks, and `memory_view.rs` and `machine_view.rs` beside it ask again only while they are seen and something new was read (`pictures`).

**How the drawing of the memory works:** `drawn/` in `crates/debug` asks LLDB for all variables with their addresses and follows the pointers one level at a time (`collect.rs`), and `layout.rs` gives everything a place. Only the program itself knows how large a piece of memory is and whether it was freed, so `heap.c` is linked into every debug build of ours and notes it. Programs that CMake, Make or Meson built lack it, and there only the first element of a piece shows. `debugger/recording.rs` in the app keeps a step for each stop while the drawing is seen. For a whole run it goes on by itself, into the functions of the project and out of all others, up to 1500 steps. `drawing_page/` is the page, and `sheet.rs` has the moving and zooming that it shares with the code map. LLDB learns from the question for scopes which function a command is about (`command` in `session.rs`): version 18 ignores the frame of the command itself.

**How the debugger works in notebooks:** a build for it names the cells by their whole path, such as `/project/notes.ccnb/cell-3.c`, and gives the lines around them the number 0, which debuggers step over (`Plan::for_debugger`). Breakpoints have the same paths, and `follow_cells` renames them when cells move. The program gets pipes instead of a terminal, so that its output goes to the cells as always. In Free mode, breakpoints only count from the new cell on, because the others just run again (`Plan::gate`). `crates/cells/tests/debug.rs` tries this with a real LLDB.

**How tests work:** `find.rs` in `crates/tests` reads the code without building it: which framework a file uses, its tests and their lines. `run.rs` starts the built program with the options of its framework and `read.rs` turns what it prints into results, one after the other. A program without a framework is one test if its name says so. `workbench/testing.rs` in the app decides which programs hold the chosen tests and builds them one after the other with `Goal::Test`, like Run does, and `tests_panel.rs` shows them. `test_signs.rs` has the signs beside the code. They read the text as it is now and share their column with breakpoints and bookmarks, which go first. What a CMake project lists with `add_test` comes from the files that CMake writes for CTest (`listed.rs` in `crates/cmake`), because CTest itself says little before a build. `with_listed` leaves out tests whose framework we read in the code, and CTest runs the others all at once. Meson lists its tests too (`listed.rs` in `crates/meson`), but not where the project adds them, so that is read from its files. A failed build counts as a failed test. After a change there, try the real frameworks, which GitHub also does on the three systems. Boost is only tried on Linux, with `libboost-test-dev`:

```sh
cargo test -p clover-tests --test real -- --ignored --nocapture
```

**How new tests are written:** `write.rs` in `crates/tests` turns the words of a person into a test of each framework, puts it after the last one of a file or makes a new file, and `place.rs` says where that goes. It reads its own result again and changes nothing if the file isn't clear. `test_form.rs` in the app is the window, and `workbench/new_test.rs` finds the function at the cursor with the code map and the header to include. In a CMake project, a new file joins the program that already has tests of this framework. Elsewhere, each file with tests is a program with a `main` of its own. The test `writes_tests_that_run` in `real.rs` builds and runs all of them.

**How coverage works:** a build with `Options::coverage` counts, in a folder apart. `Recorder` in `crates/coverage` removes the old counts before a start and reads the new ones with `llvm-cov` or `gcov`, which have to be of the same version as the compiler. It leaves out conditions that nobody wrote, such as whether a call threw an exception. A program that crashed or was stopped writes nothing down. `workbench/coverage.rs` in the app remembers what to read once a program, a cell or the last test has ended, and `app/src/coverage.rs` has the marks, moves them with the text and draws the panel. For a project of CMake or Meson, the options go in as those of the debugger do. A Makefile program is built by the app, with all sources that the Makefile gives it (`Options::parts`), because tests that register themselves are asked for by nobody.

**How the profiler works:** a build with `Options::profiler` is optimized, keeps the frame pointers and has `sampler.c` of `crates/profile` linked in. That looks at the program hundreds of times a second and writes which functions were active into a file in memory, so nothing is lost when the program crashes. On Linux and macOS a signal of the system does it, on Windows a thread that stops the others for a moment. `places.rs` finds names and lines, and `read.rs` sorts the looks into calls. Of libraries only the function that the project called is kept. `workbench/profiler.rs` in the app reads it once the program or the cell has ended, and `app/src/profiler.rs` draws the picture, the list and the marks, which move with the text. The profiler and coverage both write after the lines, so showing one clears the other. `sampler.c` runs inside a signal, or while another thread stands still, so it must never allocate or lock anything.

**How deeper mistakes are found:** `analysis.rs` in `crates/toolchain` has Clang or GCC follow every way through a file and reads their answer, which both write as SARIF. The steps of a way become the notes of its mistake. GCC can only do it for C and from version 13 on, so another compiler of the computer stands in where the chosen one can't (`code/deeper.rs`). `workbench/deeper.rs` in the app looks through the project when someone asks. Afterwards the mistakes move with the text, and a file that has some is looked at again when it is saved. Only what is on the disk is read, and no notebooks.

**How the checks work:** a build with `Options::checks` stops at the first mistake with memory or arithmetic, and one with `races` finds threads that use the same memory without a lock. `Reporter` in `crates/toolchain/src/reports.rs` has them write their reports into files beside the program and turns these into problems at their lines, in plain words. GCC writes some of them to the terminal in any case, so without a file the output is read. On a Mac, `gather_lines` puts the lines beside the program first, or the reports of our own compiler have none. `workbench/checks.rs` in the app reads them once the program or the cells have ended. No compiler for Windows has the check for threads, GCC there has none at all, and the safe box can't have it: `problem_with_races` and `has_reports` say so. A new kind of report still shows, with the words of the checks.

**How Git works:** `crates/git` runs the Git of the computer, so hooks, keys and every kind of repository work as in a terminal. A repository can name programs for Git to start, so nothing runs before its folder is trusted. Files go to Git through its input and never as patterns. `app/src/git.rs` does one thing after the other and takes a new picture of the repository after each and after changes on the disk. `workbench/git.rs` saves all files first and has the questions and messages. Before anything replaces a text, it goes to the history with `keep_versions`. Never force a push.

**How second folders and submodules work:** `worktrees.rs` in `crates/git` gives a branch a folder beside the project, and `submodules.rs` follows the repositories inside of this one. Git deletes a second folder together with its submodules without a question, so `has_nothing_to_lose` looks through them before. A submodule only goes back to the noted commit if a branch keeps what is in it. In the app, `git_panel/places.rs` shows both and `workbench/git_places.rs` has what people can do.

**How conflicts work:** the file is the only copy of what was decided, so people can also edit it in any other way. `sides` in `crates/git` gets both sides and has Git make the file with its marks again, in an empty folder of its own. `merge.rs` in `crates/workspace` finds out from these which lines come from where, and follows them in the file as it is now. In a rebase, Git puts mine second. In the app, `merge_page.rs` shows the three columns, and `workbench/conflicts.rs` writes each decision like any other change of a file and goes on with the next one.

**How GitHub works:** `crates/github` has the questions and answers, without a window. People sign in with a code that they type on GitHub's page (`sign_in.rs`). That needs only the public id of our OAuth app, never a secret. While `CLIENT` is empty, the app only offers keys. `keeper.rs` holds the key and gets a new one before it ends. Old keys can be exchanged only once, so `app/src/github.rs` looks first whether another window put newer ones into the safe. It is stored in the safe of the system, through GPUI, and never in the settings, the session, an address or a command line: Git gets it through its environment, and only for the site of GitHub (`Door` in `crates/git`). `app/src/github.rs` is what the window knows, `github_panel.rs` shows it and `repository_form.rs` asks for a new repository or a folder. To try it without GitHub, start a debug build with `CLOVER_PRETENDED_GITHUB` set to the address of a server that answers like the one in `crates/github/tests/github.rs`.

**How sync works:** chosen folders and the settings go to the private repository `clover-workspaces` of the person, the same one as in the web IDE. `workspaces.rs` in `crates/sync` has the form of `src/sync/remote.ts` there, so change both together. Git isn't used for it: `branch.rs` in `crates/github` reads and makes commits through the interface of GitHub. `state.rs` keeps in the data folder what each file was at the last sync, here and there, so `merge.rs` knows which side changed. When both did, both versions stay, and an edit wins over a deletion. Every file that comes in replaces one that the history of the file keeps. Before each sync, the app asks whether the repository is still private, because its owner can publish it at any time, and does nothing if it isn't. Settings are joined one by one (`settings.rs`), and those that belong to one computer stay there: a new setting with a path or a size has to join the list `own` in `app/src/sync.rs`. That file also decides when to sync and lets one window at a time do it. `sync_form.rs` is the window and `workbench/sync.rs` uses what came in. Just looking at the window must not make a repository. `crates/sync/tests/pretended` is a small GitHub that answers in the tests.

**How pull requests and issues work:** in the code, both are a _topic_, as GitHub counts them together. `crates/github/src/topics/` reads and changes them, and asks for the parts of a page at the same time. Only solved threads and drafts need GraphQL. In the app, `topics/mod.rs` is the list, and a page is `page.rs` (what is known and what can be done), `talk.rs` (the conversation), `files.rs` (the changed files with remarks) and `forms.rs` (the windows for new ones and for merging). `workbench/topics.rs` opens them and does what needs Git. Remarks wait on the page and are sent as one review. A page with words that nobody sent is kept after its tab was closed, until the app ends. Everything there can be anyone's: pictures only become links, because loading one tells its owner who reads, and the branch of someone's copy is only opened after a question. Public ones can be read without signing in.

**How the list of commits works:** `crates/git/src/graph.rs` decides where the lines go, without a window: it takes one commit after the other, each before its parents, and a line keeps its column until it ends. `app/src/commits/` reads 500 commits at a time and reads again only when `places` says that a branch or tag moved. A search or the commits of one file have gaps, so they have no lines. `workbench/commits.rs` has what a right click offers.

**How changes are marked in the editor:** `app/src/change_marks.rs` compares each open file with the last commit, in the background after every pause in typing (`parts` in `crates/workspace/src/compare.rs`). It reads the committed text only when the commit changes. To put one change in the next commit, `Choice::apply` writes a text with only that change to Git's list and leaves the file alone.

**How the app knows who wrote a line:** `crates/git/src/authors.rs` asks Git once for each commit of a file that someone looks at. `app/src/line_authors.rs` follows its lines through the changes since then and shows the answers after the line of the cursor or in a column. `beside.rs` writes after the code, for the values of the debugger too.

**How the history of a file works:** `crates/workspace/src/history.rs` keeps a version for each save, at most one a minute. Before anything replaces a text that someone may want back, record it with `keep`, which no later version pushes out. `app/src/history_panel.rs` lists the versions, `comparison.rs` shows one beside the text now, and `workbench/history.rs` goes back to one as an edit that can be undone.

**How texts are compared:** everything that a file can be compared with is one kind of `Before` in `app/src/comparison.rs`: a version of the history, a commit, another file, the clipboard or the saved file. `Question` there finds both texts in the background, first those of open files. Notebooks are turned into Markdown for it (`as_markdown` in `crates/cells`).

**How the app learns of a new version:** `app/src/updates.rs` asks GitHub for the list of releases once a day, with nothing about the user, and `workbench/updates.rs` shows a newer one in the status bar. Its tag must be `v` and three numbers. Nothing is downloaded or installed.

**How the setup window works:** `app/src/setup.rs` opens it after the first new program. Its examples and the warnings they get are in `toolchain/src/advice.rs`, and a test compiles them at every level, so change both together.

**How the guided tour works:** `app/src/tour/steps.rs` has its stops. A part of the window tells where it is with `.children(mark(Spot::…, cx))`, which costs nothing while no tour is open. The tour is drawn last, so it knows all places in the same picture. `workbench/tour.rs` opens the panels of a stop and puts everything back at the end. When a part that it shows moves or changes, look at the tour too.

**How the code fonts work:** `app/src/fonts.rs` has them all inside the app and gives one to the toolkit only when it is used. `scripts/fonts.py` made the files. Some licenses reserve the name of the font, so those files must stay as their makers published them. A new font also goes in `packaging/licenses.sh`.

**How the colors work:** `crates/settings/src/themes.rs` has the themes. `colors.rs` beside it lists the few colors that people can change and derives the others from them, so a new color of the interface has to work with all of these choices too. The settings file only has the changed ones, for each theme apart.

**How liquid glass works:** GPUI can't show what is behind a menu, so `vendor/` has its three renderers with glass added, see [its README](vendor/README.md). Glass is a color with a hue above 2, which `Look::floating` makes from the settings. Use that for everything small that floats, as `popover` of the theme does. Dialogs and panels stay solid. A change of a shader has to be made in three languages, and `glass_tests.rs` looks at the pixels on every system.

**How a terminal works:** `portable-pty` starts the program and `alacritty_terminal` keeps the screen. On Windows, the end of the output only comes once our side of the terminal is closed, so it is closed when the program ends. `workbench/apart.rs` shows the terminals in a window of their own, which only draws what the main window owns. Commands always run in the main window, so one whose result shows there brings it to the front.

## Code

- Give each module one clear job. Prefer the simplest design that solves today's problem and is easy to change.
- Comments explain why, not what.
- No `unsafe`, which the compiler checks. If there is no other way, put it in a small crate of its own and explain it, as `crates/safe-box/src/engine.rs` does.
- Errors tell the user what to do next. Don't swallow failures.
- Add a dependency only when it clearly beats writing the code. Check its maintenance and license. Never GPL: `deny.toml` has the list.
- A new setting needs a default. Never rename a setting, a command id or a field of a saved file.
- Tests in `app` need `use core::prelude::v1::test;`, because the window toolkit has a `test` of its own.
- Paths can have spaces, accents and, on Windows, backslashes. Tests use such folders on purpose.
- A bug fix needs a test that fails without it. Never weaken or skip a test to get a pass.
- Texts are plain and short. Write the name Clover Notebook in full.

## Pull requests

Write commit subjects as a plain sentence starting with a verb. A pull request says what changes for the user and why, important choices, which checks you ran, what is unfinished or not tried, and which AI did the work.
