//! What is in files that people rather see as a tree, a table or bytes than as text.
//! It never writes a file: the text stays the only copy that people edit.

pub mod bytes;
pub mod json;
pub mod layout;
pub mod table;

/// The line of a place in a text and the letter in it, both from 1.
pub fn position(source: &str, at: usize) -> (u32, u32) {
    let before = &source[..source.floor_char_boundary(at)];
    let line = before.rfind('\n').map_or(0, |end| end + 1);
    let lines = before.matches('\n').count();
    (lines as u32 + 1, before[line..].chars().count() as u32 + 1)
}
