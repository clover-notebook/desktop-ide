//! Writes the fingerprint, the size and the list of files into the recipes of the
//! catalog, after someone changed a version or added a library:
//!
//!     cargo run -p clover-libraries --example note -- raylib sqlite
//!
//! Without names, it does so for those that have none yet.

use std::fs;
use std::path::Path;

use clover_libraries::recipe::{Recipe, all};
use clover_libraries::{Watch, download, fingerprint};

fn main() {
    let chosen: Vec<String> = std::env::args().skip(1).collect();
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog");
    for recipe in all() {
        let is_chosen = match chosen.is_empty() {
            true => recipe.source.fingerprint.is_empty(),
            false => chosen.contains(&recipe.id),
        };
        if !is_chosen {
            continue;
        }
        let mut recipe: Recipe = recipe.clone();
        recipe.source.files.clear();
        let watch = Watch::default();
        let files = download(&recipe.source, &watch)
            .unwrap_or_else(|problem| panic!("{}: {problem}", recipe.id));
        let copied = |name: &String| recipe.source.copies.contains_key(name);
        if recipe.source.one_by_one {
            let names = files.keys().filter(|name| !copied(name)).cloned();
            recipe.source.files = names.collect();
            let bytes: usize = files.values().map(Vec::len).sum();
            recipe.source.size = bytes as u64;
        } else {
            recipe.source.size = watch.read();
        }
        recipe.source.fingerprint = fingerprint(&files);
        println!(
            "{}: {} files, {} bytes to download",
            recipe.id,
            files.len(),
            recipe.source.size
        );
        let text = serde_json::to_string_pretty(&recipe).expect("it was read before") + "\n";
        fs::write(catalog.join(&recipe.id).join("library.json"), text).expect("it can be written");
    }
}
