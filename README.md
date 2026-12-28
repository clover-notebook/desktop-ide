# Clover Notebook for the desktop

A free, open source IDE for C and C++, made in Rust for Windows, macOS and Linux. The compiler, the debugger, notebooks and libraries come with it.

**Version 0.1 is being built and there is nothing to install yet.** The app already opens, edits, builds and runs C and C++ programs and notebooks. Until it is ready, use Clover Notebook in the browser: [ide.clover-notebook.net](https://ide.clover-notebook.net).

![The app with a C++ project, its files, and the program running in the terminal below](docs/pictures/app-dark.webp)

**[Read the book of the app →](docs/book/README.md)**

It says what the app will do, in which version, how each screen looks, how it is built and what we can't promise.

## Try it

It needs [Rust](https://rustup.rs) and, for now, Clang or GCC on your computer. Linux also needs the packages listed in [AGENTS.md](AGENTS.md#set-up-and-check).

```sh
cargo run --release -p clover-notebook
```

License: [MIT](LICENSE).
