//! Where the blocks of the drawing are.

use std::collections::HashSet;

use clover_map::drawing::{Colors, svg};
use clover_map::layout::{Choices, EdgeKind, Layout, MOST_CARDS, Scope, WIDTH};
use clover_map::{Map, Source};

fn read(files: &[(&str, &str)]) -> Map {
    let sources = files.iter().map(|(path, text)| Source {
        path: path.into(),
        text: (*text).into(),
        is_cpp: false,
        cell: None,
    });
    Map::read(sources.collect())
}

fn choices(scope: Scope) -> Choices {
    Choices {
        scope,
        variables: true,
        library: false,
    }
}

fn names<'a>(map: &'a Map, layout: &Layout) -> Vec<&'a str> {
    let cards = layout.cards.iter();
    cards
        .map(|card| map.symbols[card.symbol].name.as_str())
        .collect()
}

fn assert_no_overlap(layout: &Layout) {
    for (at, a) in layout.cards.iter().enumerate() {
        for b in &layout.cards[at + 1..] {
            let beside = a.x + WIDTH <= b.x || b.x + WIDTH <= a.x;
            let below = a.y + a.height <= b.y || b.y + b.height <= a.y;
            assert!(beside || below, "{a:?} {b:?}");
        }
    }
}

#[test]
fn callers_are_left_of_what_they_call() {
    let map = read(&[(
        "a.c",
        "int total;\nvoid c(void) { a(); total = 1; }\nvoid b(void) { c(); c(); b(); }\n\
         void a(void) { b(); c(); puts(\"\"); }\nvoid alone(int n) { int m; }\nint main(void) { a(); return 0; }\n",
    )]);
    let layout = Layout::new(&map, &choices(Scope::All));
    assert_eq!(
        names(&map, &layout),
        ["total", "c", "b", "a", "alone", "main"]
    );
    assert_no_overlap(&layout);
    let x = |name: &str| {
        let at = names(&map, &layout)
            .iter()
            .position(|it| *it == name)
            .unwrap();
        layout.cards[at].x
    };
    assert!(x("main") < x("a") && x("a") < x("b") && x("b") < x("c") && x("c") < x("total"));
    let edge = |from: usize, to: usize| {
        layout
            .edges
            .iter()
            .find(|it| (it.from, it.to) == (from, to))
    };
    assert_eq!(edge(2, 1).unwrap().count, 2);
    assert_eq!(edge(1, 0).unwrap().kind, EdgeKind::Use);
    // Back to a caller, the arrow points to the left. Itself, it goes around.
    assert!(layout.route(edge(1, 3).unwrap()).direction < 0.);
    assert!(edge(2, 2).is_some());
    let mut with_library = choices(Scope::All);
    with_library.library = true;
    assert!(names(&map, &Layout::new(&map, &with_library)).contains(&"puts"));
}

#[test]
fn long_arrows_pass_between_the_blocks() {
    let map = read(&[(
        "a.c",
        "void d(void) {}\nvoid c(void) { d(); }\nvoid c2(void) { d(); }\nvoid b(void) { c(); c2(); }\n\
         int main(void) { b(); c(); d(); }\nvoid other(void) { b(); d(); }\n",
    )]);
    let mut layout = Layout::new(&map, &choices(Scope::All));
    let mut long = 0;
    for edge in &layout.edges {
        let route = layout.route(edge);
        long += usize::from(!edge.gaps.is_empty());
        for &[_, _, (x, y)] in &route.curves[..route.curves.len() - 1] {
            assert!(!layout.cards.iter().any(|card| card.has(x, y)));
        }
        for &(x, y) in &edge.gaps {
            let is_inside = |x: f32| layout.cards.iter().any(|card| card.has(x, y));
            assert!(!is_inside(x + 1.) && !is_inside(x + WIDTH / 2.));
        }
    }
    assert_eq!(long, 3);
    layout.put(0, (0., 5000.));
    assert!(
        layout
            .edges
            .iter()
            .filter(|it| it.to == 0)
            .all(|it| it.gaps.is_empty())
    );
}

#[test]
fn shows_a_file_or_a_function_with_its_neighbors() {
    let map = read(&[
        (
            "a.c",
            "#include \"b.h\"\nint main(void) { return one(); }\nvoid other(void) {}\n",
        ),
        ("b.h", "int one(void);\nint two(void);\n"),
        (
            "b.c",
            "#include \"b.h\"\nint one(void) { return two(); }\nint two(void) { return 2; }\n",
        ),
    ]);
    let file = Layout::new(&map, &choices(Scope::Sources(HashSet::from([0]))));
    assert_eq!(names(&map, &file), ["main", "other", "one"]);
    let two = map.symbols.iter().position(|it| it.name == "two").unwrap();
    let around = Layout::new(&map, &choices(Scope::Around(two)));
    assert_eq!(names(&map, &around), ["one", "two"]);
}

#[test]
fn stays_readable_with_many_functions() {
    let mut text = "int main(void) {\n".to_owned();
    for number in 0..400 {
        text += &format!("f{number}();\n");
    }
    text += "}\n";
    for number in 0..400 {
        text += &format!(
            "void f{number}(int a, int b) {{ f{}(); }}\n",
            (number * 7) % 400
        );
    }
    let map = read(&[("a.c", &text)]);
    let layout = Layout::new(&map, &choices(Scope::All));
    assert_eq!(
        (layout.cards.len(), layout.left_out),
        (MOST_CARDS, 401 - MOST_CARDS)
    );
    assert_no_overlap(&layout);
    let (left, top, right, bottom) = layout.bounds();
    let shape = (right - left) / (bottom - top);
    assert!((0.3..6.).contains(&shape), "{shape}");
}

#[test]
fn writes_a_picture() {
    let map = read(&[(
        "a.c",
        "int f(const char *a) { return a[0] < 3 && a[1]; }\nint main(void) { return f(\"\\\"<b>\"); }\n",
    )]);
    let layout = Layout::new(&map, &choices(Scope::All));
    let color = || "#123456".to_owned();
    let colors = Colors {
        background: color(),
        card: color(),
        border: color(),
        text: color(),
        muted: color(),
        accent: color(),
        function: color(),
        variable: color(),
        value: color(),
    };
    let picture = svg(&map, &layout, "a & b", &colors);
    assert!(picture.contains("a &amp; b") && picture.contains("a[0] &lt; 3 &amp;&amp; a[1]"));
    assert_eq!(
        picture.matches("<text").count(),
        picture.matches("</text>").count()
    );
    assert!(!picture.contains("<b>"));
    let empty = Layout::new(&Map::default(), &choices(Scope::All));
    assert!(svg(&Map::default(), &empty, "", &colors).ends_with("</svg>\n"));
}
