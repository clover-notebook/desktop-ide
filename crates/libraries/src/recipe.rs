//! What the app knows about a library: where its files are and how they are built.
//! Each has a folder in `catalog/`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use clover_toolchain::language::Language;
use clover_words::t;
use serde::{Deserialize, Serialize};

use crate::own::read::includes;

/// The order is the one of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Games,
    Windows,
    Math,
    Data,
    Internet,
    Everyday,
    Learning,
    Sound,
    Testing,
}

impl Category {
    pub const ALL: [Self; 9] = [
        Self::Games,
        Self::Windows,
        Self::Math,
        Self::Data,
        Self::Internet,
        Self::Everyday,
        Self::Learning,
        Self::Sound,
        Self::Testing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Games => t("Games and graphics"),
            Self::Windows => t("Windows and tools"),
            Self::Math => t("Math and science"),
            Self::Data => t("Data and files"),
            Self::Internet => t("Internet"),
            Self::Everyday => t("Everyday helpers"),
            Self::Learning => t("Neural networks"),
            Self::Sound => t("Sound"),
            Self::Testing => t("Testing"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The name in project files. It never changes.
    pub id: String,
    pub name: String,
    pub version: String,
    /// C++ if programs in C can't use it.
    pub language: Tongue,
    pub category: Category,
    pub summary: String,
    /// What it is, who uses it and what it goes well with, for its page.
    pub about: String,
    pub license: String,
    /// What the license asks for beyond keeping its notice, in one plain sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terms: Option<String>,
    pub documentation: String,
    /// What programs include, the main one first.
    pub headers: Vec<String>,
    /// More words for the search.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// Other libraries that this one is built on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// Its example opens a window or plays, so a test can only build it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub opens_window: bool,
    /// It takes over the terminal, so without one it ends at once.
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_terminal: bool,
    /// Windows, sound or the network, which the safe box doesn't have.
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_system: bool,
    pub source: Source,
    pub build: Build,
    #[serde(skip)]
    pub example: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tongue {
    C,
    Cpp,
}

impl From<Tongue> for Language {
    fn from(tongue: Tongue) -> Self {
        match tongue {
            Tongue::C => Self::C,
            Tongue::Cpp => Self::Cpp,
        }
    }
}

/// One exact version on GitHub or GitLab.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    #[serde(default, skip_serializing_if = "Site::is_usual")]
    pub site: Site,
    /// Such as `raysan5/raylib`.
    pub repository: String,
    pub commit: String,
    /// The files to keep, with `*` for a part of a name and `**` for any folders.
    pub keep: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leave_out: Vec<String>,
    /// Files with another name or place in the library than in the repository.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub copies: BTreeMap<String, String>,
    /// Gets every file by itself, for libraries with a huge repository.
    #[serde(default, skip_serializing_if = "is_false")]
    pub one_by_one: bool,
    /// `examples/note.rs` writes the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Bytes to download, about.
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub fingerprint: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Site {
    #[default]
    GitHub,
    GitLab,
}

impl Site {
    fn is_usual(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Build {
    /// Folders for `#include`.
    pub include: Vec<String>,
    /// More of them, for the files of the library only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<String>,
    /// Files to compile. None for a library that is only headers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    /// Files to compile that aren't part of the library: a name, and the text. Headers
    /// among them are only for the files of the library.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub written: BTreeMap<String, String>,
    /// Macros for the library and for the programs that use it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub defines: Vec<String>,
    /// Options for the files of the library only. Without `-std=`, they are GNU C17 or
    /// GNU C++17.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    /// For the files in C and for those in C++, if they aren't the usual ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub c_standard: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpp_standard: Option<String>,
    /// Headers in C that don't say so, which programs in C++ have to know.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub c_linkage: Vec<String>,
    /// Other names under which programs include a header, as in its own build. Each only
    /// includes the header here.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub forwards: BTreeMap<String, Vec<String>>,
    /// It brings a `main` for programs without one, such as tests.
    #[serde(skip_serializing_if = "is_false")]
    pub has_main: bool,
    pub windows: System,
    pub macos: System,
    pub linux: System,
    /// The safe box, whose small system has no processes and no signals.
    pub boxed: System,
}

impl Build {
    /// Whether programs get headers that aren't in its files.
    pub fn has_made_headers(&self) -> bool {
        !self.c_linkage.is_empty() || !self.forwards.is_empty()
    }

    /// Nothing has to be compiled for it.
    pub fn is_only_headers(&self) -> bool {
        self.sources.is_empty() && self.written.is_empty()
    }
}

/// What differs between the systems.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct System {
    /// Like the one for all systems.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub written: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub defines: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    /// Options for the linker, such as `-lgdi32`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// Headers that the system must have.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
    /// How to install them, by the program that does it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub packages: BTreeMap<String, String>,
}

fn is_false(value: &bool) -> bool {
    !value
}

macro_rules! catalog {
    ($($id:literal $example:literal;)+) => {
        const CATALOG: &[(&str, &str, &str)] = &[$((
            $id,
            include_str!(concat!("../catalog/", $id, "/library.json")),
            include_str!(concat!("../catalog/", $id, "/", $example)),
        ),)+];
    };
}

// The most popular ones first.
catalog! {
    "raylib" "example.c";
    "sdl3" "example.c";
    "imgui" "example.cpp";
    "sqlite" "example.c";
    "json" "example.cpp";
    "fmt" "example.cpp";
    "box2d" "example.c";
    "glfw" "example.c";
    "eigen" "example.cpp";
    "stb" "example.c";
    "cjson" "example.c";
    "googletest" "example.cpp";
    "miniaudio" "example.c";
    "zlib" "example.c";
    "catch2" "example.cpp";
    "httplib" "example.cpp";
    "implot" "example.cpp";
    "glm" "example.cpp";
    "spdlog" "example.cpp";
    "cli11" "example.cpp";
    "sdl3_image" "example.c";
    "sdl3_ttf" "example.c";
    "sdl3_mixer" "example.c";
    "jolt" "example.cpp";
    "freetype" "example.c";
    "harfbuzz" "example.c";
    "libpng" "example.c";
    "pugixml" "example.cpp";
    "doctest" "example.cpp";
    "unity" "example.c";
    "asio" "example.cpp";
    "entt" "example.cpp";
    "microui" "example.c";
    "kissfft" "example.c";
    "kann" "example.c";
    "lua" "example.c";
    "ftxui" "example.cpp";
    "chipmunk" "example.c";
    "raygui" "example.c";
    "flecs" "example.c";
    "cglm" "example.c";
    "zstd" "example.c";
    "lz4" "example.c";
    "yaml-cpp" "example.cpp";
    "tomlplusplus" "example.cpp";
    "yyjson" "example.c";
    "xxhash" "example.c";
    "pcre2" "example.c";
    "utf8proc" "example.c";
    "uthash" "example.c";
    "magic_enum" "example.cpp";
    "taskflow" "example.cpp";
    "enet" "example.c";
    "cgltf" "example.c";
    "nanobench" "example.cpp";
    "libuv" "example.c";
    "benchmark" "example.cpp";
    "libsodium" "example.c";
    "tinyxml2" "example.cpp";
    "cxxopts" "example.cpp";
    "range-v3" "example.cpp";
    "quickjs" "example.c";
    "nuklear" "example.c";
    "raylib-cpp" "example.cpp";
    "clay" "example.c";
    "imguizmo" "example.cpp";
    "cereal" "example.cpp";
    "concurrentqueue" "example.cpp";
    "tabulate" "example.cpp";
    "tinyobjloader" "example.cpp";
    "dr_libs" "example.c";
    "argparse" "example.cpp";
    "ctre" "example.cpp";
    "miniz" "example.c";
    "inih" "example.c";
    "monocypher" "example.c";
    "nanosvg" "example.c";
    "tinyexpr" "example.c";
    "clipper2" "example.cpp";
    "indicators" "example.cpp";
    "rapidcsv" "example.cpp";
    "crow" "example.cpp";
    "pdcurses" "example.c";
    "md4c" "example.c";
    "gsl" "example.cpp";
    "nanoflann" "example.cpp";
    "lmdb" "example.c";
    "recast" "example.cpp";
    "libtommath" "example.c";
    "freeglut" "example.c";
    "stc" "example.c";
    "unordered_dense" "example.cpp";
    "imnodes" "example.cpp";
    "rlimgui" "example.cpp";
    "rapidjson" "example.cpp";
    "sqlitecpp" "example.cpp";
    "mimalloc" "example.c";
    "qrcodegen" "example.c";
    "fastnoiselite" "example.c";
    "thread-pool" "example.cpp";
    "wren" "example.c";
    "isocline" "example.c";
    "mpack" "example.c";
    "cute_headers" "example.c";
    "glad" "example.c";
    "implot3d" "example.cpp";
    "plutovg" "example.c";
    "pocketpy" "example.c";
    "handmademath" "example.c";
    "simdjson" "example.cpp";
    "ufbx" "example.c";
    "expat" "example.c";
    "units" "example.cpp";
    "autodiff" "example.cpp";
    "ut" "example.cpp";
    "minicoro" "example.c";
    "meshoptimizer" "example.cpp";
    "delaunator" "example.cpp";
    "sml" "example.cpp";
    "qoi" "example.c";
    "sds" "example.c";
    "hashmap" "example.c";
    "greatest" "example.c";
    "civetweb" "example.c";
    "peglib" "example.cpp";
    "inja" "example.cpp";
}

static ALL: LazyLock<Vec<Recipe>> = LazyLock::new(|| {
    let read = |&(id, text, example): &(&str, &str, &'static str)| {
        let recipe: Recipe = serde_json::from_str(text)
            .unwrap_or_else(|error| panic!("the recipe of {id} is wrong: {error}"));
        Recipe { example, ..recipe }
    };
    CATALOG.iter().map(read).collect()
});

pub fn all() -> &'static [Recipe] {
    &ALL
}

pub fn find(id: &str) -> Option<&'static Recipe> {
    all().iter().find(|recipe| recipe.id == id)
}

/// The library that has a header, as programs write it.
pub fn with_header(header: &str) -> Option<&'static Recipe> {
    let is_it = |recipe: &&Recipe| {
        let others = recipe.build.forwards.values().flatten();
        recipe
            .headers
            .iter()
            .chain(others)
            .any(|known| known == header)
    };
    all().iter().find(is_it)
}

/// The libraries whose headers a text includes, in this order.
pub fn included(text: &str) -> Vec<&'static Recipe> {
    let mut found: Vec<&'static Recipe> = Vec::new();
    for include in includes(text) {
        if let Some(recipe) = with_header(include.name)
            && found.iter().all(|known| known.id != recipe.id)
        {
            found.push(recipe);
        }
    }
    found
}

/// Libraries and what they need, each once and after what it needs. Of those that
/// don't need each other, the first of the catalog is the last. raylib has a GLFW
/// inside, and the linker must find that one before the other.
pub fn with_needs(ids: &[&str]) -> Vec<&'static Recipe> {
    fn add(recipe: &'static Recipe, found: &mut Vec<&'static Recipe>) {
        if found.iter().any(|known| known.id == recipe.id) {
            return;
        }
        for needed in recipe.needs.iter().filter_map(|id| find(id)) {
            add(needed, found);
        }
        found.push(recipe);
    }
    let mut found = Vec::new();
    for recipe in all().iter().rev() {
        if ids.contains(&recipe.id.as_str()) {
            add(recipe, &mut found);
        }
    }
    found
}

impl Recipe {
    /// Says exactly which files of it someone has.
    pub fn mark(&self) -> String {
        let mark = self.source.fingerprint.get(..12).unwrap_or_default();
        format!("{}-{mark}", self.version)
    }

    pub fn is_cpp(&self) -> bool {
        self.language == Tongue::Cpp
    }

    /// Whether it has all these words somewhere.
    pub fn matches(&self, search: &str) -> bool {
        let mut text = [&self.name, &self.summary, self.category.label()].join(" ");
        for more in self.headers.iter().chain(&self.words) {
            text.push(' ');
            text.push_str(more);
        }
        let text = text.to_lowercase();
        let search = search.to_lowercase();
        search.split_whitespace().all(|word| text.contains(word))
    }

    /// The line that programs write to use it, as in its example.
    pub fn include_line(&self) -> &'static str {
        let main = &self.headers[0];
        let mut lines = self.example.lines();
        let line = lines.find(|line| line.starts_with("#include") && line.contains(main));
        line.expect("a test checks it")
    }

    /// The file for its example.
    pub fn example_name(&self) -> String {
        let extension = if self.is_cpp() { "cpp" } else { "c" };
        format!("{}_example.{extension}", self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_library_that_a_text_includes() {
        let text = "#include <GLFW/glfw3.h>\n#include <cmath>\n#include \"imgui.h\"\n#include \"imgui_impl_glfw.h\"\n#include \"implot.h\"\n";
        let ids: Vec<_> = included(text).iter().map(|it| it.id.as_str()).collect();
        assert_eq!(ids, ["glfw", "imgui", "implot"]);
    }

    #[test]
    fn recipes_are_complete() {
        for recipe in all() {
            let id = &recipe.id;
            assert_eq!(
                recipe.source.fingerprint.len(),
                64,
                "{id}: run examples/note.rs"
            );
            assert!(recipe.source.size > 0, "{id}");
            assert!(recipe.summary.ends_with('.'), "{id}");
            assert!(!recipe.license.contains("GPL"), "{id}");
            assert!(recipe.needs.iter().all(|id| find(id).is_some()), "{id}");
            // CMake takes `**` for a single folder, so each depth has a line of its own.
            let deep = |path: &String| path.contains("**");
            assert!(!recipe.build.sources.iter().any(deep), "{id}");
            let main = &recipe.headers[0];
            assert!(recipe.include_line().contains(main), "{id}");
            assert_eq!(with_header(main).map(|recipe| &recipe.id), Some(id));
        }
        let split = with_header("catch2/catch_test_macros.hpp").map(|recipe| &*recipe.id);
        assert_eq!(split, Some("catch2"));
        let ids: std::collections::HashSet<_> = all().iter().map(|recipe| &recipe.id).collect();
        assert_eq!(ids.len(), all().len());
    }

    #[test]
    fn needed_libraries_come_first() {
        let order = |ids: &[&str]| -> Vec<&str> {
            let recipes = with_needs(ids);
            recipes.iter().map(|recipe| recipe.id.as_str()).collect()
        };
        assert_eq!(order(&["implot"]), ["glfw", "imgui", "implot"]);
        assert_eq!(order(&["raylib", "imgui"]), ["glfw", "imgui", "raylib"]);
        assert_eq!(order(&["unknown"]), Vec::<&str>::new());
    }

    #[test]
    fn finds_libraries_by_words() {
        let find = |search: &str| -> Vec<&str> {
            let found = all().iter().filter(|recipe| recipe.matches(search));
            found.map(|recipe| recipe.id.as_str()).collect()
        };
        assert_eq!(find("physics"), ["box2d", "jolt", "chipmunk"]);
        assert_eq!(
            find("  JSON c "),
            [
                "json",
                "cjson",
                "yyjson",
                "cereal",
                "rapidjson",
                "mpack",
                "simdjson"
            ]
        );
        assert_eq!(find("gtest.h"), ["googletest"]);
        assert_eq!(find("").len(), all().len());
    }
}
