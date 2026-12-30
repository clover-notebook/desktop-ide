//! Writes a CMake file that gets a library and builds it, from the same recipe that the
//! app uses. Such a file works in every CMake project, also without the app.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::make::{COMPILED_FOR_MAC, c_linkage, forward, is_header};
use crate::pattern::{fits, may_share};
use crate::recipe::{Build, Recipe, Site, Source, with_needs};

/// A library with fewer files is downloaded file by file, because its repository has a
/// lot more than that.
const FEW: usize = 10;

/// The files for a library and those that it needs: their names, and what is in them.
pub fn files(recipe: &'static Recipe) -> Vec<(String, String)> {
    let all = with_needs(&[&recipe.id]).into_iter();
    all.map(|recipe| (file_name(&recipe.id), file(recipe)))
        .collect()
}

pub fn file_name(id: &str) -> String {
    format!("{id}.cmake")
}

/// What a file is written from.
pub(crate) struct Part<'a> {
    pub id: &'a str,
    /// Its name, version and page, in one line.
    pub title: &'a str,
    pub needs: &'a [String],
    pub build: &'a Build,
    /// Commands that say where its files are.
    pub start: &'a str,
    /// Only for those of the catalog. The others name their files without patterns.
    pub source: Option<&'a Source>,
}

fn file(recipe: &Recipe) -> String {
    let mut start = download(recipe);
    if COMPILED_FOR_MAC.contains(&recipe.id.as_str()) {
        start += &compiled_for_mac(recipe);
    }
    let Recipe {
        name,
        version,
        documentation,
        ..
    } = recipe;
    write_part(&Part {
        id: &recipe.id,
        title: &format!("{name} {version}, {documentation}"),
        needs: &recipe.needs,
        build: &recipe.build,
        start: &start,
        source: Some(&recipe.source),
    })
}

pub(crate) fn write_part(part: &Part) -> String {
    let Part {
        id, build, needs, ..
    } = *part;
    let mut text = format!(
        "# {}\n# Written by Clover Notebook. It works with every CMake from version 3.18 on.\n\
         include_guard(GLOBAL)\nif(TARGET {id})\n    return()\nendif()\n",
        part.title
    );
    for needed in needs {
        let _ = writeln!(text, "include(${{CMAKE_CURRENT_LIST_DIR}}/{needed}.cmake)");
    }
    text.push('\n');
    text += part.start;
    let systems = [&build.windows, &build.macos, &build.linux];
    let is_only_headers = build.is_only_headers();
    let visible = if is_only_headers {
        "INTERFACE"
    } else {
        "PUBLIC"
    };
    if is_only_headers {
        let _ = writeln!(text, "add_library({id} INTERFACE)");
    } else {
        text += &languages(build);
        text += language_of_the_mac(build);
        let _ = writeln!(text, "add_library({id} STATIC)");
        text += &sources(part, &build.sources, "");
        text += &match part.source {
            Some(_) => written(id, &build.written, ""),
            None => written_if_it_works(part),
        };
        let number = |standard: &Option<String>| match standard {
            Some(standard) => {
                let number = standard.replace(|letter: char| !letter.is_ascii_digit(), "");
                // CMake only knows the newer number of two that mean the same.
                match number.as_str() {
                    "89" => "90".into(),
                    "03" => "98".into(),
                    _ => number,
                }
            }
            None => "17".into(),
        };
        let (c, cpp) = (number(&build.c_standard), number(&build.cpp_standard));
        let _ = writeln!(
            text,
            "set_target_properties({id} PROPERTIES C_STANDARD {c} CXX_STANDARD {cpp})"
        );
    }
    let mut include = Vec::new();
    // Before the headers of the library, which these include.
    for header in &build.c_linkage {
        text += &write(id, &format!("include/{header}"), &c_linkage(header), "");
    }
    for (header, names) in &build.forwards {
        let _ = writeln!(text, "foreach(name\n    {}\n)", names.join("\n    "));
        text += &write(id, "include/${name}", &forward(header), "  ");
        text += "endforeach()\n";
    }
    if build.has_made_headers() {
        include.push(made(id, "include"));
    }
    include.extend(build.include.iter().map(|inner| inside(id, inner)));
    // A library's own warnings are nothing that people can do something about.
    let _ = writeln!(
        text,
        "target_include_directories({id} SYSTEM {visible}\n    {}\n)",
        include.join("\n    ")
    );
    if !is_only_headers {
        let inner = build.inside.iter().map(|inner| inside(id, inner));
        // What is written for it includes its files.
        let mut inner: Vec<_> = inner.collect();
        if systems.iter().any(|system| !system.written.is_empty()) {
            inner.extend(build.include.iter().map(|inner| inside(id, inner)));
        }
        if !inner.is_empty() {
            let folders = inner.join("\n    ");
            let _ = writeln!(
                text,
                "target_include_directories({id} PRIVATE\n    {folders}\n)"
            );
        }
        let _ = writeln!(text, "target_compile_options({id} PRIVATE -w)");
    }
    text += &options(id, visible, &build.defines, &build.flags, "");
    if is_only_headers {
        // GCC for Windows stops at about 32,000 parts in a compiled file, which programs with
        // long headers reach. The app does the same when it builds by itself.
        let _ = writeln!(
            text,
            "if(MINGW AND CMAKE_CXX_COMPILER_ID STREQUAL \"GNU\")\n    \
             target_compile_options({id} INTERFACE $<$<COMPILE_LANGUAGE:CXX>:-Wa,-mbig-obj>)\nendif()"
        );
    }
    if !needs.is_empty() {
        let _ = writeln!(
            text,
            "target_link_libraries({id} {visible} {})",
            needs.join(" ")
        );
    }
    let parts = systems.map(|system| {
        let mut text = sources(part, &system.sources, "    ");
        text += &written(id, &system.written, "    ");
        text += &options(id, visible, &system.defines, &system.flags, "    ");
        let links = links(&system.links);
        if !links.is_empty() {
            let _ = writeln!(text, "    target_link_libraries({id} {visible} {links})");
        }
        text
    });
    text + &by_system(&parts)
}

/// `CLOVER_READY_LIBRARIES` is only there when the app builds with its own compiler on a
/// Mac. See `COMPILED_FOR_MAC`.
fn compiled_for_mac(recipe: &Recipe) -> String {
    let (id, build) = (&recipe.id, &recipe.build);
    let archive = format!("$ENV{{CLOVER_READY_LIBRARIES}}/{id}-{}.a", recipe.mark());
    let include: Vec<_> = build
        .include
        .iter()
        .map(|inner| inside(id, inner))
        .collect();
    let defines: Vec<_> = build
        .defines
        .iter()
        .chain(&build.macos.defines)
        .cloned()
        .collect();
    let links = format!("{} {}", recipe.needs.join(" "), links(&build.macos.links));
    let mut text = format!(
        "# Compiled before, for a Mac without Xcode.\nif(APPLE AND EXISTS \"{archive}\")\n    \
         {}add_library({id} STATIC IMPORTED GLOBAL)\n    \
         set_target_properties({id} PROPERTIES IMPORTED_LOCATION \"{archive}\")\n    \
         target_include_directories({id} SYSTEM INTERFACE\n        {}\n    )\n",
        indented(&languages(build)),
        include.join("\n        ")
    );
    text += &options(id, "INTERFACE", &defines, &[], "    ");
    if !links.trim().is_empty() {
        let _ = writeln!(
            text,
            "    target_link_libraries({id} INTERFACE {})",
            links.trim()
        );
    }
    text + "    return()\nendif()\n\n"
}

/// Leaves out the systems without anything special.
fn by_system([windows, mac, others]: &[String; 3]) -> String {
    let mut text = String::new();
    let mut open = "if";
    for (question, part) in [("WIN32", windows), ("APPLE", mac)] {
        if !part.is_empty() {
            let _ = write!(text, "{open}({question})\n{part}");
            open = "elseif";
        }
    }
    if !others.is_empty() {
        // Without a part of their own, the other systems have to be named.
        let question = match (windows.is_empty(), mac.is_empty()) {
            (false, false) => "else()",
            (true, false) => "elseif(NOT WIN32)",
            (false, true) => "elseif(NOT APPLE)",
            (true, true) => "if(UNIX AND NOT APPLE)",
        };
        let _ = write!(text, "{question}\n{others}");
    }
    if !text.is_empty() {
        text += "endif()\n";
    }
    text
}

/// A project in C++ can use a library in C.
fn languages(build: &Build) -> String {
    let all = [&build.sources, &build.windows.sources, &build.linux.sources];
    let systems = [&build.windows, &build.macos, &build.linux];
    let written = systems.iter().flat_map(|system| system.written.keys());
    let names = all.into_iter().flatten();
    let names: Vec<&String> = names.chain(build.written.keys()).chain(written).collect();
    let mut text = String::new();
    if names.iter().any(|name| name.ends_with(".c")) {
        text += "enable_language(C)\n";
    }
    let cpp = [".cpp", ".cc", ".cxx", ".c++", ".C"];
    if names
        .iter()
        .any(|name| cpp.iter().any(|ending| name.ends_with(ending)))
    {
        text += "enable_language(CXX)\n";
    }
    text
}

fn language_of_the_mac(build: &Build) -> &'static str {
    let mut files = build.macos.sources.iter().chain(build.macos.written.keys());
    if files.any(|name| name.ends_with(".m")) {
        "if(APPLE)\n    enable_language(OBJC)\nendif()\n"
    } else {
        ""
    }
}

/// Lines for the inside of an `if`, before one that is there already.
fn indented(text: &str) -> String {
    text.replace('\n', "\n    ")
}

fn inside(id: &str, path: &str) -> String {
    match path {
        "" | "." => format!("${{{id}_SOURCE_DIR}}"),
        path => argument(&format!("${{{id}_SOURCE_DIR}}/{path}"), true),
    }
}

/// One word for CMake, in quotes if it needs them. `has_variable` keeps the one that a
/// path starts with.
pub(crate) fn argument(word: &str, has_variable: bool) -> String {
    let (start, rest) = match word.split_once('}') {
        Some((start, rest)) if has_variable => (format!("{start}}}"), rest),
        _ => (String::new(), word),
    };
    let is_plain = |sign: char| sign.is_ascii_alphanumeric() || "_./+-*=:,<>%&|!~".contains(sign);
    if !rest.is_empty() && rest.chars().all(is_plain) {
        return word.to_owned();
    }
    let mut text = format!("\"{start}");
    for sign in rest.chars() {
        if "\\\"$;".contains(sign) {
            text.push('\\');
        }
        text.push(if sign.is_control() { ' ' } else { sign });
    }
    text.push('"');
    text
}

/// Where the files are that no download has.
fn made(id: &str, name: &str) -> String {
    format!("${{CMAKE_BINARY_DIR}}/_deps/{id}-made/{name}")
}

fn write(id: &str, name: &str, content: &str, indent: &str) -> String {
    // It only writes when something is different, so nothing is built again.
    format!(
        "{indent}file(CONFIGURE OUTPUT {} CONTENT [=[\n{content}]=] @ONLY)\n",
        made(id, name)
    )
}

fn written(id: &str, files: &BTreeMap<String, String>, indent: &str) -> String {
    let mut text = String::new();
    for (name, content) in files {
        text += &write(id, name, content, indent);
        let place = made(id, name);
        let _ = match place.rsplit_once('/') {
            // Before the folders of the library, which can have one of the same name.
            Some((folder, _)) if is_header(name) => writeln!(
                text,
                "{indent}target_include_directories({id} BEFORE PRIVATE {folder})"
            ),
            _ => writeln!(text, "{indent}target_sources({id} PRIVATE {place})"),
        };
    }
    text
}

/// What makes a library out of headers with code in them. Not every such header works
/// everywhere, and the others still do, so CMake tries each before it takes it.
fn written_if_it_works(part: &Part) -> String {
    let Part {
        id, build, needs, ..
    } = *part;
    let mut text = String::new();
    let is_alone = build.sources.len() + build.written.len() == 1;
    let folders = build.include.iter().chain(&build.inside);
    let folders: Vec<_> = folders.map(|inner| inside(id, inner)).collect();
    let defines: Vec<_> = build
        .defines
        .iter()
        .map(|define| argument(&format!("-D{define}"), false))
        .collect();
    if !is_alone && !build.written.is_empty() {
        let _ = writeln!(text, "set({id}_folders {})", folders.join(" "));
        for needed in needs {
            let _ = writeln!(
                text,
                "get_target_property({id}_more {needed} INTERFACE_INCLUDE_DIRECTORIES)\n\
                 list(APPEND {id}_folders ${{{id}_more}})"
            );
        }
    }
    for (index, (name, content)) in build.written.iter().enumerate() {
        text += &write(id, name, content, "");
        let place = made(id, name);
        if is_alone {
            let _ = writeln!(text, "target_sources({id} PRIVATE {place})");
            continue;
        }
        let _ = writeln!(
            text,
            "set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)\n\
             try_compile({id}_works_{index} ${{CMAKE_BINARY_DIR}}/_deps/{id}-tried SOURCES {place}\n    \
             CMAKE_FLAGS \"-DINCLUDE_DIRECTORIES=${{{id}_folders}}\"\n    \
             COMPILE_DEFINITIONS -w {}\n)\n\
             unset(CMAKE_TRY_COMPILE_TARGET_TYPE)\n\
             if({id}_works_{index})\n    target_sources({id} PRIVATE {place})\nendif()",
            defines.join(" ")
        );
    }
    text
}

/// Macros for programs too, and what is only for the files of the library.
fn options(id: &str, visible: &str, defines: &[String], flags: &[String], indent: &str) -> String {
    let mut text = String::new();
    if !defines.is_empty() {
        let all: Vec<_> = defines.iter().map(|it| argument(it, false)).collect();
        let all = all.join(" ");
        let _ = writeln!(
            text,
            "{indent}target_compile_definitions({id} {visible} {all})"
        );
    }
    let macros: Vec<_> = flags
        .iter()
        .filter_map(|flag| flag.strip_prefix("-D"))
        .collect();
    if !macros.is_empty() {
        let all = macros.join(" ");
        let _ = writeln!(
            text,
            "{indent}target_compile_definitions({id} PRIVATE {all})"
        );
    }
    let others: Vec<_> = flags
        .iter()
        .filter(|flag| !flag.starts_with("-D"))
        .collect();
    for flag in others {
        let _ = writeln!(text, "{indent}target_compile_options({id} PRIVATE {flag})");
    }
    text
}

/// CMake writes them for the linker of the system.
fn links(links: &[String]) -> String {
    let mut all = Vec::new();
    let mut words = links.iter();
    while let Some(word) = words.next() {
        match (word.as_str(), word.strip_prefix("-l")) {
            ("-framework", _) => {
                let name = words.next().map(String::as_str).unwrap_or_default();
                all.push(format!("\"-framework {name}\""));
            }
            (_, Some(name)) => all.push(name.to_owned()),
            _ => all.push(word.clone()),
        }
    }
    all.join(" ")
}

fn sources(part: &Part, patterns: &[String], indent: &str) -> String {
    let id = part.id;
    let kept = match part.source {
        Some(source) => kept(source, patterns),
        None => patterns.to_vec(),
    };
    if kept.is_empty() {
        return String::new();
    }
    let places: Vec<_> = kept.iter().map(|path| inside(id, path)).collect();
    let between = format!("\n{indent}    ");
    let places = places.join(&between);
    let Some(source) = part
        .source
        .filter(|_| kept.iter().any(|path| path.contains('*')))
    else {
        return format!("{indent}target_sources({id} PRIVATE{between}{places}\n{indent})\n");
    };
    let mut text = format!("{indent}file(GLOB {id}_files{between}{places}\n{indent})\n");
    for unwanted in &source.leave_out {
        if !kept.iter().any(|kept| may_share(kept, unwanted)) {
            continue;
        }
        let place = inside(id, unwanted);
        let unwanted = if unwanted.contains('*') {
            let _ = writeln!(text, "{indent}file(GLOB {id}_unwanted {place})");
            format!("${{{id}_unwanted}}")
        } else {
            place
        };
        let _ = writeln!(text, "{indent}list(REMOVE_ITEM {id}_files {unwanted})");
    }
    let _ = writeln!(text, "{indent}target_sources({id} PRIVATE ${{{id}_files}})");
    text
}

/// The recipe chooses sources from the files that it kept, but CMake has all of them.
fn kept(source: &Source, patterns: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for pattern in patterns {
        if !pattern.contains('*') {
            found.push(pattern.clone());
            continue;
        }
        if !source.files.is_empty() {
            let files = source.files.iter().filter(|file| fits(pattern, file));
            found.extend(files.cloned());
            continue;
        }
        if source.keep.iter().any(|keep| fits(keep, pattern)) {
            found.push(pattern.clone());
            continue;
        }
        let split = |path: &str| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            (folder.to_owned(), name.to_owned())
        };
        let ending = &pattern[pattern.rfind('.').unwrap_or(pattern.len())..];
        let narrower = source.keep.iter().filter_map(|keep| {
            if split(keep).0 != split(pattern).0 {
                return None;
            }
            // `window.*` and `window*` can also be headers.
            let start = keep.strip_suffix(".*").or_else(|| keep.strip_suffix('*'));
            match start {
                Some(start) if keep.ends_with(".*") => Some(format!("{start}{ending}")),
                Some(start) => Some(format!("{start}*{ending}")),
                None => fits(pattern, keep).then(|| keep.clone()),
            }
        });
        found.extend(narrower);
    }
    found
}

fn download(recipe: &Recipe) -> String {
    let (id, source) = (&recipe.id, &recipe.source);
    let Source {
        repository, commit, ..
    } = source;
    let mut text = if !source.files.is_empty() && source.files.len() < FEW {
        let files = source.files.join("\n    ");
        let folder = format!("{id}-{}", &commit[..commit.len().min(12)]);
        format!(
            "set({id}_SOURCE_DIR ${{CMAKE_BINARY_DIR}}/_deps/{folder})\n\
             foreach(file IN ITEMS\n    {files}\n)\n\
             \x20   set(place ${{{id}_SOURCE_DIR}}/${{file}})\n\
             \x20   if(NOT EXISTS ${{place}})\n\
             \x20       file(DOWNLOAD\n\
             \x20           https://raw.githubusercontent.com/{repository}/{commit}/${{file}}\n\
             \x20           ${{place}}.part STATUS status\n\
             \x20       )\n\
             \x20       if(NOT status MATCHES \"^0;\")\n\
             \x20           message(FATAL_ERROR \"{} can't be downloaded: ${{status}}\")\n\
             \x20       endif()\n\
             \x20       file(RENAME ${{place}}.part ${{place}})\n\
             \x20   endif()\n\
             endforeach()\n",
            recipe.name
        )
    } else {
        let address = match source.site {
            Site::GitHub => format!("https://github.com/{repository}/archive/{commit}.tar.gz"),
            Site::GitLab => {
                format!("https://gitlab.com/{repository}/-/archive/{commit}/{id}.tar.gz")
            }
        };
        format!(
            "if(POLICY CMP0135)\n    cmake_policy(SET CMP0135 NEW)\nendif()\ninclude(FetchContent)\nFetchContent_Declare({id}\n    URL {address}\n    \
             # It is built below, in the same way on every computer.\n    \
             SOURCE_SUBDIR not-its-own-cmake-files\n)\nFetchContent_MakeAvailable({id})\n"
        )
    };
    for (new, old) in &source.copies {
        let _ = writeln!(
            text,
            "configure_file({} {} COPYONLY)",
            inside(id, old),
            inside(id, new)
        );
    }
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::recipe::{all, find};

    fn text(id: &str) -> String {
        file(find(id).unwrap())
    }

    #[test]
    fn unwanted_files_stay_out_of_every_pattern() {
        let text = text("pcre2");
        for name in ["pcre2test*", "pcre2posix*", "pcre2demo.c"] {
            assert!(text.contains(&format!("/src/{name}")), "{text}");
        }
    }
    #[test]
    fn builds_only_what_the_recipe_keeps() {
        let imgui = text("imgui");
        assert!(imgui.contains("/backends/imgui_impl_glfw.cpp\n"), "{imgui}");
        assert!(imgui.contains("/backends/imgui_impl_opengl3*.cpp\n"));
        assert!(!imgui.contains("backends/*"));
        assert!(imgui.contains("target_link_libraries(imgui PUBLIC glfw)"));
        let fmt = text("fmt");
        assert!(
            fmt.contains("/src/format.cc") && !fmt.contains("src/*"),
            "{fmt}"
        );
        assert!(
            text("libpng")
                .contains("list(REMOVE_ITEM libpng_files ${libpng_SOURCE_DIR}/pngtest.c)")
        );
        let ftxui = text("ftxui");
        assert!(
            ftxui.contains("file(GLOB ftxui_unwanted ${ftxui_SOURCE_DIR}/src/ftxui/*/*_test.cpp)")
        );
        assert!(ftxui.contains("list(REMOVE_ITEM ftxui_files ${ftxui_unwanted})"));
    }

    #[test]
    fn knows_the_systems() {
        let glfw = text("glfw");
        assert!(glfw.contains("\"-framework Cocoa\""), "{glfw}");
        assert!(glfw.contains("if(APPLE)\n    enable_language(OBJC)"));
        assert!(glfw.contains("if(WIN32)\n") && glfw.contains("elseif(APPLE)\n"));
        assert!(glfw.contains("if(APPLE AND EXISTS \"$ENV{CLOVER_READY_LIBRARIES}/glfw-3.5.1-"));
        assert!(!text("json").contains("CLOVER_READY"));
        // A project in C++ can have an example in C, also with a library that comes ready.
        let raylib = text("raylib");
        let (ready, built) = raylib.rsplit_once("    return()\nendif()\n\n").unwrap();
        assert!(ready.contains("\n    enable_language(C)\n    add_library(raylib STATIC IMPORTED"));
        assert!(built.contains("enable_language(C)\n"), "{raylib}");
        assert!(text("json").contains("add_library(json INTERFACE)"));
        assert!(text("kann").contains("if(UNIX AND NOT APPLE)\n"));
        assert!(text("asio").contains("elseif(NOT APPLE)\n"));
    }

    #[test]
    fn quotes_what_needs_it() {
        assert_eq!(argument("MAX=32", false), "MAX=32");
        assert_eq!(argument("TEXT=\"a b\"", false), "\"TEXT=\\\"a b\\\"\"");
        assert_eq!(inside("vec", "src/a.c"), "${vec_SOURCE_DIR}/src/a.c");
        assert_eq!(
            inside("vec", "été ${X}/a.c"),
            "\"${vec_SOURCE_DIR}/été \\${X}/a.c\""
        );
        for recipe in all() {
            let systems = [
                &recipe.build.windows,
                &recipe.build.macos,
                &recipe.build.linux,
            ];
            let defines = systems.iter().flat_map(|system| &system.defines);
            for define in defines.chain(&recipe.build.defines) {
                assert_eq!(argument(define, false), *define);
            }
        }
    }

    #[test]
    fn every_library_has_a_file() {
        for recipe in all() {
            let files = files(recipe);
            assert_eq!(files.len(), with_needs(&[&recipe.id]).len());
            let (name, text) = files.last().unwrap();
            assert_eq!(*name, format!("{}.cmake", recipe.id));
            for pair in ["()", "[]", "{}"] {
                let count = |at: usize| text.matches(&pair[at..=at]).count();
                assert_eq!(count(0), count(1), "{pair} in {text}");
            }
        }
    }
}
