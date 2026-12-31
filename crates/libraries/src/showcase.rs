//! What the page of a library shows: its logo, and what its examples look like.
//!
//! The pictures are real ones of the examples, see `examples/show.rs`. Where the logos
//! come from is in `catalog/LOGOS.md`.

use clover_words::msg;

use crate::recipe::Recipe;

pub struct Picture {
    /// WebP or PNG.
    pub image: &'static [u8],
    pub text: &'static str,
    /// The program that draws it.
    pub source: &'static str,
    pub is_cpp: bool,
}

pub struct Logo {
    /// PNG or SVG.
    pub image: &'static [u8],
    pub is_svg: bool,
}

struct Shown {
    id: &'static str,
    pictures: &'static [Picture],
}

macro_rules! pictures {
    ($($id:literal { $($image:literal $source:literal $text:expr;)+ })+) => {
        const PICTURES: &[Shown] = &[$(Shown {
            id: $id,
            pictures: &[$(Picture {
                image: include_bytes!(concat!("../catalog/", $id, "/", $image)),
                text: $text,
                source: include_str!(concat!("../catalog/", $id, "/", $source)),
                is_cpp: is_cpp($source),
            },)+],
        },)+];
    };
}

macro_rules! outputs {
    ($($id:literal)+) => {
        const OUTPUTS: &[(&str, &str)] =
            &[$(($id, include_str!(concat!("../catalog/", $id, "/output.txt"))),)+];
    };
}

macro_rules! logos {
    ($($id:literal $name:literal)+) => {
        const LOGOS: &[(&str, &str, &[u8])] =
            &[$(($id, $name, include_bytes!(concat!("../catalog/", $id, "/", $name))),)+];
    };
}

const fn is_cpp(name: &str) -> bool {
    let name = name.as_bytes();
    name[name.len() - 1] == b'p'
}

// The most telling one first.
pictures! {
    "raylib" {
        "scene.webp" "scene.c" msg("A 3D scene with a camera that turns around it");
        "game.webp" "game.c" msg("A whole small game");
        "example.webp" "example.c" msg("A ball that bounces off the walls");
    }
    "sdl3" {
        "example.webp" "example.c" msg("Sparks that follow the mouse");
    }
    "imgui" {
        "tool.webp" "tool.cpp" msg("A tool with a list, values to change and a chart");
        "example.webp" "example.cpp" msg("A small window beside its own demo, which has every part");
    }
    "box2d" {
        "tower.webp" "tower.c" msg("A ball hits a tower. Box2D moves everything and raylib draws it");
    }
    "glfw" {
        "example.webp" "example.c" msg("The first triangle, drawn by the graphics card");
    }
    "implot" {
        "example.webp" "example.cpp" msg("A chart to move and zoom, with a slider that changes it");
    }
    "jolt" {
        "rain.webp" "rain.cpp" msg("Boxes and balls fall into a box. Jolt moves them and raylib draws them");
    }
    "sdl3_image" {
        "example.webp" "example.c" msg("A picture in SVG that turns");
    }
    "sdl3_ttf" {
        "example.webp" "example.c" msg("Text that appears while you type");
    }
    "microui" {
        "example.webp" "example.c" msg("A window with two buttons");
    }
    "stb" {
        "example.png" "example.c" msg("A pattern that a program computed and saved as PNG");
    }
    "libpng" {
        "example.png" "example.c" msg("Colors that a program computed and saved as PNG");
    }
    "kissfft" {
        "example.webp" "example.c" msg("A signal of two tones. A second chart shows both of them");
    }
    "kann" {
        "example.webp" "example.c" msg("A network makes fewer mistakes after each round");
    }
    "ftxui" {
        "player.webp" "player.cpp" msg("A program in the terminal that works with the keys and the mouse");
    }
    "chipmunk" {
        "bridge.webp" "bridge.c" msg("Things fall onto a bridge. Chipmunk moves them and raylib draws them");
    }
    "raygui" {
        "example.webp" "example.c" msg("Sliders, boxes and a button that change a shape");
    }
    "flecs" {
        "swarm.webp" "swarm.c" msg("Three thousand sparks around two suns. Flecs moves them and raylib draws them");
    }
    "nuklear" {
        "example.webp" "example.c" msg("Settings with a slider, a list of choices and a color picker");
    }
    "imguizmo" {
        "example.webp" "example.cpp" msg("Drag the arrows to move the cube");
    }
    "raylib-cpp" {
        "example.webp" "example.cpp" msg("Balls that jump. Each is a small object with a place, a speed and a color");
    }
    "imnodes" {
        "example.webp" "example.cpp" msg("Boxes that people connect with lines. The last one shows the result");
    }
    "rlimgui" {
        "example.webp" "example.cpp" msg("Sliders over a drawing of raylib, which follows them at once");
    }
    "clay" {
        "example.webp" "example.c" msg("Cards that find their place again when the window changes its size");
    }
    "glad" {
        "example.webp" "example.c" msg("A triangle that turns, drawn with two small shaders");
    }
    "implot3d" {
        "example.webp" "example.cpp" msg("A drop in the water. People turn the chart with the mouse");
    }
    "pdcurses" {
        "example.webp" "example.c" msg("Snow falls in the terminal until someone presses a key");
    }
    "freeglut" {
        "example.webp" "example.c" msg("The famous teapot turns in the light");
    }
    "delaunator" {
        "triangles.webp" "triangles.cpp" msg("Points that wander around, connected again in every frame. raylib draws them");
    }
    "plutovg" {
        "example.png" "example.c" msg("An evening that a program drew and saved as PNG");
    }
}

outputs! {
    "argparse" "asio" "benchmark" "catch2" "cereal" "cglm" "cgltf" "civetweb" "cjson" "cli11" "clipper2"
    "concurrentqueue" "crow" "ctre" "cute_headers" "cxxopts" "doctest" "dr_libs" "eigen" "enet"
    "entt" "fastnoiselite" "fmt" "freetype" "glm" "googletest" "handmademath" "harfbuzz" "httplib" "indicators"
    "inih" "inja" "isocline" "json" "libsodium" "libuv" "lua" "lz4" "magic_enum" "mimalloc" "miniaudio"
    "miniz" "monocypher" "mpack" "nanobench" "nanosvg" "pcre2" "peglib" "pocketpy" "pugixml" "qrcodegen" "quickjs"
    "range-v3" "rapidcsv" "rapidjson" "sdl3_mixer" "spdlog" "sqlite" "sqlitecpp" "stc" "tabulate"
    "taskflow" "thread-pool" "tinyexpr" "tinyobjloader" "tinyxml2" "tomlplusplus" "unity"
    "md4c" "gsl" "nanoflann" "lmdb" "recast" "libtommath"
    "unordered_dense" "utf8proc" "uthash" "wren" "xxhash" "yaml-cpp" "yyjson" "zlib" "zstd"
    "autodiff" "expat" "greatest" "hashmap" "meshoptimizer" "minicoro" "qoi" "sds" "simdjson" "sml"
    "ufbx" "units" "ut"
}

logos! {
    "raylib" "logo.png"
    "box2d" "logo.svg"
    "catch2" "logo.svg"
    "cli11" "logo.svg"
    "doctest" "logo.svg"
    "glm" "logo.png"
    "json" "logo.png"
}

impl Recipe {
    pub fn pictures(&self) -> &'static [Picture] {
        let shown = PICTURES.iter().find(|shown| shown.id == self.id);
        shown.map_or(&[], |shown| shown.pictures)
    }

    /// What its example prints, for libraries without a picture.
    pub fn output(&self) -> Option<&'static str> {
        let output = OUTPUTS.iter().find(|(id, _)| *id == self.id);
        output.map(|(_, output)| output.trim_end())
    }

    /// The official one, where its makers allow it.
    pub fn logo(&self) -> Option<Logo> {
        let (_, name, image) = LOGOS.iter().find(|(id, ..)| *id == self.id)?;
        Some(Logo {
            image,
            is_svg: name.ends_with(".svg"),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::recipe::{all, included};

    #[test]
    fn every_library_shows_what_it_does() {
        for recipe in all() {
            let id = &recipe.id;
            assert!(recipe.about.ends_with('.'), "{id}");
            assert_ne!(
                recipe.pictures().is_empty(),
                recipe.output().is_none(),
                "{id}"
            );
            for picture in recipe.pictures() {
                assert!(picture.image.len() < 60_000, "{id}: {}", picture.text);
                assert!(!picture.text.ends_with('.'), "{id}: {}", picture.text);
                let uses = included(picture.source);
                assert!(uses.iter().any(|it| it.id == *id) || recipe.example == picture.source);
            }
        }
    }
}
