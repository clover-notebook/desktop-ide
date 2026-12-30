//! Lets every compiler of this computer build what comes out, and runs it.

use std::path::Path;
use std::process::Command;

use clover_members::{Choice, Type, Wish, read};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::language::Language;

fn compilers() -> Vec<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let all = find_all(Path::new(&included), Path::new(""));
    assert!(!all.is_empty(), "no compiler here");
    all
}

fn everything(it: &Type) -> Vec<usize> {
    (0..it.fields.len()).collect()
}

fn fill(text: &str, cursor: &str, is_cpp: bool, is_modern: bool, leave_out: &[&str]) -> String {
    let at = text.find(cursor).unwrap();
    let it = read(text, at, is_cpp).unwrap();
    let mut fields = everything(&it);
    fields.retain(|field| !leave_out.contains(&it.fields[*field].name.as_str()));
    let written = it.write(&Wish {
        choices: &Choice::ALL,
        fields: &fields,
        is_modern,
        is_old: false,
        is_header: false,
        indent: "    ",
    });
    let written = written.unwrap();
    let new = written.apply(text);
    assert!(
        new[written.start()..].starts_with(written.code.split(['\n', '(']).next().unwrap()),
        "{new}"
    );
    new
}

/// Builds and runs it, without a single warning.
fn run(compiler: &Compiler, language: Language, standard: &str, text: &str) -> String {
    let folder = tempfile::tempdir().unwrap();
    let ending = if language == Language::C { "c" } else { "cpp" };
    let file = folder.path().join(format!("main.{ending}"));
    std::fs::write(&file, text).unwrap();
    let program = folder.path().join("program.exe");
    let mut command = compiler.command(language);
    command.args(["-Wall", "-Wextra", "-Wconversion", "-Wpedantic", "-Werror"]);
    let standard = match standard {
        // Its library needs this one, which the app then takes too.
        "c++11" if compiler.visual_studio.is_some() => "c++14",
        _ => standard,
    };
    command.arg("-D_CRT_SECURE_NO_WARNINGS=");
    command.arg(format!("-std={standard}")).arg(&file);
    let output = command.arg("-o").arg(&program).output().unwrap();
    let name = compiler.name();
    let errors: String = String::from_utf8_lossy(&output.stderr)
        .chars()
        .take(1500)
        .collect();
    assert!(
        output.status.success(),
        "{name} {standard}: {errors}\n{text}"
    );
    // On Windows, the library of C++ is a file beside the compiler.
    let usual = std::env::var_os("PATH").unwrap_or_default();
    let folders = compiler.library_folders().into_iter();
    let path = std::env::join_paths(folders.chain(std::env::split_paths(&usual))).unwrap();
    let output = Command::new(&program).env("PATH", path).output().unwrap();
    assert!(output.status.success(), "{name} {standard}\n{text}");
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

const CPP: &str = r#"#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

enum class Color { Red, Green };
enum Size { Small, Large };
using Id = unsigned long;

class Player {
    // Nobody else needs them.
    std::string name_;
    int m_score = 0;
    const double weight;
    Color color{};
    Size size = Small;
    std::uint8_t lives = 3;
    bool isAlive = true;
    const char *title = "Sir";
    Id id = 7, other = 8;
    std::vector<int> items; // from the shop
    static int count;
    mutable int asked = 0;

public:
    int grid[2] = {1, 2};
    void play();

private:
    void hide() {}
};

struct Point { int x, y; };

template <typename T>
struct Box {
    T content;
    int count = 0;
};
"#;

#[test]
fn a_class_with_everything() {
    for compiler in compilers() {
        for (standard, is_modern) in [("c++17", false), ("c++20", true), ("c++23", true)] {
            let text = fill(CPP, "Player", true, is_modern, &["asked"]);
            let text = fill(&text, "Point {", true, is_modern, &[]);
            // What it holds isn't known, so it can't be shown.
            let text = fill(&text, "T content", true, is_modern, &[]);
            let text = text
                + r#"
int main() {
    Player player("Ada", 3, 60.5, Color::Green, Large, 2, false, "Dr", 1, 2, {4, 5});
    player.setName("Grace");
    player.setScore(12);
    std::cout << player << '\n';
    assert(player.name() == "Grace" && player.getItems().size() == 2);
    Player other = player;
    assert(player == other && !(player != other) && !(player < other));
    other.setScore(13);
    assert(player != other && player < other);
    Point point(3, 4);
    point.set_x(5);
    std::cout << point << point.get_x() << '\n';
    Box<std::string> box("tea", 2);
    assert(box == box && box.get_content() == "tea");
}
"#;
            let printed = run(&compiler, Language::Cpp, standard, &text);
            assert_eq!(
                printed,
                "Player {name: Grace, score: 12, weight: 60.5, color: 1, size: 1, lives: 2, \
                 isAlive: false, title: Dr, id: 1, other: 2}\nPoint {x: 5, y: 4}5\n"
            );
        }
    }
}

const C: &str = r#"#include <stdint.h>
#include <stdlib.h>

enum color { RED, GREEN };
typedef double meters;

typedef struct Point {
    int x, y;
} Point;

/* One of the things. */
struct thing {
    char name[20];
    const char *title;
    enum color color;
    meters size;
    uint64_t id;
    unsigned char level;
    int counts[3];
    Point place;
    struct thing *next;
    int (*act)(int);
    float weights[2];
}; // done

int main(void) {
"#;

#[test]
fn a_structure_in_c() {
    for compiler in compilers() {
        for standard in ["c99", "c17"] {
            let text = fill(C, "int x", false, false, &[]);
            let text = fill(&text, "struct thing {", false, false, &[]);
            let text = text
                + r#"    struct thing a = thing_make("Dr", GREEN, 1.5, 9, 4, point_make(1, 2), NULL);
    struct thing b = a;
    strcpy(a.name, "tea");
    if (thing_equal(&a, &b) || !thing_equal(&b, &b)) return 1;
    a.next = NULL;
    thing_print(&a);
    point_print(&a.place);
    return 0;
}
"#;
            let printed = run(&compiler, Language::C, standard, &text);
            let (thing, point) = printed.split_once('\n').unwrap();
            assert_eq!(point, "Point {x: 1, y: 2}\n");
            let start =
                "thing {name: \"tea\", title: \"Dr\", color: 1, size: 1.5, id: 9, level: 4, next: ";
            assert!(thing.starts_with(start), "{thing}");
        }
    }
}

const CPP_ENUMS: &str = r#"#include <cassert>
#include <iostream>

namespace zoo {
    enum class Color : unsigned char { Red, Green = 4, Blue, Last = Blue };

    class Cat {
        enum Mood { Calm = 1 << 0, Wild = 1 << 1 } mood = Wild;

    public:
        void show() const { std::cout << mood << '\n'; }
    };
}

enum Plain { One = 'a', Two, Three = One + 1 };
"#;

#[test]
fn an_enum_in_cpp() {
    for compiler in compilers() {
        for standard in ["c++11", "c++17", "c++23"] {
            let text = fill(CPP_ENUMS, "Red", true, false, &[]);
            let text = fill(&text, "Calm", true, false, &[]);
            let text = fill(&text, "One =", true, false, &["Two"]);
            let text = text
                + r#"
int main() {
    zoo::Color color{};
    assert(from_string("Blue", color) && color == zoo::Color::Blue);
    assert(!from_string("blue", color));
    for (zoo::Color one : zoo::color_values) std::cout << one << ' ';
    std::cout << static_cast<zoo::Color>(9) << plain_values[0] << Two << '\n';
    zoo::Cat().show();
}
"#;
            let printed = run(&compiler, Language::Cpp, standard, &text);
            assert_eq!(printed, "Red Green Blue ?One?\nWild\n");
        }
    }
}

const C_ENUMS: &str = r#"#include <stdio.h>

typedef enum { RED, GREEN = 4, BLUE, LAST = BLUE } Color;

struct cat {
    enum mood { CALM, WILD } mood;
};

int main(void) {
"#;

#[test]
fn an_enum_in_c() {
    for compiler in compilers() {
        for standard in ["c99", "c17"] {
            let text = fill(C_ENUMS, "RED", false, false, &[]);
            let text = fill(&text, "CALM", false, false, &[]);
            let text = text
                + r#"    Color color = RED;
    if (!color_from_name("BLUE", &color) || color != BLUE) return 1;
    if (color_from_name("PINK", &color)) return 1;
    for (int i = 0; i < 3; i++) printf("%s ", color_name(color_values[i]));
    enum mood mood = CALM;
    if (!mood_from_name("WILD", &mood)) return 1;
    printf("%s %d\n", mood_name(mood), (int)(sizeof mood_values / sizeof *mood_values));
    return 0;
}
"#;
            let printed = run(&compiler, Language::C, standard, &text);
            assert_eq!(printed, "RED GREEN BLUE WILD 2\n");
        }
    }
}
