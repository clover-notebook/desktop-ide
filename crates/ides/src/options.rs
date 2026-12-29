//! Options of the compiler and the linker, whoever wrote them.

use std::path::Path;
use std::process::Stdio;

use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::Language;
use clover_toolchain::process;

use crate::place;

/// Libraries that only Windows has. A program can still work elsewhere without them.
const OF_WINDOWS: &[&str] = &[
    "advapi32",
    "bcrypt",
    "comctl32",
    "comdlg32",
    "crypt32",
    "d2d1",
    "d3d11",
    "d3d12",
    "d3dcompiler",
    "dbghelp",
    "dwmapi",
    "dwrite",
    "dxgi",
    "dxguid",
    "gdi32",
    "gdiplus",
    "glu32",
    "imm32",
    "iphlpapi",
    "kernel32",
    "msimg32",
    "ntdll",
    "odbc32",
    "odbccp32",
    "ole32",
    "oleaut32",
    "opengl32",
    "psapi",
    "rpcrt4",
    "setupapi",
    "shell32",
    "shlwapi",
    "urlmon",
    "user32",
    "userenv",
    "uuid",
    "uxtheme",
    "version",
    "wininet",
    "winmm",
    "winspool",
    "ws2_32",
    "wsock32",
    "mingw32",
];

/// Whether an option isn't about the other language.
pub fn is_for(option: &str, language: Language) -> bool {
    match option.strip_prefix("-std=") {
        Some(standard) => standard.contains("++") == (language == Language::Cpp),
        None => true,
    }
}

/// What the linker gets for a library, by any of the names that people write.
pub fn link(name: &str, folder: &Path, compiler: &Compiler) -> Option<String> {
    let name = name.trim();
    if name.starts_with('-') {
        return Some(name.to_owned());
    }
    if name.contains(['/', '\\']) {
        return Some(place(folder, name).to_string_lossy().into_owned());
    }
    let base = base(name);
    let is_there = compiler.for_windows || !OF_WINDOWS.contains(&base.to_lowercase().as_str());
    (!base.is_empty() && is_there).then(|| format!("-l{base}"))
}

/// The name of a library without what the systems put around it.
pub fn base(name: &str) -> &str {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let endings = [".dll.a", ".a", ".lib", ".so", ".dll", ".dylib"];
    let ending = endings.iter().find_map(|ending| name.strip_suffix(ending));
    match ending {
        Some(name) => name.strip_prefix("lib").unwrap_or(name),
        None => name,
    }
}

/// An option as someone wrote it, or what the program in backquotes answers, such as
/// `` `pkg-config --cflags gtk4` ``. The error is the command that didn't work.
pub fn answered(option: &str, folder: &Path) -> Result<Vec<String>, String> {
    let option = option.trim();
    let Some(line) = option
        .strip_prefix('`')
        .and_then(|rest| rest.strip_suffix('`'))
    else {
        return Ok(clover_make::shell::commands(option)
            .into_iter()
            .flatten()
            .collect());
    };
    let failed = || line.to_owned();
    let words: Vec<&str> = line.split_whitespace().collect();
    let (program, words) = words.split_first().ok_or_else(failed)?;
    if !program.ends_with("-config") {
        return Err(failed());
    }
    let output = process::command(Path::new(program))
        .args(words)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| failed())?;
    if !output.status.success() {
        return Err(failed());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(clover_make::shell::commands(&text)
        .into_iter()
        .flatten()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_library_by_all_its_names() {
        for name in ["libz.a", "z.lib", "z", "../bin/libz.dll.a", "..\\z.lib"] {
            assert_eq!(base(name), "z", "{name}");
        }
        assert_eq!(base("libpng"), "libpng");
    }

    #[test]
    fn only_asks_the_programs_that_know_options() {
        let here = Path::new(".");
        assert_eq!(
            answered("-DA=\"b c\" -Wall", here).unwrap(),
            ["-DA=b c", "-Wall"]
        );
        assert_eq!(answered("`rm x`", here), Err("rm x".into()));
        assert!(answered("`no-such-config --cflags`", here).is_err());
    }
}
