//! What the map finds in small programs.

use clover_map::{Cell, Kind, LinkKind, Map, Source, StepKind};

fn source(path: &str, text: &str) -> Source {
    Source {
        path: path.into(),
        text: text.into(),
        is_cpp: !path.ends_with(".c") && !text.contains("// C\n"),
        cell: None,
    }
}

fn read(sources: &[(&str, &str)]) -> Map {
    let sources = sources.iter().map(|(path, text)| source(path, text));
    Map::read(sources.collect())
}

/// Such as `main -> load`, each once and in order.
fn calls(map: &Map) -> Vec<String> {
    links(map, |kind| kind == LinkKind::Call)
}

fn links(map: &Map, wanted: impl Fn(LinkKind) -> bool) -> Vec<String> {
    let mut all = Vec::new();
    for link in map.links.iter().filter(|link| wanted(link.kind)) {
        let to = &map.symbols[link.to];
        let mark = match to.kind {
            Kind::External => " (library)",
            Kind::Unclear => " (unclear)",
            Kind::Prototype => " (no code)",
            _ => "",
        };
        let line = format!("{} -> {}{mark}", map.symbols[link.from].name, to.name);
        if !all.contains(&line) {
            all.push(line);
        }
    }
    all
}

fn symbol<'a>(map: &'a Map, name: &str) -> &'a clover_map::Symbol {
    map.symbols.iter().find(|it| it.name == name).unwrap()
}

#[test]
fn follows_calls_through_headers() {
    let map = read(&[
        (
            "main.c",
            "#include <stdio.h>\n#include \"ship/ship.h\"\n\
             static int twice(int n) { return n * 2; }\n\
             int main(void) {\n    int crates = load(twice(3));\n    printf(\"%d\", crates);\n    return 0;\n}\n",
        ),
        (
            "ship/ship.h",
            "/* Loads the ship.\n * All of it. */\nint load(int crates);\n// C\n",
        ),
        (
            "ship/ship.c",
            "#include \"ship.h\"\nstatic int twice(int n) { return n + n; }\n\
             int load(int crates) { return twice(crates); }\n",
        ),
    ]);
    assert!(!map.is_incomplete);
    assert_eq!(
        calls(&map),
        [
            "main -> load",
            "main -> twice",
            "main -> printf (library)",
            "load -> twice"
        ]
    );
    let load = symbol(&map, "load");
    assert_eq!(load.declaration, "int load(int crates)");
    assert_eq!(
        load.documentation.as_deref(),
        Some("Loads the ship.\nAll of it.")
    );
    assert_eq!((load.place.unwrap().source, load.also_at.len()), (2, 1));
    // Each file has its own.
    let twice = |from: &str| {
        let mut links = map.links.iter();
        let link = links
            .find(|it| map.symbols[it.from].name == from && map.symbols[it.to].name == "twice");
        map.symbols[link.unwrap().to].place.unwrap().source
    };
    assert_eq!((twice("main"), twice("load")), (0, 2));
}

#[test]
fn says_which_parameter_gets_what() {
    let map = read(&[(
        "a.c",
        "int add(int first, int second) { return first + second; }\n\
         int main(void) { int n = 1; return add(n, n + 2); }\n",
    )]);
    let call = map
        .links
        .iter()
        .find(|it| it.kind == LinkKind::Call)
        .unwrap();
    let inputs = call.inputs.iter();
    let inputs = inputs.map(|&(to, place)| (map.symbols[to].name.as_str(), map.text(place)));
    let inputs: Vec<_> = inputs.collect();
    assert_eq!(
        inputs,
        [("first", "n".to_owned()), ("second", "n + 2".to_owned())]
    );
    let add = map.symbols.iter().position(|it| it.name == "add").unwrap();
    assert_eq!(map.result(add).as_deref(), Some("first + second"));
}

#[test]
fn tells_what_happens_to_variables() {
    let map = read(&[(
        "a.c",
        "int total;\nvoid count(int *at) { *at = 1; }\n\
         void work(void) { int here = 0; total += 1; here++; count(&here); int total = 2; total = 3; }\n",
    )]);
    let used = links(&map, |kind| matches!(kind, LinkKind::Write));
    assert_eq!(used, ["count -> at", "work -> total", "work -> here"]);
    let addresses = links(&map, |kind| kind == LinkKind::Address);
    assert_eq!(addresses, ["work -> here"]);
    // The inner variable of the same name is another one.
    let global = map
        .symbols
        .iter()
        .position(|it| it.kind == Kind::Global)
        .unwrap();
    assert_eq!(map.links.iter().filter(|it| it.to == global).count(), 1);
}

#[test]
fn does_not_guess_between_functions_of_one_name() {
    let one = "int help(void) { return 1; }\n";
    let map = read(&[
        ("a/help.c", one),
        ("b/help.c", one),
        (
            "main.c",
            "int help(void);\nint main(void) { return help(); }\n",
        ),
        (
            "b/other.c",
            "int help(void);\nint other(void) { return help(); }\n",
        ),
    ]);
    assert_eq!(calls(&map), ["main -> help (unclear)", "other -> help"]);
}

#[test]
fn both_sides_of_an_if_are_one_choice() {
    let map = read(&[(
        "a.c",
        "#ifdef _WIN32\nvoid wait(int s) { Sleep(s); }\n#else\nvoid wait(int s) { sleep(s); }\n#endif\n\
         int main(void) { wait(1); }\n",
    )]);
    assert!(calls(&map).contains(&"main -> wait".to_owned()));
}

#[test]
fn finds_functions_behind_pointers() {
    let map = read(&[(
        "a.c",
        "typedef void (*Step)(int);\nstruct Ops { Step run; };\nvoid go(int n) {}\n\
         void all(struct Ops *ops, Step step, Step *steps) { ops->run(1); step(2); (*steps[1])(3); }\n\
         int main(void) { struct Ops ops = { go }; all(&ops, go, 0); }\n",
    )]);
    let pointers = links(&map, |kind| kind == LinkKind::PointerCall);
    assert_eq!(pointers, ["all -> Ops::run", "all -> step", "all -> steps"]);
    let uses = links(&map, |kind| kind == LinkKind::Use);
    assert_eq!(uses, ["all -> ops", "main -> go"]);
}

#[test]
fn understands_classes() {
    let map = read(&[
        (
            "ship.hpp",
            "#pragma once\n#include <memory>\n#include <vector>\nnamespace harbour {\n\
             struct Crate { int weight() const { return 3; } };\n\
             class Base { public: virtual ~Base() = default; void moor(); };\n\
             class Ship : public Base {\npublic:\n    explicit Ship(int size);\n    void load(int n);\n\
                 void load(int n, int m);\n    int weight() const;\n    Crate &first();\n\
             private:\n    std::vector<Crate> crates;\n};\n}\n",
        ),
        (
            "ship.cpp",
            "#include \"ship.hpp\"\nusing namespace harbour;\n\
             void Base::moor() {}\nShip::Ship(int size) { load(size); }\n\
             void Ship::load(int n) { load(n, 1); this->moor(); }\n\
             void Ship::load(int n, int m) {}\nCrate &Ship::first() { return crates[0]; }\n\
             int Ship::weight() const { int all = 0; for (const auto &crate : crates) all += crate.weight(); return all; }\n",
        ),
        (
            "main.cpp",
            "#include \"ship.hpp\"\nint main() {\n    harbour::Ship ship(3);\n\
                 auto other = std::make_unique<harbour::Ship>(2);\n    std::unique_ptr<harbour::Ship> third;\n\
                 auto *fourth = new harbour::Ship{4};\n    ship.load(1);\n    third->first().weight();\n\
                 fourth->moor();\n    auto say = [&](int n) { ship.weight(); };\n    say(2);\n}\n",
        ),
    ]);
    assert!(!map.is_incomplete);
    assert_eq!(
        calls(&map),
        [
            "harbour::Ship::Ship -> harbour::Ship::load",
            "harbour::Ship::load -> harbour::Ship::load",
            "harbour::Ship::load -> harbour::Base::moor",
            "harbour::Ship::weight -> harbour::Crate::weight",
            "main -> harbour::Ship::Ship",
            "main -> std::make_unique (library)",
            "main -> harbour::Ship::load",
            "main -> harbour::Crate::weight",
            "main -> harbour::Ship::first",
            "main -> harbour::Base::moor",
            "say -> harbour::Ship::weight",
            "main -> say",
        ]
    );
}

#[test]
fn chooses_by_the_number_of_arguments() {
    let map = read(&[(
        "a.cpp",
        "void show(int a) {}\nvoid show(int a, int b = 2, int c = 3) {}\n\
         template <typename T> T same(T it) { return it; }\n\
         int main() { show(1, 2); same<int>(3); return 0; }\n",
    )]);
    let to: Vec<_> = map
        .links
        .iter()
        .filter(|it| it.kind == LinkKind::Call)
        .collect();
    assert_eq!(
        map.symbols[to[0].to].declaration,
        "void show(int a, int b = 2, int c = 3)"
    );
    assert_eq!(map.symbols[to[1].to].name, "same");
}

#[test]
fn a_notebook_is_one_program() {
    let cell = |number, declares, text: &str| Source {
        path: format!("n.ccnb/cell-{number}.c").into(),
        text: text.into(),
        is_cpp: false,
        cell: Some(Cell {
            notebook: "n.ccnb".into(),
            number,
            declares,
        }),
    };
    let map = Map::read(vec![
        cell(1, false, "int crates = twice(4);\n"),
        cell(2, true, "int twice(int n) { return n * 2; }\n"),
        cell(3, false, "crates = 5;\nprintf(\"%d\", crates);\n"),
    ]);
    assert_eq!(
        calls(&map),
        ["Cell 1 -> twice", "Cell 3 -> printf (library)"]
    );
    assert_eq!(
        links(&map, |kind| kind == LinkKind::Write),
        ["Cell 3 -> crates"]
    );
    let crates = symbol(&map, "crates");
    assert_eq!(map.symbols[crates.owner.unwrap()].name, "Cell 1");
    assert_eq!(symbol(&map, "Cell 3").steps.len(), 2);
    assert_eq!(
        map.entry(|_| true).map(|it| map.symbols[it].name.as_str()),
        Some("Cell 1")
    );
}

#[test]
fn lists_the_steps_of_a_function() {
    let map = read(&[(
        "a.c",
        "int f(int n) {\n    int all = 0;\n    for (int i = 0; i < n; i++) {\n        if (i > 3)\n            break;\n        else\n            all += i;\n    }\n    g(all);\n    return all;\n}\n",
    )]);
    let steps = symbol(&map, "f").steps.iter();
    let steps: Vec<_> = steps.map(|it| (it.kind, it.depth, it.place.line)).collect();
    assert_eq!(
        steps,
        [
            (StepKind::Declare, 0, 2),
            (StepKind::Loop, 0, 3),
            (StepKind::Test, 1, 4),
            (StepKind::Jump, 2, 5),
            (StepKind::Else, 1, 6),
            (StepKind::Other, 2, 7),
            (StepKind::Call, 0, 9),
            (StepKind::Return, 0, 10),
        ]
    );
}

#[test]
fn knows_what_is_at_the_cursor() {
    let text =
        "int load(int n) {\n    int m = n;\n    return m;\n}\nint main(void) {\n    load(3);\n}\n";
    let map = read(&[("a.c", text)]);
    let at = |words: &str| {
        let found = map.at(0, text.find(words).unwrap());
        found.map(|it| map.symbols[it].name.as_str())
    };
    assert_eq!(at("load(int"), Some("load"));
    assert_eq!(at("load(3"), Some("load"));
    assert_eq!(at("m;\n}"), Some("m"));
    assert_eq!(at("return"), Some("load"));
    assert_eq!(at("(3)"), Some("load"));
    assert_eq!(at("3)"), Some("main"));
}

#[test]
fn survives_unfinished_and_strange_code() {
    let deep = format!(
        "int f(void) {{ return {}1{}; }}",
        "(".repeat(20_000),
        ")".repeat(20_000)
    );
    let blocks = "void f(void) ".to_owned() + &"{".repeat(20_000);
    let circle = "struct A : B {}; struct B : A {}; using C = D; using D = C;\nint main() { A a; a.go(); C c; c.go(); }";
    for text in [
        "int main( {",
        "}}}}",
        "((((",
        "class",
        "x.y.z(",
        "auto a = a; int m() { auto b = b; b.go(); a.go(); }",
        "\u{feff}int é(void) { return ü(); }",
        "",
        "template <",
        "int f(int) { (*)(3); }",
        &deep,
        &blocks,
        circle,
    ] {
        read(&[("a.cpp", text)]);
        read(&[("a.c", text)]);
    }
}
