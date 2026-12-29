//! Prints real files and reads the result again.

use clover_page::escape;
use clover_pdf::{File, Goal};
use clover_print::{Block, Fonts, Kind, Pages, Section, Source, Style, Styles, Titles};
use clover_settings::settings::{Design, Inks, Paper, Print};

const REGULAR: &[u8] = include_bytes!("../../app/assets/fonts/JetBrainsMono-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../app/assets/fonts/JetBrainsMono-Bold.ttf");
const ITALIC: &[u8] = include_bytes!("../../app/assets/fonts/JetBrainsMono-Italic.ttf");
const CODE: &str = include_str!("../../profile/src/sampler.c");
const DESIGNS: [Design; 4] = [
    Design::Clover,
    Design::Simple,
    Design::Window,
    Design::Listing,
];

fn fonts(has_ligatures: bool) -> Fonts {
    let source = Source::Files(REGULAR, Some(BOLD), Some(ITALIC));
    Fonts::new(source, has_ligatures).unwrap()
}

/// Enough colors to see that they arrive.
fn colors(text: &str) -> Styles {
    let words = ["static", "int", "return", "if", "void", "for", "#include"];
    let mut styles = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = line.len() - line.trim_start().len();
        let style = |color, is_bold, is_italic| Style {
            color,
            is_bold,
            is_italic,
        };
        let trimmed = line.trim_start();
        if ["//", "/*", " *", "*"]
            .iter()
            .any(|it| trimmed.starts_with(it))
        {
            styles.push((at + start..at + line.len(), style(0x59_636e, false, true)));
        } else if let Some(word) = words.iter().find(|word| trimmed.starts_with(**word)) {
            let from = at + start;
            styles.push((from..from + word.len(), style(0xcf_222e, true, false)));
        }
        at += line.len();
    }
    styles
}

fn section(name: &str, text: &str) -> Section {
    Section {
        name: name.into(),
        blocks: vec![Block::new(Kind::Code, None, text, &colors(text), 4)],
    }
}

fn titles() -> Titles {
    Titles {
        title: "A program with a <long> name for its title page".into(),
        subtitle: "Everything about it".into(),
        date: "28 December 2026".into(),
        source: "Printed from Clover Notebook, desktop version 0.1.0".into(),
    }
}

fn notebook() -> Section {
    let code = "int n = 3;\nprintf(\"%d\\n\", n);\n";
    let block = |kind, label: Option<&str>, text| {
        Block::new(kind, label.map(Into::into), text, &Vec::new(), 4)
    };
    Section {
        name: "notes/first.ccnb".into(),
        blocks: vec![
            block(Kind::Note, None, "# Notes\n\nSome words."),
            block(Kind::Code, Some("Cell 1"), code),
            block(Kind::Output, Some("Output"), "3\n[Chart: Waves]"),
        ],
    }
}

fn files() -> Vec<Section> {
    let strange = "/* 日本語 é e\u{301} → ✓ مرحبا 😀 */ int a;\n\tint tab = 1 != 2;\n";
    let long = format!("int long_line[] = {{{}}};\n", "1234, ".repeat(60));
    vec![
        section("src/sampler.c", CODE),
        section(
            "src/a/very/long/folder/with/many/parts/that/no/page/has/room/for/in/one/line/strange.c",
            strange,
        ),
        section("long.h", &long),
        notebook(),
    ]
}

fn options(design: Design) -> Print {
    Print {
        design,
        title_page: true,
        author: "Ada".into(),
        ..Print::default()
    }
}

fn pdf(options: Print, fonts: &mut Fonts) -> (usize, Vec<u8>) {
    let pages = Pages::new(files(), options, titles(), fonts, false);
    let pdf = pages.pdf(fonts, &|| true).unwrap().unwrap();
    (pages.count(), pdf)
}

/// Saves every design where `CLOVER_PRINTED` says, to look at them.
#[test]
fn every_design_becomes_a_pdf() {
    let folder = std::env::var_os("CLOVER_PRINTED").map(std::path::PathBuf::from);
    let mut fonts = fonts(false);
    for (number, design) in DESIGNS.into_iter().enumerate() {
        for (colors, landscape, border, paper) in [
            (Inks::Light, false, true, Paper::A4),
            (Inks::Dark, true, true, Paper::A4),
            (Inks::Mono, false, false, Paper::Letter),
        ] {
            let options = Print {
                colors,
                landscape,
                border,
                paper,
                ..options(design)
            };
            let (count, bytes) = pdf(options, &mut fonts);
            if let Some(folder) = &folder {
                let name = format!("{number}-{colors:?}.pdf");
                std::fs::write(folder.join(name), &bytes).unwrap();
            }
            let file = File::open(bytes, "").unwrap();
            assert_eq!(file.sizes.len(), count);
            assert_eq!(file.title().as_deref(), Some(titles().title.as_str()));
            assert_eq!(file.sizes[0].0 > file.sizes[0].1, landscape);
        }
    }
}

#[test]
fn its_text_can_be_searched_and_copied() {
    for has_ligatures in [false, true] {
        let (count, bytes) = pdf(options(Design::Clover), &mut fonts(has_ligatures));
        let file = File::open(bytes, "").unwrap();
        let text: Vec<_> = (0..count).map(|page| file.words(page).text).collect();
        let all = text.join("\n");
        for words in [
            "int tab = 1 != 2;",
            "日本語",
            "→",
            "Cell 1",
            "[Chart: Waves]",
            "Printed from Clover Notebook, desktop version 0.1.0",
        ] {
            assert!(all.contains(words), "{words}");
        }
        // Its line number isn't taken along.
        assert!(CODE.lines().any(|line| line == "#include <stdio.h>"));
        assert!(
            text[2]
                .lines()
                .any(|line| line.trim() == "#include <stdio.h>")
        );
        assert!(all.contains("continued"));
    }
}

#[test]
fn the_contents_lead_to_the_files() {
    let (_, bytes) = pdf(options(Design::Simple), &mut fonts(false));
    let file = File::open(bytes, "").unwrap();
    let links = file.links(1);
    assert_eq!(links.len(), 4);
    let entries = file.contents();
    assert_eq!(entries[2].title, "long.h");
    for (link, entry) in links.iter().zip(&entries) {
        let (Goal::Page(page, _), Some(Goal::Page(same, _))) = (&link.goal, &entry.goal) else {
            panic!("leads somewhere else");
        };
        assert_eq!(page, same);
        let name = entry.title.rsplit('/').next().unwrap();
        assert!(file.words(*page).text.contains(name));
    }
}

#[test]
fn stops_when_nobody_wants_it() {
    let mut fonts = fonts(false);
    let pages = Pages::new(files(), Print::default(), titles(), &fonts, false);
    assert!(pages.pdf(&mut fonts, &|| false).is_none());
}

#[test]
fn a_web_page_has_everything_inside() {
    let mut fonts = fonts(false);
    let mut files = files();
    files.push(section(
        "<script>.c",
        "x = \"</text><script>alert(1)</script>\";\n",
    ));
    let pages = Pages::new(files, options(Design::Window), titles(), &fonts, false);
    let page = pages.web(&mut fonts, "A \"<font>", false);
    if let Some(folder) = std::env::var_os("CLOVER_PRINTED") {
        std::fs::write(std::path::Path::new(&folder).join("page.html"), &page).unwrap();
    }
    assert_eq!(page.matches("<svg ").count(), pages.count());
    assert!(!page.contains("<script"));
    assert!(page.contains(&escape(&titles().title)));
    assert!(page.contains("font-family: \"Code\"; font-weight: 700"));
    assert!(page.contains("src: url(data:font/ttf;base64,"));
    let printed = pages.web(&mut fonts, "", true);
    assert_eq!(printed.matches("<script").count(), 1);
}

/// How long a large project takes: `cargo test --release -p clover-print -- --ignored --nocapture`.
#[test]
#[ignore = "only measures"]
fn a_large_project_is_quick() {
    let mut fonts = fonts(false);
    let files = (0..500).map(|number| section(&format!("src/{number}.c"), CODE));
    let start = std::time::Instant::now();
    let pages = Pages::new(files.collect(), Print::default(), titles(), &fonts, false);
    println!(
        "{} pages planned after {:?}",
        pages.count(),
        start.elapsed()
    );
    let pdf = pages.pdf(&mut fonts, &|| true).unwrap().unwrap();
    println!(
        "{} MB written after {:?}",
        pdf.len() / 1_000_000,
        start.elapsed()
    );
    File::open(pdf, "").unwrap();
    println!("read again after {:?}", start.elapsed());
}
