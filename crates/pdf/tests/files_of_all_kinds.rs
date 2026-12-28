//! Reads small PDF files that the tests write themselves.

use clover_pdf::{File, Goal, Problem};

#[derive(Clone, Copy)]
struct Sheet {
    lines: &'static [&'static str],
    turn: u16,
    /// What a link over the first line does, as the file has it.
    link: &'static str,
}

const PLAIN: Sheet = Sheet {
    lines: &["Tides of the harbor", "High water at noon"],
    turn: 0,
    link: "",
};

/// Pages of 400 by 500 points. The first is object 4, the second object 6, and so on.
fn write(sheets: &[Sheet], root: &str, more: &[&str]) -> Vec<u8> {
    let pages: Vec<_> = (0..sheets.len())
        .map(|it| format!("{} 0 R", 4 + it * 2))
        .collect();
    let mut objects = vec![
        format!("<</Type/Catalog/Pages 2 0 R{root}>>"),
        format!(
            "<</Type/Pages/Count {}/Kids[{}]>>",
            sheets.len(),
            pages.join(" ")
        ),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    for sheet in sheets {
        let link = if sheet.link.is_empty() {
            String::new()
        } else {
            format!(
                "/Annots[<</Subtype/Link/Rect[40 435 240 458]{}>>]",
                sheet.link
            )
        };
        let text = objects.len() + 2;
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Rotate {}\
             /Resources<</Font<</F 3 0 R>>>>/Contents {text} 0 R{link}>>",
            sheet.turn
        ));
        let lines: Vec<_> = sheet
            .lines
            .iter()
            .map(|line| format!("({line}) Tj T*"))
            .collect();
        let text = format!("BT /F 18 Tf 24 TL 40 440 Td {} ET", lines.join(" "));
        objects.push(format!(
            "<</Length {}>>stream\n{text}\nendstream",
            text.len()
        ));
    }
    objects.extend(more.iter().map(|&it| it.to_owned()));
    let mut file = "%PDF-1.4\n".to_owned();
    let mut table = String::new();
    for (number, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", file.len());
        file += &format!("{} 0 obj{object}endobj\n", number + 1);
    }
    let (start, count) = (file.len(), objects.len() + 1);
    file += &format!(
        "xref\n0 {count}\n0000000000 65535 f \n{table}\
         trailer<</Size {count}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF"
    );
    file.into_bytes()
}

fn open(sheets: &[Sheet]) -> File {
    File::open(write(sheets, "", &[]), "").expect("a PDF")
}

/// The rows and columns of the pixels that aren't white: top, bottom, left, right.
fn ink(file: &File, top: u32, height: u32) -> Option<[usize; 4]> {
    let (width, _) = file.sizes[0];
    let picture = file.draw(0, 1., top, width as u32, height)?;
    let dark = picture.pixels.as_chunks::<4>().0.iter().enumerate();
    let places: Vec<_> = dark
        .filter(|(_, pixel)| pixel[0] < 128)
        .map(|(at, _)| (at / picture.width as usize, at % picture.width as usize))
        .collect();
    let rows = places.iter().map(|place| place.0);
    let columns = places.iter().map(|place| place.1);
    Some([
        rows.clone().min()?,
        rows.max()?,
        columns.clone().min()?,
        columns.max()?,
    ])
}

#[test]
fn reads_and_finds_text() {
    let words = open(&[PLAIN]).words(0);
    assert_eq!(words.text.trim(), "Tides of the harbor\nHigh water at noon");
    let found = words.find("WATER");
    let place = words.areas(&found[0])[0];
    assert!(place.top > 60. && place.bottom < 95., "{place:?}");
    assert!(place.left > 70. && place.right < 140., "{place:?}");
}

/// Programs write what a joined letter stands for, and nothing for a decoration.
#[test]
fn reads_what_a_drawing_stands_for() {
    let file = open(&[Sheet {
        lines: &["No ) Tj /Span <</ActualText(wind)>> BDC (@) Tj EMC \
             /Span <</ActualText()>> BDC (12) Tj EMC ( today"],
        ..PLAIN
    }]);
    let words = file.words(0);
    assert_eq!(words.text.trim_end(), "No wind today");
    assert_eq!(words.find("wind").len(), 1);
    assert!(words.find("12").is_empty());
}

#[test]
fn draws_a_page_in_parts() {
    let file = open(&[PLAIN]);
    let [top, bottom, left, _] = ink(&file, 0, 500).expect("text");
    assert!((40..50).contains(&top) && (84..92).contains(&bottom));
    assert!((38..46).contains(&left));
    // The second line alone, in a part that starts above it.
    let [top, ..] = ink(&file, 65, 100).expect("text");
    assert!((3..12).contains(&top), "{top}");
    assert_eq!(ink(&file, 200, 100), None);
}

#[test]
fn turns_a_page_with_its_text() {
    let turned = Sheet { turn: 90, ..PLAIN };
    let file = open(&[turned]);
    assert_eq!(file.sizes, [(500., 400.)]);
    let [_, _, left, right] = ink(&file, 0, 400).expect("text");
    let words = file.words(0);
    let areas = words.areas(&(0..words.text.len()));
    let from = areas.iter().map(|it| it.left).fold(f32::MAX, f32::min);
    let to = areas.iter().map(|it| it.right).fold(0., f32::max);
    assert!(from <= left as f32 + 1. && to >= right as f32 - 1.);
    assert!(from > 390., "{from}");
}

#[test]
fn follows_links_to_pages_and_addresses_only() {
    let link = |link| Sheet { link, ..PLAIN };
    let file = open(&[
        link("/Dest[6 0 R/XYZ 0 400 null]"),
        link("/A<</S/URI/URI(https://example.org/tides)>>"),
        link("/A<</S/Launch/F(calc.exe)>>"),
        link("/Dest[99 0 R/Fit]"),
    ]);
    let first = file.links(0);
    assert_eq!(first[0].goal, Goal::Page(1, Some(100.)));
    assert!(first[0].place.contains(50., 50.) && !first[0].place.contains(50., 80.));
    let address = Goal::Address("https://example.org/tides".into());
    assert_eq!(file.links(1)[0].goal, address);
    assert_eq!(file.links(2), []);
    assert_eq!(file.links(3), []);
}

#[test]
fn lists_chapters_that_lead_back_to_themselves_once() {
    let more = [
        "<</First 9 0 R>>",
        "<</Title(Water)/Dest[4 0 R/Fit]/First 10 0 R/Next 9 0 R>>",
        "<</Title<FEFF00C900740065>/Dest[6 0 R/FitH 250]/First 9 0 R>>",
    ];
    let file = write(&[PLAIN, PLAIN], "/Outlines 8 0 R", &more);
    let contents = File::open(file, "").expect("a PDF").contents();
    let short: Vec<_> = contents
        .into_iter()
        .map(|it| (it.title, it.depth, it.goal))
        .collect();
    assert_eq!(
        short,
        [
            ("Water".to_owned(), 0, Some(Goal::Page(0, None))),
            ("Éte".to_owned(), 1, Some(Goal::Page(1, Some(250.)))),
        ]
    );
}

#[test]
fn asks_for_a_password() {
    let bytes = include_bytes!("files/protected.pdf");
    let open = |password| File::open(bytes.to_vec(), password);
    assert_eq!(open("").err(), Some(Problem::Password));
    assert_eq!(open("wrong").err(), Some(Problem::Password));
    let file = open("clover").expect("the right password");
    assert_eq!(file.words(0).text.trim(), "Only for the crew");
}

#[test]
fn says_that_a_file_is_broken() {
    let whole = write(&[PLAIN], "", &[]);
    for bytes in [b"".to_vec(), b"%PDF-1.7 nothing".to_vec(), vec![0xff; 300]] {
        assert_eq!(File::open(bytes, "").err(), Some(Problem::Broken));
    }
    // Whatever is left of a file, reading it ends.
    for end in (0..whole.len()).step_by(37) {
        if let Ok(file) = File::open(whole[..end].to_vec(), "") {
            file.words(0);
            file.links(0);
            file.draw(0, 1., 0, 400, 500);
        }
    }
}
