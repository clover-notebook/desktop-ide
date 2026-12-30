# 6. Licenses

**Our code is MIT, all of it.** You can use, change and sell what is built from it, and anything you make with the app is yours.

_Decided by Celeste on 26 December 2026: our code MIT, every included part permissive, never GPL. On 27 December 2026: three small parts under Mozilla's license are fine too, unchanged._

**Every part inside the app can't be MIT.** No C or C++ IDE could be. The compiler is the clearest case: Clang, LLD, clangd and LLDB use the Apache 2.0 license with an exception made for compilers.

## What that changes in practice

Very little. All the parts we include are free for any use, also commercial, with no duty to publish your code.

| License                         | Where                                                                                                       | What it asks                                                                                     |
| ------------------------------- | ----------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| MIT, BSD, ISC, Zlib             | Most Rust packages, many libraries                                                                          | Keep the notice                                                                                  |
| Apache 2.0                      | GPUI, GPUI Kit, many Rust packages                                                                          | Keep the notice. Also protects against patent claims                                             |
| Apache 2.0 with LLVM exception  | Clang, LLD, clangd, LLDB, libc++, Wasmtime                                                                  | The same, and nothing at all for programs you compile                                            |
| Unicode, CC0, Boost             | Small packages                                                                                              | Keep the notice, or nothing                                                                      |
| LGPL 2.1                        | About 90 Windows headers from Wine                                                                          | They stay unchanged. Programs that use them are free                                             |
| MPL 2.0                         | Three parts that read CSS for diagrams, the spell checker and its French dictionary, two tools for building | Link to their source, publish changes to their files. We make none                               |
| Apple Public Source License 2.0 | The headers of macOS, such as `stdio.h`, in the app for the Mac                                             | Keep the notice, share changes to them. We make none and leave out those of other parts of macOS |
| SIL Open Font License           | The fonts for code, texts and formulas                                                                      | Keep the notice and the name of the font                                                         |

## Rules we set

- **No GPL inside the app.** Where Git is needed, we use a library with a permissive license, or the Git already on the computer.
- An automatic check refuses a new part whose license isn't on the list.
- **Help > Licenses** shows the notice of every part. `packaging/licenses.sh` makes that page for the installer.
- Apple's headers are the other parts whose license Celeste accepted by name, on 29 December 2026. Every C program for a Mac needs them, and Apple publishes them as open source.
- The one exception is a set of headers inside the Windows compiler, such as `d3d9.h` and `xinput.h`. They come from the Wine project under the LGPL, and every compiler built on MinGW-w64 has them. They describe Windows to a program, are sent unchanged as source, and put no condition on what you build.

An "MIT or Apache only" list for window toolkits doesn't help either: every Rust toolkit that works on the three systems brings in some Apache 2.0 parts.

## The symbols of the systems

Only one of the three beside the download buttons in the README is the real one.

- **Linux:** Tux, by Larry Ewing, who made it with The GIMP. Anyone may use and change it if they name both when asked. The drawing comes from [Simple Icons](https://simpleicons.org) (CC0).
- **Windows:** [Microsoft](https://www.microsoft.com/en-us/legal/intellectualproperty/trademarks) asks for a license before anyone uses its logo. Ours is a plain window.
- **Mac:** [Apple](https://www.apple.com/legal/intellectual-property/guidelinesfor3rdparties.html) doesn't allow its logo without a license, nor a variation of it. Ours is a plain laptop.
