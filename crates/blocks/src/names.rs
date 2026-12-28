//! Which names someone can use at a place.

use std::collections::BTreeSet;

use crate::{Home, Kind, Part, Program, Role};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Variable,
    Array,
    /// A `#define`.
    Constant,
    Function,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub sort: Sort,
    /// The type of a variable, or what a function returns.
    pub kind: String,
    /// How many values a function takes.
    pub values: usize,
}

impl Program {
    fn known(&self, block: usize) -> Option<Known> {
        let it = &self.blocks[block];
        let sort = match it.kind {
            Kind::Variable | Kind::Parameter | Kind::For | Kind::Each => Sort::Variable,
            Kind::Array => Sort::Array,
            Kind::Define => Sort::Constant,
            Kind::Function => Sort::Function,
            _ => return None,
        };
        let values = match sort {
            Sort::Function => self.lists_of(block).next().map_or(0, |list| {
                let list = &self.lists[list];
                list.items.len() * usize::from(list.role == Role::Parameters)
            }),
            _ => 0,
        };
        let label = match sort {
            Sort::Function => "Returns",
            _ => "Type",
        };
        Some(Known {
            name: self.name(block)?.to_owned(),
            sort,
            kind: self.field(block, label).unwrap_or_default().to_owned(),
            values,
        })
    }

    /// Names that a new block at this place of a list can use, the nearest first.
    pub fn names_in(&self, mut list: usize, mut at: usize) -> Vec<Known> {
        let mut found: Vec<Known> = Vec::new();
        let mut add = |known: Option<Known>| {
            found.extend(known.filter(|known| found.iter().all(|it| it.name != known.name)));
        };
        loop {
            let it = &self.lists[list];
            for &item in it.items.iter().take(at).rev() {
                add(self.known(item));
                // Between `#if` and `#endif` is the same place.
                if self.blocks[item].kind == Kind::Condition {
                    for list in self.lists_of(item) {
                        for &item in self.lists[list].items.iter().rev() {
                            add(self.known(item));
                        }
                    }
                }
            }
            let Some(owner) = it.owner else { break };
            for list in self.lists_of(owner) {
                if self.lists[list].role == Role::Parameters {
                    for &item in &self.lists[list].items {
                        add(self.known(item));
                    }
                }
            }
            add(self.known(owner));
            // Values and conditions of a block are in the place of the block.
            let mut block = owner;
            loop {
                match self.blocks[block].home {
                    Home::List(home, place) => {
                        (list, at) = (home, place);
                        break;
                    }
                    Home::Input(outer) => block = outer,
                }
            }
        }
        found
    }

    /// Names for a value that is already there.
    pub fn names_at(&self, value: usize) -> Vec<Known> {
        let statement = self.statement(value);
        let Home::List(list, at) = self.blocks[statement].home else {
            return Vec::new();
        };
        let mut names = self.names_in(list, at);
        // The condition of a loop knows its counter.
        let is_loop = matches!(self.blocks[statement].kind, Kind::For);
        if is_loop && let Some(counter) = self.known(statement) {
            names.retain(|name| name.name != counter.name);
            names.insert(0, counter);
        }
        names
    }

    /// `base`, or with a number behind it if the text has that name already.
    pub fn new_name(&self, base: &str) -> String {
        let is_letter = |char: char| char.is_alphanumeric() || char == '_';
        let words: BTreeSet<&str> = self.text.split(|char| !is_letter(char)).collect();
        let numbered = (2..).map(|number| format!("{base}{number}"));
        std::iter::once(base.to_owned())
            .chain(numbered)
            .find(|name| !words.contains(&**name))
            .unwrap_or_default()
    }

    /// Whether the text includes this header.
    pub fn includes(&self, header: &str) -> bool {
        self.blocks.iter().any(|block| {
            block.kind == Kind::Include
                && block.parts.iter().any(|part| match part {
                    Part::Field(field) => {
                        self.words(&field.range).trim_matches(['<', '>', '"']) == header
                    }
                    _ => false,
                })
        })
    }
}
