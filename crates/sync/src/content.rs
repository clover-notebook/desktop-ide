//! What of a file goes to other computers, and its name in Git. Comparing these names
//! tells whether two computers have the same file, without downloading it.

use std::fmt::Write;
use std::path::Path;

use clover_cells::file::{Cell, Notebook, is_notebook};
use sha2::{Digest, Sha256};

/// Git repositories use one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha256,
}

impl Hash {
    /// Every name of a repository shows by its length what it uses.
    pub fn of(name: &str) -> Self {
        if name.len() == 64 {
            Self::Sha256
        } else {
            Self::Sha1
        }
    }

    pub fn name(self, bytes: &[u8]) -> String {
        let head = format!("blob {}\0", bytes.len());
        match self {
            Self::Sha1 => {
                let mut hash = sha1_smol::Sha1::new();
                hash.update(head.as_bytes());
                hash.update(bytes);
                hash.digest().to_string()
            }
            Self::Sha256 => {
                let mut hash = Sha256::new();
                hash.update(head.as_bytes());
                hash.update(bytes);
                hash.finalize().iter().fold(String::new(), |mut all, byte| {
                    let _ = write!(all, "{byte:02x}");
                    all
                })
            }
        }
    }
}

fn notebook(path: &Path, bytes: &[u8]) -> Option<Notebook> {
    if !is_notebook(path) {
        return None;
    }
    Notebook::read(std::str::from_utf8(bytes).ok()?).ok()
}

/// What the programs of a notebook wrote stays on the computer. Otherwise every run would
/// be a change.
pub fn shared(path: &Path, bytes: Vec<u8>) -> Vec<u8> {
    match notebook(path, &bytes) {
        Some(notebook) => notebook.without_outputs().write().into_bytes(),
        None => bytes,
    }
}

/// What to write here for a file that comes in. Cells that stayed the same keep what
/// their programs wrote.
pub fn received(path: &Path, theirs: &[u8], mine: Option<&[u8]>) -> Vec<u8> {
    let old = mine.and_then(|bytes| notebook(path, bytes));
    let (Some(mut new), Some(old)) = (notebook(path, theirs), old) else {
        return theirs.to_vec();
    };
    let mut left = old.cells;
    let is_same = |a: &Cell, b: &Cell| a.kind == b.kind && a.source == b.source;
    for cell in &mut new.cells {
        if let Some(at) = left.iter().position(|it| is_same(it, cell)) {
            cell.output = left.remove(at).output;
        }
    }
    new.write().into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_contents_like_git() {
        // git hash-object
        assert_eq!(
            Hash::Sha1.name(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        assert_eq!(
            Hash::Sha256.name(b"hello\n"),
            "2cf8d83d9ee29543b34a87727421fdecb7e3f3a183d337639025de576db9ebb4"
        );
        assert_eq!(Hash::of(&Hash::Sha1.name(b"")), Hash::Sha1);
        assert_eq!(Hash::of(&Hash::Sha256.name(b"")), Hash::Sha256);
    }

    #[test]
    fn results_of_a_notebook_stay_here() {
        let path = Path::new("notes.ccnb");
        let with = |sources: &[(&str, &str)]| {
            let mut notebook = Notebook::default();
            notebook.cells.clear();
            for (source, text) in sources {
                let mut cell = Cell::new(clover_cells::file::Kind::Code, *source);
                cell.output = (!text.is_empty()).then(|| clover_cells::file::Output {
                    text: (*text).into(),
                    ..Default::default()
                });
                notebook.cells.push(cell);
            }
            notebook.write().into_bytes()
        };
        let mine = with(&[("a();", "one"), ("b();", "two")]);
        assert_eq!(
            shared(path, mine.clone()),
            with(&[("a();", ""), ("b();", "")])
        );
        let theirs = with(&[("c();", ""), ("b();", "")]);
        assert_eq!(
            received(path, &theirs, Some(&mine)),
            with(&[("c();", ""), ("b();", "two")])
        );
        let damaged = b"{ not a notebook".to_vec();
        assert_eq!(shared(path, damaged.clone()), damaged);
        assert_eq!(received(path, &damaged, Some(&mine)), damaged);
    }
}
