//! The newest first. Each needs a banner that looks unlike the ones before.

use super::{News, Tone};

pub const NEWS: &[News] = &[
    News {
        version: "0.2.0",
        title: "Fifteen more libraries, one click each",
        text: "A website from your program with Crow, ZIP files with miniz, boxes and lines with ImNodes. All tried by us first.",
        details: &[
            "Crow answers in the browser in a few lines, and rlImGui puts sliders over a game with raylib.",
            "STC gives C lists, maps and strings. CTRE lets the compiler check your patterns.",
            "Also new: argparse, inih, rapidcsv, Clipper2, TinyExpr, NanoSVG, Monocypher, indicators and unordered_dense.",
        ],
        tone: Tone::Function,
        drawing: r#"<rect x="34" y="12" width="62" height="24" rx="6" fill="tone" fill-opacity="0.2"/><rect x="34" y="50" width="62" height="24" rx="6" fill="tone" fill-opacity="0.2"/><rect x="146" y="28" width="66" height="30" rx="6" fill="tone" fill-opacity="0.35"/><rect x="256" y="31" width="34" height="24" rx="6" fill="tone"/><path d="M96 24C122 24 120 38 146 38M96 62C122 62 120 48 146 48M212 43H256" stroke-width="3"/><g fill="surface"><circle cx="96" cy="24" r="4"/><circle cx="96" cy="62" r="4"/><circle cx="146" cy="38" r="4"/><circle cx="146" cy="48" r="4"/><circle cx="212" cy="43" r="4"/><circle cx="256" cy="43" r="4"/></g>"#,
    },
    News {
        version: "0.2.0",
        title: "Where did all the memory go?",
        text: "Run your program once and see which line asked for its memory, how much it had at its peak, and what it never gave back.",
        details: &[
            "Choose Build > Other ways to run > Run and measure its memory. Nothing has to be installed.",
            "The curve shows the memory from start to end. The picture below it shows who is behind it.",
            "Also new: compare two folders. Choose both in the Explorer, right click, Compare the two.",
        ],
        tone: Tone::Type,
        drawing: r#"<path d="M30 74V60H58V44H92V30H118V62H132V38H166V20H196V66H210V28H246V12H284V74Z" fill="tone" fill-opacity="0.16" stroke="none"/><path d="M30 60H58V44H92V30H118V62H132V38H166V20H196V66H210V28H246V12H284" stroke-width="3"/><path d="M30 75H290" opacity="0.5"/><circle cx="265" cy="12" r="5" fill="surface"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Nearly 3,000 libraries, one search",
        text: "curl, OpenSSL, Boost, OpenCV: whatever vcpkg has, you now find and install in Libraries, without a single command.",
        details: &[
            "Choose More from vcpkg and get its list once. After that, the search finds them beside ours.",
            "Include the header and press Run. Everything that the library needs comes along.",
            "CMake projects find them with find_package. A button shows the lines for it.",
        ],
        tone: Tone::Number,
        drawing: r#"<g fill="tone" fill-opacity="0.12" stroke-opacity="0.5"><rect x="30" y="10" width="26" height="18" rx="4"/><rect x="64" y="10" width="26" height="18" rx="4"/><rect x="98" y="10" width="26" height="18" rx="4"/><rect x="30" y="34" width="26" height="18" rx="4"/><rect x="64" y="34" width="26" height="18" rx="4"/><rect x="98" y="34" width="26" height="18" rx="4"/><rect x="30" y="58" width="26" height="18" rx="4"/><rect x="64" y="58" width="26" height="18" rx="4"/><rect x="98" y="58" width="26" height="18" rx="4"/></g><path d="M140 43H190M181 35L190 43L181 51"/><rect x="206" y="18" width="68" height="50" rx="8" fill="surface"/><path d="M226 43L236 53L256 32" stroke-width="4"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Your colors, in color",
        text: "Colors in your code show what they look like. Right click one, move a slider, and the numbers follow.",
        details: &[
            "It knows raylib, SDL, SFML, Dear ImGui, OpenGL, texts such as \"#ff8800\" and colors of the terminal.",
            "Put the mouse on a number to see it in hexadecimal and in bits, or what 0.1f really is.",
            "Write list.for, x > 0.if or size.print, press Enter, and it becomes the loop, the condition or the line.",
        ],
        tone: Tone::String,
        drawing: r#"<rect x="40" y="14" width="240" height="56" rx="9" fill="surface"/><path d="M56 30H92M56 46H80" opacity="0.6"/><rect x="104" y="22" width="34" height="15" rx="4" fill="tone" fill-opacity="0.15"/><rect x="144" y="22" width="34" height="15" rx="4" fill="tone" fill-opacity="0.35"/><rect x="184" y="22" width="34" height="15" rx="4" fill="tone" fill-opacity="0.6"/><rect x="224" y="22" width="34" height="15" rx="4" fill="tone"/><path d="M104 54H258" stroke-width="5" opacity="0.35"/><path d="M104 54H198" stroke-width="5"/><circle cx="198" cy="54" r="8" fill="surface"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Read your output, not scroll it",
        text: "Find words in everything your program wrote, and click main.c:12 in the output to be at line 12.",
        details: &[
            "Press Ctrl+F in the terminal, or Cmd+F on a Mac. The last match comes first.",
            "Addresses of web pages open in your browser.",
            "Long lines that take several rows are found too.",
        ],
        tone: Tone::Function,
        drawing: r#"<rect x="60" y="8" width="200" height="68" rx="8" fill="surface"/><path d="M76 24H130M76 38H112M142 38H170M76 52H96M76 65H150" opacity="0.6"/><rect x="100" y="46" width="52" height="12" rx="3" fill="tone" fill-opacity="0.35"/><path d="M106 52H146"/><circle cx="212" cy="36" r="13"/><path d="M221 46L233 58" stroke-width="4"/>"#,
    },
    News {
        version: "0.2.0",
        title: "The boring part writes itself",
        text: "Constructor, getters, setters, comparisons, printing: tick what your class needs and see the code before you take it.",
        details: &[
            "Put the cursor in a class and choose Edit > Refactor > Write functions for the type.",
            "It writes modern C++ if your project does, and follows the names that you already use.",
            "Structures in C get functions too, which make, compare and print one.",
        ],
        tone: Tone::Type,
        drawing: r#"<rect x="36" y="14" width="96" height="56" rx="7" fill="surface"/><path d="M48 28H84M48 41H108M48 54H96"/><path d="M144 42H172M164 35L172 42L164 49" opacity="0.7"/><rect x="184" y="6" width="104" height="72" rx="7" fill="tone" fill-opacity="0.16"/><path d="M196 20L200 24L207 16M196 36L200 40L207 32M196 52L200 56L207 48M196 67L200 71L207 63"/><path d="M216 21H272M216 37H256M216 53H266M216 68H248" opacity="0.7"/>"#,
    },
    News {
        version: "0.2.0",
        title: "What the processor really does",
        text: "See the machine code of your file beside its text, while you type and before you run anything.",
        details: &[
            "Each instruction has the color of its line. Click one to go there, or move the cursor to see what a line became.",
            "Switch from -O0 to -O3 with a click and watch loops change or disappear.",
            "Put the mouse on an instruction to read what it does. Notebooks work too. It is in the menu View > Show this file as.",
        ],
        tone: Tone::Keyword,
        drawing: r#"<rect x="128" y="10" width="64" height="64" rx="8" fill="surface"/><rect x="144" y="26" width="32" height="32" rx="4" fill="tone" fill-opacity="0.3"/><path d="M142 10V2M160 10V2M178 10V2M142 74V82M160 74V82M178 74V82"/><path d="M128 28H98V20H62M128 42H50M128 56H98V64H72" opacity="0.7"/><path d="M192 28H222V20H254M192 42H270M192 56H222V64H244" opacity="0.7"/><circle cx="60" cy="20" r="3" fill="tone"/><circle cx="48" cy="42" r="3" fill="tone"/><circle cx="70" cy="64" r="3" fill="tone"/><circle cx="256" cy="20" r="3" fill="tone"/><circle cx="272" cy="42" r="3" fill="tone"/><circle cx="246" cy="64" r="3" fill="tone"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Pick your own keys",
        text: "Click a command in Settings > Shortcuts, press the keys you like, done.",
        details: &[
            "If another command has these keys, you see which one before it loses them.",
            "Look for a command by its name or by its keys, and bring back the usual ones at any time.",
            "Search everything also finds settings now, and shows you where they are.",
        ],
        tone: Tone::Number,
        drawing: r#"<g fill="surface"><rect x="66" y="18" width="58" height="30" rx="6"/><rect x="132" y="18" width="34" height="30" rx="6"/><rect x="174" y="22" width="34" height="30" rx="6" fill="tone" fill-opacity="0.25"/><rect x="216" y="18" width="34" height="30" rx="6"/><rect x="96" y="56" width="124" height="18" rx="6"/></g><path d="M78 34H100M144 33H154M228 33H238" opacity="0.6"/><path d="M186 42L191 32L196 42M188 39H194"/><path d="M191 6V14M180 9L183 15M202 9L199 15" opacity="0.7"/>"#,
    },
    News {
        version: "0.2.0",
        title: "36 more libraries",
        text: "Lua for scripts, FTXUI for the terminal, Chipmunk for physics, YAML, TOML, Zstandard and many more. One click each.",
        details: &[
            "Games and windows: Chipmunk, Flecs, raylib-cpp, tinyobjloader, raygui, Nuklear, Clay, ImGuizmo, ENet and cgltf.",
            "Data and internet: yaml-cpp, toml++, yyjson, TinyXML-2, cereal, Zstandard, PCRE2, libuv and libsodium.",
            "For every program: Lua, QuickJS, FTXUI, Taskflow, range-v3, cxxopts, uthash and Google Benchmark. If yours lacks one, a line above the code offers it.",
        ],
        tone: Tone::String,
        drawing: r#"<path d="M48 68H272" opacity="0.5"/><g fill="surface"><rect x="62" y="22" width="16" height="46" rx="2"/><rect x="80" y="14" width="13" height="54" rx="2"/><rect x="95" y="28" width="18" height="40" rx="2"/><rect x="146" y="20" width="14" height="48" rx="2"/><rect x="162" y="30" width="19" height="38" rx="2"/><rect x="214" y="16" width="15" height="52" rx="2"/><rect x="231" y="26" width="18" height="42" rx="2"/></g><path d="M62 30H78M80 22H93M146 58H160M214 26H229M231 58H249" opacity="0.6"/><path d="M118 68L127 27L141 30L132 68Z" fill="tone" fill-opacity="0.3"/><path d="M185 68L190 22L204 24L199 68Z" fill="tone" fill-opacity="0.3"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Notebooks change like programs",
        text: "Turn lines of a cell into a function, give a value a name or change what a function takes. Every cell follows.",
        details: &[
            "A new function gets a cell of its own, right above the one you are in.",
            "Other names and other parameters reach notebooks that are closed too.",
            "Look for deeper mistakes follows your code from one cell to the next.",
        ],
        tone: Tone::Function,
        drawing: r#"<rect x="66" y="10" width="112" height="24" rx="5" fill="surface"/><path d="M76 18H112M76 26H98" opacity="0.5"/><rect x="66" y="44" width="112" height="28" rx="5" fill="surface"/><path d="M76 53H134M76 63H104" opacity="0.5"/><rect x="120" y="16" width="48" height="12" rx="3" fill="tone" fill-opacity="0.3"/><path d="M178 22C206 22 200 58 184 58M191 51L184 58L191 65"/><rect x="218" y="26" width="42" height="30" rx="5" fill="surface"/><path d="M233 33C228 33 231 41 226 41C231 41 228 49 233 49M245 33C250 33 247 41 252 41C247 41 250 49 245 49"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Every library has its own page",
        text: "Click on a library to see what it is for and what it can look like, before you install it.",
        details: &[
            "Pictures of what its example shows, the code of that example and links to its documentation.",
            "A program that lacks several libraries gets them with one button, and the examples get theirs by themselves.",
            "A line above the code shows how far a download is. If you press Run too early, it starts as soon as everything is there.",
        ],
        tone: Tone::Accent,
        drawing: r#"<rect x="112" y="12" width="96" height="60" rx="6" fill="surface"/><path d="M112 25H208" stroke-width="1"/><path d="M122 62L140 41L152 54L162 45L178 62Z" fill="tone" fill-opacity="0.25"/><circle cx="165" cy="36" r="4" fill="tone"/><path d="M186 36H200M186 44H198M186 52H200M186 60H194" opacity="0.5"/><rect x="60" y="22" width="34" height="40" rx="5" fill="surface" opacity="0.5"/><rect x="226" y="22" width="34" height="40" rx="5" fill="surface" opacity="0.5"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Only what you can use",
        text: "The menus are short now, and buttons that would do nothing right now are hidden until they are useful.",
        details: &[
            "The bar on the left and the settings only show what fits your folder and your choices.",
            "Searching in all files is a small window that floats over your code.",
            "Panels, menus and folders open and close softly. Settings > Appearance has the speed.",
        ],
        tone: Tone::Function,
        drawing: r#"<rect x="70" y="14" width="78" height="54" rx="7" fill="surface"/><path d="M82 28H128M82 41H136M82 54H120"/><path d="M166 41H190M183 34L190 41L183 48" opacity="0.6"/><rect x="208" y="24" width="52" height="34" rx="7" fill="surface"/><path d="M219 36H246M219 46H240"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Git comes with one click",
        text: "If your computer has no Git, a button downloads it. No installer and no terminal.",
        details: &[
            "It only belongs to Clover Notebook and changes nothing else on your computer.",
            "The menus for GitHub appear once you have signed in.",
        ],
        tone: Tone::Number,
        drawing: r#"<path d="M40 56H280"/><path d="M92 56C112 56 112 24 134 24H196C218 24 218 56 238 56"/><g fill="surface"><circle cx="66" cy="56" r="6"/><circle cx="92" cy="56" r="6"/><circle cx="140" cy="24" r="6"/><circle cx="190" cy="24" r="6"/><circle cx="238" cy="56" r="6"/></g><circle cx="238" cy="56" r="2" fill="tone"/><path d="M165 38V60M157 53L165 61L173 53" stroke-width="2.4"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Code::Blocks and Visual Studio",
        text: "Open the folder of such a project and run its programs. You need neither of the two.",
        details: &[
            "It reads .cbp, .workspace, .sln, .slnx and .vcxproj files with their options, and never changes them.",
            "Your own libraries can now be added to projects with CMake too.",
        ],
        tone: Tone::Keyword,
        drawing: r#"<g fill="surface"><rect x="78" y="16" width="22" height="22" rx="4"/><rect x="104" y="16" width="22" height="22" rx="4"/><rect x="78" y="42" width="22" height="22" rx="4"/><rect x="104" y="42" width="22" height="22" rx="4" fill="tone" fill-opacity="0.35"/></g><path d="M144 40H176M168 32L176 40L168 48"/><rect x="194" y="14" width="60" height="52" rx="7" fill="surface"/><path d="M216 30L234 40L216 50Z" fill="tone"/>"#,
    },
    News {
        version: "0.2.0",
        title: "Clover in your terminal",
        text: "The command clover builds and runs the same projects without the window.",
        details: &[
            "Write clover run, clover build or clover test in the folder of a project.",
            "It also runs notebooks, for example clover run notes.ccnb.",
        ],
        tone: Tone::String,
        drawing: r#"<rect x="84" y="10" width="152" height="60" rx="7" fill="surface"/><path d="M84 23H236" stroke-width="1"/><path d="M98 34L105 40L98 46" stroke-width="2.2"/><path d="M113 46H128" stroke-width="2.2"/><path d="M98 58H150M158 58H176" opacity="0.5"/><circle cx="94" cy="16.500" r="1.500" fill="tone"/><circle cx="101" cy="16.500" r="1.500" fill="tone"/>"#,
    },
    News {
        version: "0.1.0",
        title: "The first version",
        text: "Clover Notebook as an app for Windows, macOS and Linux, with the compiler and the debugger inside.",
        details: &[
            "Programs, notebooks and projects in C and C++, with Git, tests, a profiler and libraries.",
            "Sync keeps your files and settings the same on several computers and in the web IDE.",
        ],
        tone: Tone::Type,
        drawing: r#"<path d="M0 62C50 40 80 74 130 54S220 36 320 60" opacity="0.5"/><path d="M0 70C60 52 100 78 160 62S250 50 320 70" opacity="0.5"/><g fill="surface" stroke-width="2"><circle cx="152" cy="27" r="9"/><circle cx="168" cy="27" r="9"/><circle cx="152" cy="43" r="9"/><circle cx="168" cy="43" r="9"/></g><path d="M160 48C161 56 164 61 170 65" stroke-width="2"/>"#,
    },
];
