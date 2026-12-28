//! Shows what the app sees of a PDF file: `cargo run -p clover-pdf --example look -- file.pdf`

use std::time::Instant;

use clover_pdf::File;

fn main() {
    let mut words = std::env::args().skip(1);
    let path = words.next().expect("the path of a PDF file");
    let password = words.next().unwrap_or_default();
    let bytes = std::fs::read(path).expect("a file");
    let file = File::open(bytes, &password).expect("a PDF file");
    println!("{:?}, {} pages", file.title(), file.sizes.len());
    for entry in file.contents() {
        let space = "  ".repeat(entry.depth);
        println!("{space}{} {:?}", entry.title, entry.goal);
    }
    for (page, (width, height)) in file.sizes.iter().enumerate() {
        let before = Instant::now();
        let picture = file.draw(page, 2., 0, (width * 2.) as u32, (height * 2.) as u32);
        let time = before.elapsed();
        let state = if picture.is_some() { "drawn" } else { "broken" };
        println!("--- {} {width} × {height}, {state} in {time:?}", page + 1);
        println!("{}", file.words(page).text);
        for link in file.links(page) {
            println!("{:?} {:?}", link.place, link.goal);
        }
    }
}
