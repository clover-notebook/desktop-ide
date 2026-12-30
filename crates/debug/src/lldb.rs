//! Finds LLDB, in the form that speaks the protocol of VS Code (DAP).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use clover_toolchain::compiler::Compiler;

/// The newest name first. It was called lldb-vscode up to version 17.
const NAMES: [&str; 2] = ["lldb-dap", "lldb-vscode"];

/// The one that belongs to the compiler if there is one, because it knows the
/// newest things that this compiler writes.
pub fn find(compiler: &Compiler) -> Option<PathBuf> {
    if let Some(wsl) = compiler.linux() {
        let known = NAMES.iter().find_map(|name| wsl.program(name));
        return known.or_else(|| wsl.programs().iter().find_map(|it| newest_numbered(it)));
    }
    let beside = |path: &Path| path.parent().map(Path::to_owned);
    // Linux keeps its tools beside the real compiler, away from the links to them.
    let real = compiler.c.canonicalize().ok();
    let own = [beside(&compiler.c), real.as_deref().and_then(beside)];
    let path = env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = own
        .into_iter()
        .flatten()
        .chain(usual_folders())
        .chain(env::split_paths(&path))
        .filter(|folder| folder.is_absolute())
        .collect();
    folders.iter().find_map(|folder| {
        NAMES
            .iter()
            .map(|name| folder.join(format!("{name}{}", env::consts::EXE_SUFFIX)))
            .find(|program| program.is_file())
            .or_else(|| newest_numbered(folder).filter(|_| cfg!(target_os = "linux")))
    })
}

fn usual_folders() -> Vec<PathBuf> {
    let folders: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/Library/Developer/CommandLineTools/usr/bin",
            "/Applications/Xcode.app/Contents/Developer/usr/bin",
            "/opt/homebrew/opt/llvm/bin",
        ]
    } else if cfg!(windows) {
        &[r"C:\Program Files\LLVM\bin"]
    } else {
        &["/usr/bin", "/usr/local/bin"]
    };
    folders.iter().map(PathBuf::from).collect()
}

/// Debian and Ubuntu name it with its version, such as `lldb-dap-18`.
fn newest_numbered(folder: &Path) -> Option<PathBuf> {
    let found = fs::read_dir(folder).ok()?.flatten().filter_map(|entry| {
        let name = entry.file_name();
        let (base, number) = name.to_str()?.rsplit_once('-')?;
        let number: u32 = number.parse().ok()?;
        NAMES.contains(&base).then(|| (number, entry.path()))
    });
    found.max().map(|(_, path)| path)
}
