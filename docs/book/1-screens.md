# 1. The screens

The window keeps the layout of the web IDE, so nobody learns it twice. Each part has one job:

| Place      | What is there                                                                                                                                                           |
| ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Top bar    | Menus, project, branch, search everything, what to run, Debug, **Run**                                                                                                  |
| Left bar   | Files, Git, GitHub, Debug, Tests, Outline, To do, History, Libraries, Problems and Terminal, each only while it can do something. Colors and Settings are at the bottom |
| Side panel | The panel chosen in the left bar. A second click closes it                                                                                                              |
| Middle     | Tabs, side by side if you want, with the minimap                                                                                                                        |
| Bottom     | Terminal, Problems, Build, Output, Tests                                                                                                                                |
| Status bar | Errors, compiler, position, language standard                                                                                                                           |

What you can't use right now isn't there, so nothing leads nowhere: the debugger shows with a program, the outline with a file, Git with a folder.

## Editor

The menus at the top are short: what you need often, and submenus for the rest. **Search everything** finds each command by its name, and every setting and library too. A line that can't do anything right now isn't shown, and what needs a GitHub account comes once you are signed in.

Menus, tooltips and other small floating windows are liquid glass: they bend and soften what is behind them. **Settings > Appearance** has a switch for it and says how transparent it is, 45% at first. Dialogs and panels stay solid. This is drawn by the graphics card, with our own addition to the toolkit.

![The same menu as glass in the gray and in the light theme](../pictures/glass.webp)

![Editor with the File menu open](../pictures/editor.webp)

The same screen in the light theme:

![Editor in the light theme](../pictures/editor-light.webp)

**Open to the side** shows a file a second time beside itself, to read one part of it while you write in another. Both sides are the same file, with one Undo, and each has its own place and its own folded code. After a restart both are there again. The lines at the top of each side say which namespace, class, function and loops you are in. A click on one goes there, and **Settings > Editor** turns them off.

![A file twice side by side, with the lines at the top](../pictures/side-by-side.webp)

**Show the definition here** (`Alt F12`) shows where a name is defined without leaving the place where you write.

![The definition of a class over the code that uses it](../pictures/peek.webp)

While you type, the names of your own project come first. A thin line separates them from those of libraries and the language.

![Suggestions with the own names above a line](../pictures/suggestions.webp)

## Files

Choose several files with `Shift` and `Ctrl`, or `Cmd` on a Mac. A right click copies, cuts, duplicates or deletes all of them, and the mouse moves them to another folder. What is deleted goes to the trash. A right click on the empty space below also brings a deleted file back.

![Several files are chosen, with the menu of a right click](../pictures/several-files.webp)

## Without the mouse

`Ctrl` `F6`, or `⌘` `F6` on a Mac, goes from one part of the window to the next: the code, the lower panel, the status bar, the menus, the left bar and the panel beside it. With `Shift` it goes back, and `Esc` goes straight to the code. `Tab` goes from button to button, and a line around one shows where the keyboard is. A list is one stop: the arrow keys choose a line, `Enter` does what a click does, and `Tab` then reaches the buttons of that line. In Git, the space bar takes a file into the next commit.

Screen readers know every button, field and text of the window. What happens elsewhere is said too: the chosen suggestion, the number of results, whether a build failed, where the debugger stopped, and what a program prints and asks.

## Vim keys

For those who know Vim, and off until someone turns them on in the settings. They work in files and in the cells of notebooks. The status bar shows the mode and what is typed after a colon or a slash.

![Vim asks before it replaces a word](../pictures/vim.webp)

![Three lines selected with V in a cell of a notebook](../pictures/vim-notebook.webp)

## Start

Shown when nothing is open. On the left you begin something, in the middle are your recent folders and files, and on the right is everything to get to know the app. Below is what the last versions brought. The two tutorials keep their blue icons.

![The start page with its three columns and the news](../pictures/start-app.webp)

The first start offers a tour. It lights up one part of the window after the other and opens the panels it talks about. Escape ends it, and everything is as before. It stays on this page and in the Help menu.

![The fifth stop of the tour, with the terminal lit up](../pictures/tour.webp)

## New project

Pick what you want to make, give it a name and run it. The app gets the libraries of a game or an app with buttons by itself. Tests and a Git repository come with it if you like. With **CMake project**, it is an ordinary one that also opens in CLion, VS Code and Visual Studio.

![New project window](../pictures/new-project.webp)

## New class or header

A class, a header or a header with its source file, in the folders and with the endings that the project uses. In a CMake, Make or Meson project it also goes into the program that you pick.

![New class window](../pictures/new-class.webp)

## Debugger

The values show beside the code, and under the pointer. The panel has the variables, the expressions you watch, the functions that called each other, the threads and the breakpoints. The controls float over the editor.

![Debugger stopped at a breakpoint](../pictures/debugger.webp)

A program can also stop when a function is called, wherever that happens, and when a value changes. For the first, the plus button beside **Breakpoints** asks for the name. For the second, the eye beside a variable is enough, and the panel then says what the value was before and what it is now. The processor does the watching, so the program stays fast, but only a few small values fit.

![Stopped because a value changed, with the old and the new one](../pictures/stops.webp)

**Memory** shows the bytes behind a pointer or a variable. A button beside each variable opens it there, and what changed since the last stop has another color. **Machine code** shows what the compiler made of each line, and goes on by one instruction at a time.

![The memory of a variable that just changed](../pictures/memory.webp)

**Memory as a drawing** shows functions with their variables, and arrows from each pointer to what it leads to. Freed memory is red, and a yellow frame means that nothing leads to a piece of memory any more, so nobody can free it. **Record a run step by step** goes through the whole program by itself. Then the timeline goes back and forth or plays, and the line of each step is marked in the code. Each step can be saved as a picture. It also works in notebooks, and each stop while debugging becomes a step too.

![A list in the memory, with a timeline above it](../pictures/drawing.webp)

![The instructions between the lines they belong to](../pictures/machine-code.webp)

**Debug > Other ways to debug > Debug a running program…** looks into one that already runs, those of the project first. When the debugging stops, the program goes on.

## Tests

The panel finds the tests in your files, also before anything was built, and runs all of them, one file or a single one. A failed test shows what it expected, what it got and what it printed, and a click leads to the line. The debugger can start with one test. Under **Build** are also the failed tests again and the test at the cursor. If GoogleTest or another library is missing, the app offers to add it.

Beside each test in the code is a small Run button. A click runs only this test, a right click debugs it, and afterwards the button says whether it passed. A click on the line number still sets a breakpoint.

**Build > Tests > New test**, or the plus in the panel, writes the frame of a test for the code in front: in the file that already has its tests, or in a new one that includes the right header. You say in your own words what it checks, and the name follows the rules of the framework.

![A window that adds a test to a file](../pictures/new-test.webp)

A program with a name such as `list_test.c` that uses no test library counts too: it passes when it ends with 0.

**Build > Tests > New input for a program** tries a program with something typed and compares what it prints with what you expect. Each input is up to three small files in a folder beside the source file, so they can go to Git and be written with any editor: for `tea.c`, `tea.inputs/shelf.in` is what the program reads, `shelf.out` what it has to print and `shelf.args` its arguments. A program that doesn't end within 10 seconds fails. When the output is new or changed on purpose, one click accepts it, and another shows both side by side. The debugger and coverage take these inputs too.

![The inputs of a program in the Tests panel, and one whose output is different](../pictures/inputs.webp)

Tests that a CMake project lists with `add_test`, or a Meson project with `test`, are there too, below the file that names them. They start with the arguments, folder and time limit of the project, also in the debugger.

![Tests of a CMake project, with the reason why two failed](../pictures/ctest.webp)

![Tests, one of which failed, in the panel and beside the code](../pictures/tests.webp)

## Coverage

**Build > Other ways to run > Run with coverage** shows which lines of a program ran: green for those that did, with how often, red for those that never did. Orange marks a condition that only went one way. The panel below lists each file with its share, and a click opens it. The marks move with the text while you write.

It also works for all tests at once, which shows what no test looks at, for the cells of a notebook, and for projects made with CMake, Meson or a Makefile. **View > Panels > Forget the coverage** takes the marks away.

![The lines of a program that ran and those that didn't](../pictures/coverage.webp)

## Outline

**View > Panels > Outline** lists what is in the open file: functions, types with what is inside of them, variables and macros, or the headings of a Markdown text. In a notebook, both come together, with the names of each cell below its heading. A click goes there, and the place of the cursor is marked in the list.

**Go > Go to name in this file** (Ctrl F12) and **Go to name in the project** (Ctrl T) find one by a few of its letters, without the panel. Search everything finds them too, and `@` or `#` in front looks only for names of the file or of the project.

![The outline of a header](../pictures/outline.webp)

## To do

**View > Panels > To do** lists the comments of the project that start with `TODO`, `FIXME` or `BUG`, by file, also in the cells of notebooks and in CMake files, Makefiles and scripts. It follows what someone types, before the file is saved. A click goes to the comment. The field filters by words or by the name of a file, and the three buttons show only one kind. In small letters, a word only counts with a colon behind it, so that "a bug in the driver" isn't on the list. The editor shows the three words in the same colors.

![The comments of a project that say what is left to do](../pictures/todo.webp)

## Hierarchies

Three commands of the **Go** menu show how the parts of a project belong together, as a tree in the lower panel:

- **Call hierarchy** (Ctrl Alt H) shows who calls the function at the cursor, or what it calls. In a notebook, the callers are its cells.
- **Type hierarchy** shows what a class comes from, or what comes from it.
- **Include hierarchy** shows which files include the open one, or what it includes.

Each line opens further, for as long as there is more to show. A function that calls itself, also through others, is marked with "again". A click goes to the place.

![Who calls a function](../pictures/hierarchy.webp)

## Machine code of a file

![The machine code of a C++ file beside its text](../pictures/assembly.webp)

**View > Show this file as > Machine code of the file** opens what the compiler makes of a file or notebook, beside its text. Nothing has to run for that. It follows while someone types, and a mistake in the code leaves the last answer where it is.

Each instruction has the color and the number of its line. A click goes to that line, and the line with the cursor stands out. The buttons above try another speed than the one in the settings, only for this page. Texts and numbers show at the instruction that uses them, an instruction under the mouse says what it does, and functions that come from headers wait at the end, closed.

## Numbers of a project

**View > Numbers of the project** counts the lines of code, comments and empty lines, for C, C++, headers, notebooks and build files, and lists the largest files. A click opens one. Libraries in folders such as `vendor` and what builds leave behind don't count.

## Code map

**Code map** in the Go menu, or with a right click in the code, draws how the functions of a project belong together. It reads the text, so it is also there for code that can't be compiled yet, and it follows while someone types.

- A solid arrow leads from a function to one that it calls, a dashed one to something that it uses, such as a global variable or the variable of another cell. **×2** means two places in the code. A small loop means that a function calls itself.
- The blocks show parameters (IN), variables (VAR) and what comes back (OUT). From far away they only show their names.
- A click on a block or on a line in it shows the details beside it: who calls it, what it calls, and which parameter gets which value. **Steps** lists its statements. A double click opens the code.
- Above the picture are the choices: this file with what is connected to it, only what is around the selected block, or all files. Library functions are hidden at first. A large map begins with what is around the cursor.
- Drag the background to move, turn the wheel to zoom, and drag blocks where they should be. The download button saves the whole map as an SVG picture.

The map never guesses. Where several functions have a name and the text doesn't tell which is meant, or where a pointer holds the function, it says so.

![Functions of three files with arrows between them](../pictures/code-map.webp)

## Visual editor

**Code as blocks** in the Go menu, or with a right click in the code, shows a C or C++ file or a cell as blocks. Every block is one statement, loops and functions hold others, and values sit inside. It isn't a second version of the program: each change is written into the text at once, so both can be open beside each other, and nothing has to be applied.

- The list on the left has what fits at the chosen place. A click adds it below the chosen line, and it can be dragged to another. With a value chosen, the list has the names that are known there.
- A click on a word changes it. Tab goes to the next one, Enter ends it. A sign such as `<` opens a menu with the others.
- Blocks are moved by dragging them, with the arrows above or with the shortcuts for moving lines. A change that would break the code is refused, and the line at the bottom says why.
- Another name for a variable or a function changes it everywhere, as **Rename symbol** does. The pencil at a function changes its parameters.
- Code that has no block of its own, such as a macro, is shown as text and stays exactly as it is. Comments and the layout stay too.
- Mistakes that the compiler finds are marked at their block.

![A C file as blocks, with the list of blocks to add](../pictures/blocks.webp)

## Type layout

**Type layout** in the Go menu shows how the structure, class or union at the cursor lies in the memory. The cursor can also be on a variable.

- The picture has eight bytes in each line. What nothing uses is hatched. Long arrays take one line.
- The list beside it has the type, start and size of each field. The pointer finds a field in both, and a click goes to it in the code.
- If another order of the fields needs less memory, it says which one.
- It follows the code while someone types.

![Fields of a structure with empty bytes between them](../pictures/type-layout.webp)

## What a macro becomes

**What a macro becomes** in the Go menu shows how the compiler reads the macros at the cursor, or in the code that you selected. Each line replaces one more macro and marks what is new. The definition that it used stands above.

- If the code is a constant, its value is below, also in hexadecimal. This works without macros too, for `sizeof` and for `constexpr` functions.
- It takes the definitions that count at this line, with the options of the project, and also works in notebooks.
- **Put it in the code** writes the result in the place of the macro, and Undo brings the macro back.

![A macro with two others inside, replaced one after the other](../pictures/macro-steps.webp)

## Spelling

**Edit > While you type > Check spelling** marks words in comments, Markdown files and notes that no dictionary has. It is off at first, so that nobody gets marks they didn't ask for. A right click on a word offers others, and so does **Show corrections**.

![Other words for a mistake in a comment](../pictures/spelling.webp)

- Names, paths and code are left out, also inside of comments. A text in another language gets no marks at all.
- The settings have American English, British English and French, also together, and your own words.

## Comments for Doxygen

**Edit > Refactor > Describe the function** writes the comment for the function at the cursor, with its parameters. Tab goes from one place to the next. Enter after `/**` above a function does the same, and inside of a comment it begins the next line with a star.

![What the comment says, shown while the mouse is over the function](../pictures/doxygen.webp)

- The comment gets the form of the others in the file, such as `///` or `\param`.
- After `@` or `\`, the commands of Doxygen are offered.
- With the mouse over a comment or a name, you see it as a formatted text. **Edit > While you type > Explain the name at the cursor** (F1) shows it without the mouse.
- A number tells what it is in other forms: hexadecimal, its bits, a letter, `64 KiB`. For `0.1f` you see what the computer really keeps, and for a text how many bytes it needs.

## Colors in the code

The numbers of a color stand on that color, so a palette is easy to read. This works for raylib, SDL, SFML, Dear ImGui, OpenGL and your own types whose name says color, for texts such as `"#ff8800"`, for names such as `SKYBLUE` of raylib and for colored output in the terminal. A right click has **Change the color…**, with sliders and what your code will be. It keeps the way that you write colors. The settings turn it off.

![A color about to change, with sliders](../pictures/colors.webp)

## Characters that hide something

Code from a web page or a stranger can have characters that nobody sees, and even ones that turn the text around, so that a condition looks like a comment. They now show with their number, and a bar over the file warns when the order isn't what it seems. Spaces that aren't the usual one, curly quotes and letters of other alphabets that look like ours are marked too. With the mouse over one you see what it is, and **Edit > Show corrections** puts the usual one there, or corrects all at once. Texts in Arabic, Persian or Hindi and emoji keep what they need. The settings turn it off.

![Hidden characters in a file, with their numbers](../pictures/hidden.webp)

## Snippets

Write a short word, such as `for`, `struct` or `main`, and press Tab. The whole piece of code appears, and Tab goes from one place that you fill in to the next. A name that is there several times changes everywhere at once. Snippets are also in the suggestions while you write, and in the list of **Edit > Snippets > Insert a snippet**. **Edit > Snippets > Surround with** puts an `if`, a loop or another piece around the lines that you chose.

![A loop with its places to fill in](../pictures/snippets.webp)

A word behind a value also works: `list.for` becomes a loop over the list, `x > 0.if` a condition and `size.print` a line that prints it. There are `if`, `ifn`, `null`, `nn`, `while`, `for`, `fori`, `forr`, `switch`, `return`, `var`, `print`, `assert`, `not`, `par`, `sizeof` and `cast`, and `free` in C or `move` in C++. They are in the suggestions once you start the word.

**Settings > Snippets** has your own. You can write one there, make one from code with **Edit > Snippets > New snippet from the selection**, or bring those that you had in VS Code. A project can have some too, in the same place as for VS Code: `.vscode`, in files that end with `.code-snippets`.

![Your own snippets](../pictures/own-snippets.webp)

## Find again

After **Edit > Find**, Escape closes the bar and leaves the cursor at the match, so that you can change it at once. F3 then goes to the next one and Shift F3 to the one before, also in other files and in the cells of a notebook.

## Tasks

A task is a command that belongs to a project, written as in a terminal. **Build > Tasks > Run a task…** lists them, and **Change a task…** changes one or adds a new one.

![A task that writes a source file before each build](../pictures/tasks.webp)

- A task before each build can write a source file, and one after it can copy or check the program. When one fails, the build stops there and its terminal says why.
- Each has its own terminal, so it can ask something, and Stop ends it.
- `${file}`, `${workspaceFolder}` and the others have the names of VS Code. `${program}` is what was just built.
- The tasks of a `.vscode/tasks.json` are in the same list and run after what they depend on. The app never changes that file, and tasks that need an extension of VS Code aren't shown.
- They are kept in `clover-project.json` and only run once the folder is trusted. When a file moves, the commands that name it change too.

## A program for other people

**Build > Pack the program for others…** makes one ZIP file that someone else unpacks and starts, without a compiler and without this app. The program is built fast and small first. The window then lists the files of the project and ticks those that the code names, such as the pictures and sounds of a game. Shared libraries that the program needs come along, and so do the licenses of the libraries, as most of them ask for.

![Packing a small game with its pictures and sounds](../pictures/pack-program.webp)

- **It starts where it was made for.** A program from Windows starts on Windows. For the other systems, open the project there and pack it again.
- **A Mac and Windows ask before they open a program from the internet** that isn't signed. That goes for every program without a paid certificate, not only for yours.
- **What can't come along is named**, such as a library that is only on your computer in a place that nobody knows.

## Projects as one ZIP file

**File > Export and print > Save the project as a ZIP file…** makes one file of the whole project, to send it, to keep it or to go on in the web version. **File > Open from elsewhere > Open a ZIP file…** opens one as a project in a new folder. You can also drop a ZIP file on the window.

![Opening a ZIP file as a project](../pictures/zip.webp)

- What tools make again, such as the folder `build`, and the history of Git stay out. A message says what was left out.
- Folders without files and programs that can be started stay as they are.
- Nothing is written over: the project always gets a new folder. Its programs only run once you trust it.
- A file that would leave this folder is not unpacked, and neither are links.

## Links that open code

**File > Open from elsewhere > Open a link…** opens what a link leads to. If you copied one, it is filled in already.

![Opening a link](../pictures/open-link.webp)

- **Links of Clover Notebook** are the same as in the web version: a repository on GitHub with its branch and file, or one file whose code is in the link.
- **Addresses of GitHub** work too: a repository, a branch, a file with its line, a pull request or an issue. A repository that you have already isn't downloaded again.
- **Links that start the app** have `clover-notebook://open` in front of the `#` instead of the address of the web version. A browser asks first, and then gives them to the app.
- Code from a link always gets a folder of its own, and nothing runs until you trust it.

**Copy a link to this file** is in the File menu and in the menus of a tab and of a file. When the file is on GitHub, the link leads there. Otherwise its code goes into the link, as long as it is short enough, and a message says so. **Git > GitHub > Copy the address of these lines on GitHub** is for discussions: it always shows the lines as they are now.

## Macros

A macro presses keys for you. Choose **Edit > Macros > Record a macro** (Ctrl Alt R), do something once, such as changing one line and going to the next, and stop with the same keys. Ctrl Alt P does it again, and **Play the macro several times** as often as you want.

![Recording a macro](../pictures/macro.webp)

- Escape stops a macro. It also stops by itself when you click somewhere else, such as in the terminal.
- One Undo takes back everything that it wrote in the file. Before it plays several times, the history of the file also keeps the text as it was.
- Only keys count, not the mouse. Suggestions don't open by themselves meanwhile, so that it does the same every time.
- The last macro stays until you close the app. It is never saved, because someone could type a password while recording.

## Bookmarks

**Go > Bookmarks > Bookmark** (Ctrl Alt K) marks a line that you want to find again, in any file or in a cell with code. **Bookmark with a note** also keeps what you write about it. Alt Page Down and Alt Page Up go to the next one and to the one before, and **View > Panels > Bookmarks** lists all of them.

They move with the code while you edit, with the cells of a notebook, and with a file that gets another name. If a file changed while the app was closed, the line is found again by its text.

![Bookmarks beside the code and in their list](../pictures/bookmarks.webp)

## Compare

**View > Compare > Compare with another file**, or a right click in the list of files, shows two files beside each other. The other one can come from the project or from anywhere on the computer. **Compare with what you copied** does the same with the clipboard, for the whole file or only for what is chosen in it, and **Compare with the saved file** shows what isn't saved yet.

**Two folders** can be compared too: choose both in the list of files, right click and take **Compare the two**, or **Compare with…** for one that is elsewhere. The list has every file that differs or that only one of them has, and says when only the line ends of Windows differ. A click shows both files beside each other. The arrows copy a file to the other folder, and what was there before stays in its history. Folders such as `build` are left out.

![Two folders and what differs in them](../pictures/compare-folders.webp)

The view follows while either file changes. Notebooks are compared as readable text, cell by cell and without their outputs. That is also how they look in the history and in Git.

![Two files beside each other](../pictures/compare.webp)

## Profiler

**Build > Other ways to run > Run with the profiler** shows where a program spends its time. The picture in the panel has each function below the one that called it, and the wider it is, the more time it took. A click goes nearer to a function and a double-click opens its code. The list beside it has the time of each function alone and with everything that it called, and in the code, each line that matters shows its share.

The program is built with optimization, because the slow places of a slow build are often others. It runs almost as fast as always, and nothing has to be installed. A program that crashed or was stopped shows its time too. It also works for notebooks and for projects made with CMake, Meson or a Makefile. **View > Panels > Forget what the profiler found** takes the marks away.

![Where a program spends its time](../pictures/profiler.webp)

**Run and measure its memory**, beside it in the menu, does the same for memory. The curve shows how much the program had from its start to its end. Below it, choose what the picture is about:

- **At the peak**: what was in use when there was the most of it.
- **Never given back**: what is still there at the end, which is how you find leaks.
- **In total**: everything that the program ever asked for.
- **How often**: the number of requests, because each takes a moment.

Memory that a library asks for counts for the line of yours that called it, so `words[text]++` shows what the map needed. On Windows, libraries in a `.dll` of their own aren't seen.

![Which functions ask for memory](../pictures/memory-profiler.webp)

**Build > Other ways to run > Measure how fast it is** tells how long a program takes. One run says little, because the computer does other things too, so the program runs for about three seconds, at least ten times, and the time in the middle counts. Slow programs run less often. If the program has inputs in a folder beside it, each round takes them all. A line in the panel **Speed** shows the time, how much the runs differ and with which optimization and compiler it was built, and says whether it is faster than the time before. Differences that chance could explain count as the same, so nobody has to guess whether a change helped.

**Compare optimizations** beside it builds the program with -O0, -O1, -O2 and -O3 one after the other and measures each. What a program prints isn't shown meanwhile, and only one that ends well can be measured. A notebook can't.

![The same program with four optimizations, the fastest more than six times as fast](../pictures/speed.webp)

## Checks

![A mistake with memory in the list of problems, with the lines where the memory was freed and requested](../pictures/checks.webp)

**Run with checks** stops a program at its first mistake with memory or arithmetic. The line gets a mark, and the note below the output and the list of problems say in plain words what happened: memory that was freed before, a place after the end of an array, a number that is too large, or memory that nobody gave back. The list also has the lines where that memory was requested and freed, and the whole report for people who know it. In a notebook, the cell shows it below its output.

**Build > Other ways to run > Run with checks for threads** finds threads that use the same variable at the same time without a lock, locks that are taken in different orders, and threads that nobody waits for. No compiler for Windows can do this yet, and the app says so there.

## Changing code

**Edit > Refactor > Extract a function…** turns the selected lines into a function. The app finds out what they need as parameters and what they give back, and puts the call in their place. Where several variables change, the function gets their addresses in C and references in C++. In a class, it becomes a part of the class. **Extract a variable…** gives the selected value a name, and **Inline the variable** does the opposite. **Create the missing function** writes the start of a function that is called but doesn't exist, with the right types.

The program does the same afterwards. Where that isn't certain, nothing changes and a message says why, such as a `break` for a loop that isn't selected. **Ctrl+.** offers these changes too, and more that fit the place, such as the missing cases of a `switch` or a constructor for a class. They work in source files, headers and notebooks, where a new function gets a cell of its own above the one you are in.

![Selected lines, about to become a function](../pictures/refactor.webp)

**Edit > Refactor > Change the parameters…** adds, removes, reorders and renames the parameters of a function. Its definition, its declarations and every call in the project follow, also in notebooks. For a new parameter you write what the calls that exist should give. When a removed parameter is still used, or something other than a call uses the function, nothing changes and a message says where.

![The parameters of a function, with a new one](../pictures/parameters.webp)

**Edit > Refactor > Write functions for the type…** writes what nearly every class needs: a constructor, getters and setters, comparisons and a way to print it. For a structure in C, it writes functions that make, compare and print one. Choose what and with which fields, and the code below changes at once. Only what fits is offered, and what the type already has stays as it is.

With the cursor in an `enum`, it writes a function that gives the name of a value as a text, one that finds the value for a name, a list of all values, and in C++ a way to print them. Two names for the same number, which a `switch` can't have, are found before the compiler complains.

![The name of a value of an enum as a text](../pictures/enum.webp)

![Functions for a class, with the code that will be written](../pictures/members.webp)

**Selection > Lines > Finish the line** (Alt Shift Enter, or Ctrl Shift Enter with the shortcuts of CLion) adds what the line lacks and goes on: `printf("hi` gets its quote, its parenthesis and its semicolon, `if (a` its braces, and `struct point` its braces and the semicolon after them. It works anywhere in the line.

Headers of the compiler and of libraries open locked, so that a letter typed by accident can't break every program. **Change it anyway** above the code opens the lock.

**Edit > Refactor > Move to another file…** moves the function, type or macro at the cursor, or all that are selected, with the comments above. Helpers that nothing else uses come along. Each file gets the `#include` lines that it needs. When code that stays behind calls a moved function, its declaration goes into the header with the name of the new file, or stays where the function was. The other file can be a new one, which CMake then builds too. When something would be missing afterwards, nothing changes and the window says what is in the way.

**Build > Other ways to run > Run again after each save** builds and starts the program every time that you save. A program that still runs is stopped first, and the keyboard stays in the code. The bar at the bottom says that it is on, and a click there turns it off.

**Edit > Refactor > Tidy up the includes** (Alt+Shift+O) removes headers that nothing in the file needs and those that are there twice, and puts headers of the standard library in order. The compiler builds the file before and after, so the program stays the same. A line with the word `keep` in a comment stays.

![A function about to move, with the macro and the function that only it uses](../pictures/move-code.webp)

## Advice

Besides the mistakes, the editor marks code that works but could be better, such as a loop that copies each element. It comes from Clang-Tidy, and is never counted as a mistake or a warning. **Ctrl+.** offers to correct it, to accept it on this line or to turn that rule off in the project. A click on the name of the rule opens its explanation.

Only few rules are on at the start. **Project settings** has more by topic: mistakes, speed, modern C and C++, reading, the C++ Core Guidelines and security. They are kept in `.clang-tidy`, which other editors read too. **Build > Find mistakes > Check the whole project** looks at every file, also those that aren't open. The settings turn all advice off.

![Advice and its corrections](../pictures/advice.webp)

### Deeper mistakes

Some mistakes only happen on one way through a program: memory that is used after it was freed, but only without an argument, or a file that stays open after an error. **Build > Find mistakes > Look for deeper mistakes** has the compiler follow every way through each source file and notebook, without running anything. It takes seconds for each file, so it only starts when you ask, and you can work meanwhile.

Each mistake comes with the steps that lead to it, in their order. A click on a step goes to its line. The mistakes stay at their code while you edit. Once a file with such a mistake is saved, it is looked at again, so a repaired one goes away by itself. A comment with `NOLINT` on the line accepts one that you know better.

![The steps that lead to memory being used after it was freed](../pictures/deeper-mistakes.webp)

Clang does this for C and C++, GCC only for C and from version 13 on. When the chosen compiler can't, another one on the computer takes its place.

### Functions that nothing uses

**Build > Find mistakes > Find functions that nothing uses** reads all code of the project, also of notebooks, and lists the functions that you can most likely delete. One that is only used by another function of the list says so, because both can go together. It needs no build and also works while something doesn't compile.

It is careful: a function stays off the list when its name stands anywhere else in the code, in a text such as `"load"` or in a macro, and when the system, the compiler or a tool can call it, such as `main`, a virtual function, a constructor or a test. In a project without a `main`, only functions that are `static` are listed, because the others are for programs elsewhere.

![Three functions that nothing uses](../pictures/unused-functions.webp)

## Libraries

Tick the libraries that you want and install them together. They are downloaded and built once, and then every program on your computer can use them: it only has to include the header, in every project and without one. The **+** on a card notes a library in the project, so that others get it too, and writes the include. When a program includes one that is missing, a line above the code offers to install it, and so does Run. In a CMake project, the same button adds the library to the CMake files, for the program that you are working on.

A click on a library opens a tab about it: what it is for, how programs with it look or what they print, its code, its license, and the button to install it. Its example opens from there too, and gets what it needs by itself. Search everything finds each library by its name, its header or what it is for.

![The tab about raylib](../pictures/library-page.webp)

![A program needs a library that isn’t there yet](../pictures/library-offer.webp)

![Two libraries are chosen, and three are ready to use](../pictures/libraries.webp)

![In a CMake project, one button adds a library to its files](../pictures/cmake-libraries.webp)

**More from vcpkg** has about 2,900 others, such as curl, OpenSSL, Boost and OpenCV. vcpkg is a free collection by Microsoft and many others. You get its list with one click, and after that the search finds them too. Each is built on your computer, which can take from seconds to many minutes. The buttons on the card write the `#include` line, or show how CMake projects use it.

![Installing a library of vcpkg](../pictures/vcpkg.webp)

Under **Your libraries** are those that you add yourself: a folder with your own code, a ZIP file, or a repository of GitHub by its name, also a private one of yours once you are signed in. There is nothing to set up. A program uses one as soon as it includes its header, and the card says what is wrong when one can't be built. In a CMake project, one button adds it to the CMake files.

![Your own libraries, one with a mistake](../pictures/own-libraries.webp)

![A game made with raylib, running beside its code](../pictures/raylib.webp)

**Settings > Building > Downloads** says where libraries, CMake and Ninja are kept. Choose a folder on any disk, and what is there already moves along. The app makes a folder of its own in it, so nothing of yours gets mixed in.

![Downloads on another disk](../pictures/downloads.webp)

## Notebook in a project

A notebook can include the project's own headers and use its code. Each run is a real program on your computer. In the mode Free, a cell goes on with the variables of the cells that ran before, and in Top to bottom, everything starts again from the first cell. When a program asks for something, you type it below its output. Find and Replace look through all cells. Undo also takes back a cell that you added, moved, changed into notes or removed.

![A C++ notebook that uses the code of the project](../pictures/notebook.webp)

A cell can also draw charts, show pictures and play sounds with `plot.h`, `picture.h` and `sound.h`, which come with the app. Point at a chart to read its values, click a name to hide its line, and save it as a picture.

![A chart below the cell that draws it, with the values under the pointer](../pictures/charts.webp)

Every other program can do the same. What it draws appears beside its output and grows while it runs, also in the debugger. Drag the edge between them, or hide the drawings with the cross. Programs that CMake, Make or Meson build save a web page instead, as they do outside of Clover Notebook, and so does the safe box.

![Two curves and a picture beside the output of the program that draws them](../pictures/drawn.webp)

Cells know each other and the files of the project: completion, explanations, mistakes, Rename and Go to definition work across all of them.

![Completion and the parameters of a function from the project, in a cell](../pictures/notebook-help.webp)

Notes can have formulas and Mermaid diagrams, as on GitHub. They follow the colors of the theme, and a mistake is shown with its reason.

![A note with formulas and a diagram](../pictures/notebook-formulas.webp)

Breakpoints and steps work in cells too. Debug takes the whole notebook, and "Debug cell" only the chosen cell, with the variables of those that ran before. Without a breakpoint, it stops at the first line. The output stays below its cell.

![A notebook stopped in a loop, with its values beside the code](../pictures/debug-cell.webp)

## Markdown files

A Markdown file opens as a page, as on GitHub: with colored code, formulas, diagrams, notes and warnings. Three small buttons change between the text, the page and both beside each other, and the choice is kept for the next file. Links lead to headings, to other files and to lines of code such as `list.c#L12`. A click on a checkbox changes the file. Pictures of websites aren't loaded, because that would tell their owner who reads. Their words are shown instead.

![A Markdown file beside its text](../pictures/markdown.webp)

## JSON and CSV files

JSON opens as a tree and CSV as a table, with the same three buttons as Markdown. Both only show the file, and a double click goes to the place in the text.

The tree shows every value exactly as it is written, also large numbers and names that appear twice. It finds names and values, copies the path to a value, such as `bodies[2].name`, and says in which line a mistake is. The table finds the separator and the names of the columns by itself, filters and sorts the rows, and tells which lines have too many or too few values.

![A CSV file as a table beside a JSON file as a tree](../pictures/tree-and-table.webp)

## PDF files

A PDF opens as pages, for example the manual of a library or a drawing that your program made. The pages can be made larger with Ctrl and the wheel, and stay sharp. Chapters of the file are listed on the left. Text can be searched, selected and copied. Links lead to other pages or open in the browser, and an address is only opened if it starts with `http`, `https` or `mailto`.

When a program writes the file again, the new version shows by itself, at the same place. A protected file asks for its password, which isn't kept. "Bytes of the file" works here too.

![A PDF with its chapters and a word that was found](../pictures/pdf.webp)

## Any other file

A file that isn't text, such as a program, shows its bytes with the text beside them. "Bytes of the file" in the View menu shows them for every other file too, for example to see how its lines end. A search looks for text or for bytes such as `7F 45`, "Go to line" goes to a place in the file, and the panel beside them says what a C program would read there, for each type. The selection can be copied as bytes, as text or as an array in C.

Only the part on the screen is read, so a file can be larger than the memory. Files over 64 MB open like this even if they are text. The bytes can't be changed here.

![The bytes of a program, with a text that was found in it](../pictures/bytes.webp)

## Export and print

**Code** gets a design of its own: one file, the open tabs, the code of the project or all its files, in four designs and light, dark or black and white. Line numbers, borders, file names, page numbers, a title page and a list of the files can each be turned on or off. The preview is the PDF itself, so it shows exactly what you get. Save writes a PDF, a web page or pictures, and Print hands the pages to your browser, which asks for the printer. The choices stay for the next time.

![Printing the code of a project with a title page](../pictures/print.webp)

![The four designs](../pictures/print-designs.webp)

**A notebook, a Markdown file or code** also becomes one web page with everything inside, in the colors of the window. For notebooks and Markdown, "Print or save as PDF" opens a light version in the browser, and "Print with a design" is there for them too. "Save as a source file" turns a notebook into a C or C++ program that any compiler takes.

![A notebook as a web page and as a PDF](../pictures/export.webp)

## CMake projects

A folder with a `CMakeLists.txt` opens as it is. CMake reads it, and everything follows: Run and Debug build the program of the open file with everything it needs, the editor knows the options of each file, and mistakes in the CMake files show beside the others. The menu beside Run lists the programs, the ways to build, such as Debug and Release, and the presets of the project. When a CMake file changes, it is read again.

What CMake makes stays in the app's own cache folder, never in the project. Reading a project runs code from it, so the app first asks whether you trust the folder.

![A CMake project, stopped at a breakpoint, with its programs and presets](../pictures/cmake.webp)

While you write a CMake file, the app suggests commands, their words, variables, modules, and the targets and files of the project. Pointing at a word explains it, in the words of the CMake that builds the project. `F12` goes to where a target, function or variable comes from, or opens the file.

![Suggestions in a CMake file](../pictures/cmake-help.webp)

CMake comes with the app on Windows and macOS. Where neither the app nor the computer has it, one button gets it, and then the program runs. The same happens when a project asks for a newer CMake than the one there is.

![The question whether to download CMake](../pictures/get-cmake.webp)

## Projects with a Makefile

A folder with a `Makefile` works in the same way, if GNU Make is on the computer. The app asks Make what it would do, without building, and finds the programs, their files and their options. Run lets Make build the program of the open file, the editor knows where the headers are, and a mistake in the Makefile shows with its line. Make writes where it always does, in the project.

To debug a program that the Makefile builds without `-g`, or to run it with checks, the app builds it itself with the same options, in its own cache folder. Without Make, it builds like any other folder.

![The programs of a Makefile beside Run](../pictures/make.webp)

## Meson projects

A folder with a `meson.build` works like a CMake project: its programs and the ways to build them are in the menu beside Run, the editor knows the options of each file, and mistakes in `meson.build` show with their line. Meson and Ninja have to be on the computer. What they make stays in the app's own cache folder.

![A Meson project with its programs and the ways to build them](../pictures/meson.webp)

Other build tools can leave a list of how each file is compiled, `compile_commands.json`. When it is in the folder or in its `build` folder, the app takes the options from there, for the help with code and for the programs that it builds.

## Projects of Code::Blocks and Visual Studio

Open the folder, or the `.cbp`, `.workspace`, `.sln`, `.slnx` or `.vcxproj` file itself. The programs are in the menu beside Run, with the folders, macros, language standard and libraries that the project gives them. Neither IDE has to be installed, also not on a Mac or on Linux. The app only reads these files and never changes them, so the project still opens where it came from.

![A Visual Studio solution with its program in the menu beside Run](../pictures/visual-studio.webp)

A library of the project is built as a part of each program that uses it. The menu beside Run also switches between Debug and Release. Some things stay behind, and Problems tells you: steps before and after a build, for which there are tasks, and paths that only your own Code::Blocks knows. Code written for the compiler of Visual Studio alone may need changes, because the app builds with Clang or GCC. New files have to be added to the project in its own IDE.

## Git and GitHub

Sign in once, pick a repository from a list, never handle an address. Changes, commit and history are on one screen.

![Your repositories in the side bar, and the window for a new one](../pictures/github.webp)

Signing in happens on GitHub's page: the app shows a short code to type there. Those who can't do that use a key. A click downloads a repository and opens it. For someone else's, type its full name, such as `raysan5/raylib`. The first push of a project without a server makes a repository for it, private unless you say otherwise.

When the server has newer commits, the app says so once, and an arrow stays beside the branch until you pull. It asks every few minutes and only over HTTPS, because SSH could ask for a password at any moment. **Look for new commits** in the settings turns this off.

A pull also works while you have changes without a commit. In other places of a file, both come together. If the new commits changed the same lines, the app asks: use the version of the server, see the conflict with both beside each other, or ignore it for now. It asks in the same way when another program changes a file that isn't saved here yet, and there you can also keep yours. A version that gets replaced stays in the history of the file.

Pull requests and issues of the open project have a tab each. Everybody can read the public ones. After signing in, people answer, review, merge and open new ones there.

![A pull request with its conversation](../pictures/pull-request.webp)

A click beside a changed line writes a remark. All remarks are sent together at the end of the review. The branch of a pull request opens with one button, to try it before it is merged.

![Remarks between the changed lines](../pictures/pull-request-files.webp)

![Git panel with changes and history](../pictures/git.webp)

The app already has this much of it: the branch, the changes, what is new in a file, and the commit.

![The Git panel of the app](../pictures/git-changes.webp)

Marks beside the line numbers show what changed since the last commit: green is new, yellow is changed, red is gone. A click on one shows what was there. From there it can go into the next commit alone, or be undone.

![A change shown under its lines](../pictures/change-marks.webp)

When two branches changed the same lines, a click on the file shows three columns: mine, the file as it is now, and what comes in.

- **Take** uses one side, **Both** uses one after the other, and a second click turns their order around. **Neither** leaves both out, and the pencil goes to these lines in the file for something of your own.
- Lines that only one side changed are in the file already. They have a color, so that you see what else came in.
- The arrows, or **Next change**, go from one conflict to the next. **All** takes one side wherever nothing is decided, or starts again.
- **Mark as solved** goes on with the next file. When one side deleted a file, or when it isn't text, you choose a side as a whole.

![A conflict with my lines, the file and what comes in](../pictures/conflicts.webp)

A second branch can be open at the same time, in a folder of its own beside the project. **New branch in a folder of its own** makes one, and a right click on a known branch gives it one. The list of branches then shows all folders. Removing one keeps its branch, and does nothing while the folder has work that would be lost.

Repositories inside of the project, which Git calls submodules, have their own list. It says which ones still have to be downloaded and which are at another commit than the project noted, and brings them there. A click opens one as a project of its own. A file in one shows its changes and its authors beside the lines too, as in its own last commit.

![Branches, the folders of a repository and the repositories inside of it](../pictures/folders.webp)

A project doesn't need Git to be on several computers. **Sync with your other computers** keeps chosen folders and your settings in a private repository of your own GitHub account, which the app makes. It is the one that Clover Notebook in the browser uses, so a project can go on there too.

- A few seconds after a change, it is on GitHub, and your other computers look every minute.
- When a file changed on two computers, yours stays and the other version comes beside it, with **-github** in its name.
- Outputs of notebooks, folders made by tools, links and files over 4 MB stay on their computer. So do the size of the interface and the paths in your settings.
- If someone makes the repository public, nothing goes there anymore until it is private again.
- A project with its own Git isn't offered, because Push already brings it everywhere.

![What is synced on this computer and what waits on the others](../pictures/sync.webp)

Commits opens from the Git panel. Lines show where branches begin and meet. A right click on a commit has everything that can be done with it.

![The commits with their lines](../pictures/commits.webp)

**Git > More > Tidy up your commits…** is for the moment before a push. Drag a commit to another place, make it a part of the one below, write a better message or leave it out. The window tries every order at once and says which commit can't stand where, so nothing ever stops in the middle. Only commits that no server has are in the list. Until you press the button nothing changes, and afterwards one click puts everything back.

![A correction becomes a part of the commit that it corrects](../pictures/tidy-commits.webp)

After the line of the cursor, grey words say who wrote it, when and in which commit. A click opens that commit. "Who wrote each line" shows it for the whole file in a column beside the code.

![Who wrote each line](../pictures/authors.webp)

While you read code, macros, fields and parameters have colors of their own. Every use of the name at the cursor is marked, and the places that change it a bit stronger. Before a number or a text in a call stands the name of its parameter, in grey. What an `#if` leaves out is paler. Each of these can be turned off.

![Code with its names explained](../pictures/meaning.webp)

## Code together

**File > Code together**, or the two people in the title bar, shares the open project. You get a link and send it privately. Up to 15 people can join at once, in this app or in [Clover Notebook in the browser](https://ide.clover-notebook.net), and nobody needs an account.

![Three people in the same file, with their names at their cursors](../pictures/together.webp)

- **You let each person in**, to edit or only to look. Compare the code on both screens before you say yes. Later you can change that, or remove someone.
- **Everyone sees who is where**: a cursor with its name in the text, and small circles beside the files. A click on a person goes to them.
- **Undo only takes back what you wrote yourself.** Outputs, breakpoints and settings stay with each person, and everyone builds and runs on their own computer.
- **When the connection breaks, go on writing.** It is sent once the connection is back, within three minutes.

As a guest, you get the files in a folder of their own beside your work. At the end, **Keep a copy** makes them a project of yours. Otherwise they stay for two weeks.

Everything is encrypted from computer to computer. A relay passes it on, but can't read it and stores nothing. These never leave your computer: files that Git ignores, files with keys such as `.env`, and the outputs of notebooks. Whoever you let in can keep a copy of all others.

Code from someone else is code from a stranger until you looked at it, so the app asks before a guest runs it for the first time. When a guest changes a file that says how your project is built, such as `CMakeLists.txt`, nothing uses it before you agreed.

A project can have up to 3,000 files and 20 MB. Closing it, or the app, ends it for everyone.

## Settings

Groups on the left, search on top. Everything can also be edited as a text file and shared between computers. All the fun is in one place, with one switch to turn it off.

![Settings, the Look page](../pictures/settings.webp)

### Languages

The whole app, its messages and both tutorials come in the 11 languages of the web IDE. At first it speaks the one of the system, and a choice in the settings counts at once. Code, the words of compilers and Git, and what the app writes into your files stay as they are. No native speaker has checked the translations yet.

![The languages in the settings](../pictures/languages.webp)

**Settings > Shortcuts** has every command. Click one and press the keys that you want for it. If another command has them, the window says which one, and it only loses them once you agree. A field finds commands by their name or by their keys, and an arrow brings back the usual ones. The set of VS Code or CLion can still be the start, and what you changed stays yours.

![Pressing new keys for a command](../pictures/shortcuts.webp)

In Arabic, everything is arranged from right to left, except for code:

![A program in the Arabic app](../pictures/arabic.webp)

## The terminal

**Ctrl+F** in a terminal finds words in everything that a program wrote, the last one first. On a Mac it is **Cmd+F**. A name such as `main.c:12:5` gets a line under the mouse, and a click opens the file there. Addresses of web pages open in the browser.

![Words found in the output of a program](../pictures/terminal-find.webp)

## In a terminal

`clover` builds, runs and tests programs without the window, with the compiler, the settings and the libraries of the app. It suits people who live in a terminal, scripts, and computers without a screen.

| Command                                | What it does                                                       |
| -------------------------------------- | ------------------------------------------------------------------ |
| `clover run`                           | Builds the project of this folder and runs its program             |
| `clover run main.c -- one two`         | Runs one file, with arguments for the program                      |
| `clover run notes.ccnb`                | Runs all cells of a notebook. The file stays as it is              |
| `clover build server`                  | Only builds. `server` is a program of the project                  |
| `clover test`                          | Builds the tests and runs them                                     |
| `clover test parser`                   | Only tests with this word in their name, or in this folder or file |
| `clover time main.c`                   | Measures how fast a program is                                     |
| `clover time --compare`                | Measures it again with `--fast`, and says what that brings         |
| `clover list`                          | Shows the programs that it finds                                   |
| `clover run --checks`                  | Stops at the first mistake with memory or arithmetic               |
| `clover build --fast`                  | Lets the compiler make the program fast                            |
| `clover build --compiler /usr/bin/gcc` | Uses another compiler                                              |

It follows `clover-project.json` with its tasks, CMake, Meson and Makefiles, and downloads a library that a program needs. Mistakes have the form of every compiler, such as `main.c:3:5: error: …`, so other editors can read them. The program keeps the terminal for itself, and its exit code comes back.

- **Windows:** the installer adds it to terminals, unless someone unticks that. A terminal that was already open doesn't know it yet.
- **Linux:** it comes with every package.
- **macOS:** it is inside the app. This makes it known to every terminal: `sudo mkdir -p /usr/local/bin && sudo ln -s "/Applications/Clover Notebook.app/Contents/MacOS/clover" /usr/local/bin/clover`.

Tests of every framework that the app knows work, also those that CMake or Meson list. A failed one shows where it failed, and the exit code is 0 only if all went well, so it suits servers that check each commit:

```text
✓ squares numbers
✗ is wrong
tests/a.cpp:5: error: square(2) == 5
4 == 5

1 failed, 1 passed (2.61 s)
```

It also runs all cells of a notebook: `clover run notes.ccnb`.

## Settings of a project

A project can need C11, a macro or folders for its headers on every computer. **Build, Settings of this project** or a click on the standard in the status bar opens this window. What isn't chosen here follows your own settings. The choices are in `clover-project.json`, the file that the web IDE also reads: it takes the folders and macros from it and leaves the rest alone. In a CMake, Meson or Make project the window says that these files decide.

![The settings of a project](../pictures/project-settings.webp)

## When Windows blocks a program

See [chapter 4](4-windows-blocking.md) for what is behind it.

![The window that explains the block and offers two ways on](../pictures/blocked.webp)

## Still to draw

Search results, performance view, the first-use setup, and narrow windows.
