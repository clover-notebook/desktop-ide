//! The files that a program may open when it runs, such as pictures and sounds.

use std::fs;
use std::io;
use std::path::Path;

use clover_toolchain::language;
use clover_workspace::files;

/// Something in the folder where the program runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub name: String,
    pub is_folder: bool,
    pub files: usize,
    pub bytes: u64,
    /// The code names it.
    pub is_used: bool,
}

/// Files that are only there to build a program or to work on it.
const FOR_BUILDING: &[&str] = &[
    "cmakelists.txt",
    "cmakepresets.json",
    "makefile",
    "gnumakefile",
    "meson.build",
    "meson_options.txt",
    "meson.options",
    "clover-project.json",
    "compile_commands.json",
    "vcpkg.json",
    "conanfile.txt",
    "conanfile.py",
];
const FOR_BUILDING_BY_END: &[&str] = &[
    "ccnb",
    "cppcnb",
    "o",
    "obj",
    "a",
    "lib",
    "so",
    "dll",
    "dylib",
    "exe",
    "pdb",
    "cmake",
    "cbp",
    "workspace",
    "sln",
    "slnx",
    "vcxproj",
    "filters",
    "user",
    "layout",
    "depend",
    "mk",
];

pub(crate) fn is_for_building(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_lowercase();
    let end = path.extension().unwrap_or_default().to_string_lossy();
    name.starts_with('.')
        || language::of_source(path).is_some()
        || language::is_header(path)
        || FOR_BUILDING.contains(&name.as_str())
        || FOR_BUILDING_BY_END.contains(&end.to_lowercase().as_str())
}

/// Everything in a folder that could belong to the program. `sources` are the texts of the
/// project's code.
pub fn find(folder: &Path, sources: &[String]) -> io::Result<Vec<Content>> {
    let used: Vec<_> = sources.iter().flat_map(|text| first_parts(text)).collect();
    let mut found = Vec::new();
    for entry in files::list(folder)? {
        if files::is_generated(&entry.name)
            || entry.name.starts_with('.')
            || is_for_building(&entry.path)
        {
            continue;
        }
        let mut content = Content {
            is_used: used
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&entry.name)),
            name: entry.name,
            is_folder: entry.is_folder,
            files: 0,
            bytes: 0,
        };
        for file in inside(&entry.path, entry.is_folder) {
            content.files += 1;
            content.bytes += fs::metadata(file).map_or(0, |facts| facts.len());
        }
        if content.files > 0 {
            found.push(content);
        }
    }
    // What the code names comes first. The rest keeps its order.
    found.sort_by_key(|content| !content.is_used);
    Ok(found)
}

/// The files in a folder that are not only for building.
pub(crate) fn inside(path: &Path, is_folder: bool) -> Vec<std::path::PathBuf> {
    const MOST: usize = 50_000;
    if !is_folder {
        return vec![path.to_owned()];
    }
    let mut all = files::all(path, MOST);
    all.retain(|file| !is_for_building(file));
    all
}

/// The first part of every path in the texts of some code: `assets` of
/// `LoadTexture("assets/ball.png")`.
fn first_parts(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in source.lines() {
        if line.trim_start().starts_with("#include") {
            continue;
        }
        // Good enough without knowing the language: a wrong one only names no file.
        for text in line.split('"').skip(1).step_by(2) {
            let text = text.replace("\\\\", "/");
            let mut parts = text.split('/').filter(|part| !matches!(*part, "" | "."));
            if let Some(first) = parts.next() {
                found.push(first.to_owned());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_files_the_code_names() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for name in [
            "main.c",
            "util.h",
            "Makefile",
            "README.md",
            "levels.txt",
            "assets/ball.png",
            "assets/make.c",
            "src/more.c",
            "build/out.txt",
            ".git/config",
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "four").unwrap();
        }
        let code = "#include \"README.md\"\nLoadTexture(\"./Assets\\\\ball.png\"); fopen(\"levels.txt\", \"r\");";
        let found = find(root, &[code.to_owned()]).unwrap();
        let short: Vec<_> = found
            .iter()
            .map(|it| (it.name.as_str(), it.files, it.bytes, it.is_used))
            .collect();
        assert_eq!(
            short,
            [
                ("assets", 1, 4, true),
                ("levels.txt", 1, 4, true),
                ("README.md", 1, 4, false)
            ]
        );
    }
}
