//! Where copied and deleted text is kept.

use std::collections::HashMap;

use crate::Shape;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    /// Whole lines end with a line break. The lines of a block have none at the end.
    pub text: String,
    pub shape: Shape,
}

#[derive(Default)]
pub struct Registers {
    by_name: HashMap<char, Register>,
}

/// How a text came to be there, which decides where it goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Copied,
    /// Less than a line.
    Small,
    Lines,
    /// Less than a line, but by a motion such as `%`, which Vi keeps with the lines.
    Both,
}

pub fn is_name(name: char) -> bool {
    name.is_ascii_alphanumeric() || "\"-_+*./:%".contains(name)
}

impl Registers {
    pub fn get(&self, name: char) -> Option<&Register> {
        self.by_name.get(&name.to_ascii_lowercase())
    }

    pub fn set(&mut self, name: char, register: Register) {
        self.by_name.insert(name, register);
    }

    /// Keeps a text. `name` is the register that was asked for.
    pub fn keep(&mut self, name: Option<char>, register: Register, taken: Taken) {
        if name == Some('_') {
            return;
        }
        let named = name.filter(|name| *name != '"');
        if let Some(name) = named {
            self.keep_named(name, register.clone());
        } else if taken == Taken::Copied {
            self.set('0', register.clone());
        }
        if matches!(taken, Taken::Lines | Taken::Both) {
            for number in ('1'..='8').rev() {
                if let Some(older) = self.by_name.remove(&number) {
                    self.set((number as u8 + 1) as char, older);
                }
            }
            self.set('1', register.clone());
        }
        if named.is_none() && matches!(taken, Taken::Small | Taken::Both) {
            self.set('-', register.clone());
        }
        let last = match named {
            Some(name) => self.get(name).cloned().unwrap_or(register),
            None => register,
        };
        self.set('"', last);
    }

    fn keep_named(&mut self, name: char, register: Register) {
        let lower = name.to_ascii_lowercase();
        let old = self.by_name.remove(&lower);
        let new = match old {
            Some(mut old) if name.is_ascii_uppercase() => {
                if old.shape != Shape::Line && register.shape == Shape::Line {
                    old.text.push('\n');
                    old.shape = Shape::Line;
                }
                old.text.push_str(&register.text);
                if old.shape == Shape::Line && !old.text.ends_with('\n') {
                    old.text.push('\n');
                }
                old
            }
            _ => register,
        };
        self.set(lower, new);
    }
}
