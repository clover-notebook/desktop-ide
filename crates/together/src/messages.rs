//! What the host and a guest send each other, inside of the encryption.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_general_category::{GeneralCategory as Category, get_general_category};
use unicode_normalization::UnicodeNormalization;

use crate::lock::Wrong;

/// A message starts with a byte for its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// JSON.
    Note(Note),
    /// A change of the files, in the form of Yjs.
    Change(Vec<u8>),
    /// What the sender has of the files. The answer is a change with the rest.
    Have(Vec<u8>),
    /// All files. They replace what the guest had.
    Files(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Edit,
    View,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// 0 is the host.
    pub id: u32,
    pub name: String,
    /// Below `COLORS`.
    pub color: usize,
    pub role: Role,
    /// Whether the connection was lost for the moment.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
}

pub const COLORS: usize = 8;

/// Where someone's cursor is. Positions are those of Yjs, which stay right.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Whereabouts {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Note {
    /// From a guest. The ticket lets someone back in who was in already.
    Join {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket: Option<String>,
    },
    /// From a guest.
    Place {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<Place>,
    },
    /// All others are from the host.
    Wait,
    Welcome {
        id: u32,
        name: String,
        ticket: String,
        /// The guest's files are from before a lost connection and still good.
        again: bool,
    },
    Members {
        members: Vec<Member>,
    },
    Places {
        places: Vec<Whereabouts>,
    },
    Refused,
    Removed,
    Ended,
    /// Something that a newer version says.
    #[serde(other)]
    Unknown,
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let note;
        let (kind, content) = match self {
            Self::Note(it) => {
                note = serde_json::to_vec(it).expect("a note is always JSON");
                (0, &note)
            }
            Self::Change(bytes) => (1, bytes),
            Self::Have(bytes) => (2, bytes),
            Self::Files(bytes) => (3, bytes),
        };
        [&[kind], content.as_slice()].concat()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Wrong> {
        let (kind, content) = bytes.split_first().ok_or(Wrong)?;
        match kind {
            0 => serde_json::from_slice(content)
                .map(Self::Note)
                .map_err(|_| Wrong),
            1 => Ok(Self::Change(content.to_vec())),
            2 => Ok(Self::Have(content.to_vec())),
            3 => Ok(Self::Files(content.to_vec())),
            _ => Err(Wrong),
        }
    }
}

const PIECE: usize = 192 * 1024;
/// A session holds less than this. More would only be meant to fill the memory.
pub const LARGEST: usize = 40 * 1024 * 1024;

/// Pieces small enough for the relay. Their first byte says whether more come.
pub fn pieces(bytes: &[u8]) -> impl Iterator<Item = Vec<u8>> {
    let count = bytes.len().div_ceil(PIECE).max(1);
    (0..count).map(move |at| {
        let end = bytes.len().min((at + 1) * PIECE);
        [&[u8::from(at + 1 < count)], &bytes[at * PIECE..end]].concat()
    })
}

#[derive(Debug)]
pub struct Joiner {
    whole: Vec<u8>,
    pub largest: usize,
}

impl Joiner {
    pub fn new(largest: usize) -> Self {
        Self {
            whole: Vec::new(),
            largest,
        }
    }

    /// The whole message, once its last piece is here.
    pub fn add(&mut self, piece: &[u8]) -> Result<Option<Vec<u8>>, Wrong> {
        let (more, part) = piece.split_first().ok_or(Wrong)?;
        if self.whole.len() + part.len() > self.largest {
            return Err(Wrong);
        }
        self.whole.extend_from_slice(part);
        Ok((*more == 0).then(|| std::mem::take(&mut self.whole)))
    }
}

const LONGEST_NAME: usize = 32;

/// A name is only what someone typed. Nothing in it may change how the text around it
/// reads, such as marks that turn the writing direction around.
pub fn clean_name(name: &str) -> String {
    let is_letter = |letter: &char| {
        !matches!(
            get_general_category(*letter),
            Category::Control
                | Category::Format
                | Category::LineSeparator
                | Category::ParagraphSeparator
                | Category::PrivateUse
                | Category::Unassigned
        )
    };
    let letters: String = name.nfc().filter(is_letter).collect();
    let words = letters.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(LONGEST_NAME).collect();
    short.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_have_the_form_of_the_web_ide() {
        let is = |note: Note, json: &str| {
            let bytes = Message::Note(note.clone()).encode();
            assert_eq!(bytes[0], 0);
            assert_eq!(std::str::from_utf8(&bytes[1..]).unwrap(), json);
            assert_eq!(Message::decode(&bytes), Ok(Message::Note(note)));
        };
        let name = String::from("Ada");
        is(
            Note::Join {
                name: name.clone(),
                ticket: None,
            },
            r#"{"type":"join","name":"Ada"}"#,
        );
        is(Note::Place { place: None }, r#"{"type":"place"}"#);
        is(Note::Wait, r#"{"type":"wait"}"#);
        is(
            Note::Members {
                members: vec![Member {
                    id: 1,
                    name,
                    color: 2,
                    role: Role::View,
                    away: true,
                }],
            },
            r#"{"type":"members","members":[{"id":1,"name":"Ada","color":2,"role":"view","away":true}]}"#,
        );
    }

    #[test]
    fn long_messages_travel_in_pieces() {
        let mut joiner = Joiner::new(LARGEST);
        for size in [0, 1, PIECE, PIECE + 1, 3 * PIECE] {
            let bytes: Vec<u8> = (0..size).map(|at| at as u8).collect();
            let all: Vec<_> = pieces(&bytes).collect();
            assert_eq!(all.len(), size.div_ceil(PIECE).max(1));
            let (last, first) = all.split_last().unwrap();
            for piece in first {
                assert_eq!(joiner.add(piece), Ok(None));
            }
            assert_eq!(joiner.add(last), Ok(Some(bytes)));
        }
        let mut small = Joiner::new(3);
        assert_eq!(small.add(&[1, 1, 2]), Ok(None));
        assert_eq!(small.add(&[0, 3, 4]), Err(Wrong));
        assert_eq!(small.add(&[]), Err(Wrong));
    }

    #[test]
    fn a_name_can_not_change_the_text_around_it() {
        assert_eq!(
            clean_name("  Ada \n Lovelace\u{202e}\u{200b} "),
            "Ada Lovelace"
        );
        assert_eq!(clean_name("e\u{301}"), "é");
        assert_eq!(clean_name("\u{202e}\n"), "");
        assert_eq!(clean_name(&"é".repeat(50)).chars().count(), 32);
        assert_eq!(clean_name("سيليست"), "سيليست");
    }
}
