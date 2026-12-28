//! How folders look in the repository, as `src/sync/remote.ts` of the web IDE has it.
//! Each is a folder of ordinary files that people can read on GitHub, with one small file
//! that describes it. Everything else in the repository is left alone.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use clover_github::branch::Entry;
use serde::Deserialize;
use serde_json::json;

use crate::folder::{MOST_BYTES, is_allowed, is_private, parents};

pub const DESCRIPTION: &str = ".clover.json";
const FORMAT: &str = "clover-workspace";
const MOST_NAME: usize = 48;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspace {
    /// In the repository.
    pub folder: String,
    pub id: String,
    pub name: String,
    /// Folders without files.
    pub empty: BTreeSet<String>,
    /// Those that this computer can't have. They stay in the description.
    pub strange: BTreeSet<String>,
    /// The name in Git of the file that describes it.
    pub description: Option<String>,
    /// Names in Git, by path.
    pub files: BTreeMap<String, String>,
    pub starts: HashSet<String>,
    /// What can't be here. It is neither deleted nor replaced.
    pub blocked: BTreeSet<String>,
}

pub fn describe(id: &str, name: &str, empty: &BTreeSet<String>) -> String {
    let all = json!({
        "format": FORMAT,
        "version": 1,
        "id": id,
        "name": name,
        "folders": empty,
    });
    // The same text as the web IDE writes, or both would correct each other forever.
    serde_json::to_string_pretty(&all).expect("only words") + "\n"
}

/// Where the descriptions are.
pub fn descriptions(entries: &[Entry]) -> impl Iterator<Item = (&str, &Entry)> {
    entries.iter().filter_map(|entry| {
        let folder = entry.path.strip_suffix(DESCRIPTION)?.strip_suffix('/')?;
        (!folder.contains('/') && entry.is_file()).then_some((folder, entry))
    })
}

/// Reads one with its files. Nothing means that this version of the app doesn't know the
/// form, or that the file is damaged.
pub fn read(folder: &str, text: &[u8], sha: &str, entries: &[Entry]) -> Option<Workspace> {
    #[derive(Deserialize)]
    struct Described {
        format: String,
        version: u32,
        id: String,
        name: String,
        folders: Vec<String>,
    }
    let it: Described = serde_json::from_slice(text).ok()?;
    let is_id = |id: &str| {
        (1..=64).contains(&id.len())
            && id
                .bytes()
                .all(|it| it.is_ascii_alphanumeric() || b"-_".contains(&it))
    };
    let name: String = it.name.trim().chars().take(MOST_NAME).collect();
    if it.format != FORMAT || it.version != 1 || !is_id(&it.id) || name.is_empty() {
        return None;
    }
    let (empty, strange) = it.folders.into_iter().partition(|it| fits(it));
    let mut workspace = Workspace {
        folder: folder.to_owned(),
        id: it.id,
        name,
        empty,
        strange,
        description: Some(sha.to_owned()),
        ..Workspace::default()
    };
    let inside = entries.iter().filter(|entry| !entry.is_folder());
    let inside: Vec<_> = inside
        .filter_map(|entry| {
            let path = entry.path.strip_prefix(folder)?.strip_prefix('/')?;
            (path != DESCRIPTION).then_some((path, entry))
        })
        .collect();
    // Windows and macOS take Main.c and main.c for the same file, and a file can't have
    // the name of a folder.
    let folders = inside.iter().flat_map(|(path, _)| parents(path));
    let mut taken: HashSet<String> = folders.map(str::to_lowercase).collect();
    // Two folders whose names only differ in that would become one.
    let mut spelled: HashMap<String, &str> = HashMap::new();
    for (path, entry) in inside {
        let mut is_mixed = false;
        for parent in parents(path) {
            is_mixed |= *spelled.entry(parent.to_lowercase()).or_insert(parent) != parent;
        }
        let is_large = entry.size > MOST_BYTES as u64;
        if is_mixed
            || is_large
            || !entry.is_file()
            || !fits(path)
            || !taken.insert(path.to_lowercase())
        {
            workspace.blocked.insert(path.to_owned());
        } else {
            workspace.files.insert(path.to_owned(), entry.sha.clone());
            if entry.can_start() {
                workspace.starts.insert(path.to_owned());
            }
        }
    }
    Some(workspace)
}

/// Whether a path can be in a folder of this computer. Anybody who can change the
/// repository chose it, so it must not lead out of the folder or into one of Git.
fn fits(path: &str) -> bool {
    path.split('/')
        .all(|part| is_allowed(part) && !is_private(part))
}

/// The name of a project as that of a folder.
pub fn folder_name(name: &str) -> String {
    let is_fine = |letter: char| letter.is_alphanumeric() || " ()._-".contains(letter);
    let mut base = String::new();
    for letter in name.chars() {
        if is_fine(letter) {
            base.push(letter);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let base = base.trim_matches(['.', ' ', '-']);
    // Such as "con", which Windows doesn't allow.
    let is_fine = !base.is_empty() && is_allowed(base);
    if is_fine { base } else { "workspace" }.to_owned()
}

/// A folder for a new one that is still free.
pub fn new_folder<'a>(
    name: &str,
    entries: &'a [Entry],
    more: impl Iterator<Item = &'a str>,
) -> String {
    let taken = entries
        .iter()
        .filter_map(|entry| entry.path.split('/').next());
    let taken: HashSet<String> = taken.chain(more).map(str::to_lowercase).collect();
    free(&folder_name(name), "-", &taken)
}

/// A name that no other has.
pub fn new_name<'a>(name: &str, others: impl Iterator<Item = &'a str>) -> String {
    let taken = others.map(str::to_lowercase).collect();
    let short: String = name.trim().chars().take(MOST_NAME - 4).collect();
    free(short.trim_end(), " ", &taken)
}

fn free(base: &str, gap: &str, taken: &HashSet<String>) -> String {
    let numbered = (2..).map(|at| format!("{base}{gap}{at}"));
    let mut names = std::iter::once(base.to_owned()).chain(numbered);
    names
        .find(|name| !taken.contains(&name.to_lowercase()))
        .expect("there is always another number")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(all: &[(&str, &str, &str)]) -> Vec<Entry> {
        let entry = |(path, mode, kind): &(&str, &str, &str)| json!({ "path": path, "mode": mode, "type": kind, "sha": format!("sha of {path}") });
        serde_json::from_value(all.iter().map(entry).collect()).unwrap()
    }

    #[test]
    fn writes_what_the_web_ide_writes() {
        let empty = BTreeSet::from(["src/old".to_owned()]);
        assert_eq!(
            describe("a-1", "Été", &empty),
            "{\n  \"format\": \"clover-workspace\",\n  \"version\": 1,\n  \"id\": \"a-1\",\n  \"name\": \"Été\",\n  \"folders\": [\n    \"src/old\"\n  ]\n}\n"
        );
        assert!(describe("a", "b", &BTreeSet::new()).contains("\"folders\": []"));
    }

    #[test]
    fn leaves_dangerous_and_unclear_paths_alone() {
        let file = "100644";
        let all = entries(&[
            ("Game", "040000", "tree"),
            ("Game/.clover.json", file, "blob"),
            ("Game/main.c", file, "blob"),
            ("Game/Main.c", file, "blob"),
            ("Game/run.sh", "100755", "blob"),
            ("Game/link", "120000", "blob"),
            ("Game/other", "160000", "commit"),
            ("Game/../out.c", file, "blob"),
            ("Game/.git/hooks/pre-commit", file, "blob"),
            ("Game/.GIT/config", file, "blob"),
            ("Game/build/a.o", file, "blob"),
            ("Game/a:b.c", file, "blob"),
            ("Game/src/a.c", file, "blob"),
            ("Game/SRC/b.c", file, "blob"),
            ("Game/.clang-format", file, "blob"),
            ("Game2/x.c", file, "blob"),
            ("deep/er/.clover.json", file, "blob"),
        ]);
        let found: Vec<_> = descriptions(&all).map(|(folder, _)| folder).collect();
        assert_eq!(found, ["Game"]);
        let empty = BTreeSet::from(["art".to_owned(), "../../etc".to_owned()]);
        let text = describe("a-1", " Game ", &empty);
        let game = read("Game", text.as_bytes(), "s", &all).unwrap();
        assert_eq!(game.name, "Game");
        assert_eq!(game.empty, BTreeSet::from(["art".to_owned()]));
        let files: Vec<_> = game.files.keys().map(String::as_str).collect();
        assert_eq!(files, [".clang-format", "main.c", "run.sh", "src/a.c"]);
        assert_eq!(game.starts, HashSet::from(["run.sh".to_owned()]));
        assert_eq!(game.blocked.len(), 9);
        for wrong in [
            "",
            "{}",
            &text.replace("a-1", "a/1"),
            &text.replace(": 1", ": 2"),
        ] {
            assert_eq!(read("Game", wrong.as_bytes(), "s", &all), None);
        }
    }

    #[test]
    fn finds_free_names() {
        let all = entries(&[
            ("Game/a.c", "100644", "blob"),
            ("README.md", "100644", "blob"),
        ]);
        assert_eq!(new_folder("game", &all, std::iter::empty()), "game-2");
        assert_eq!(
            new_folder("a/b: c", &all, ["a-b- c"].into_iter()),
            "a-b- c-2"
        );
        assert_eq!(new_folder("...", &all, std::iter::empty()), "workspace");
        assert_eq!(new_name("Game", ["game", "Game 2"].into_iter()), "Game 3");
    }
}
