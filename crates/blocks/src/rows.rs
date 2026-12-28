//! Blocks as lines on the screen, from the top to the bottom.

use std::collections::HashSet;

use crate::{Home, Kind, Program};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// Above everything, so that a block can go to the first place.
    Start,
    Block(usize),
    /// An `if` that is the only thing in the `else` of another one.
    ElseIf(usize),
    Else(usize),
    /// A list without anything in it yet.
    Empty(usize),
    /// Closes a block.
    End(usize),
    /// Closes a block with its condition.
    Until(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub what: What,
    /// The blocks around it, from the outermost.
    pub around: Vec<usize>,
}

impl Program {
    fn is_line_list(&self, list: usize) -> bool {
        self.lists[list].role.has_lines()
    }

    /// Whether a block has other lines in it.
    pub fn is_group(&self, block: usize) -> bool {
        self.lists_of(block).any(|list| self.is_line_list(list))
    }

    /// All lines. Groups that start at one of these places are closed.
    pub fn rows(&self, closed: &HashSet<usize>) -> Vec<Row> {
        let mut rows = vec![Row {
            what: What::Start,
            around: Vec::new(),
        }];
        self.add_rows(0, &mut Vec::new(), closed, &mut rows);
        rows
    }

    fn add_rows(
        &self,
        list: usize,
        around: &mut Vec<usize>,
        closed: &HashSet<usize>,
        rows: &mut Vec<Row>,
    ) {
        for &item in &self.lists[list].items {
            let mut add = |what: What, around: &[usize]| {
                rows.push(Row {
                    what,
                    around: around.to_vec(),
                });
            };
            add(What::Block(item), around);
            let is_closed = closed.contains(&self.blocks[item].range.start);
            if !self.is_group(item) || is_closed {
                continue;
            }
            // `else if` goes on beside the first `if`.
            let mut now = Some(item);
            while let Some(block) = now.take() {
                let lists: Vec<_> = self
                    .lists_of(block)
                    .filter(|&list| self.is_line_list(list))
                    .collect();
                for (place, &list) in lists.iter().enumerate() {
                    if place > 0 {
                        if let Some(next) = self.goes_on(list) {
                            rows.push(Row {
                                what: What::ElseIf(next),
                                around: around.clone(),
                            });
                            now = Some(next);
                            break;
                        }
                        rows.push(Row {
                            what: What::Else(list),
                            around: around.clone(),
                        });
                    }
                    around.push(item);
                    if self.lists[list].items.is_empty() {
                        rows.push(Row {
                            what: What::Empty(list),
                            around: around.clone(),
                        });
                    }
                    self.add_rows(list, around, closed, rows);
                    around.pop();
                }
            }
            rows.push(Row {
                what: match self.blocks[item].kind {
                    Kind::Do => What::Until(item),
                    _ => What::End(item),
                },
                around: around.clone(),
            });
        }
    }

    /// The block that an `else` without brackets leads to.
    fn goes_on(&self, list: usize) -> Option<usize> {
        let list = &self.lists[list];
        let [only] = list.items[..] else { return None };
        let kind = self.blocks[only].kind;
        let is_same = list
            .owner
            .is_some_and(|owner| self.blocks[owner].kind == kind);
        (!list.is_braced && is_same && matches!(kind, Kind::If | Kind::Condition)).then_some(only)
    }

    /// Where a block goes that comes after a row.
    pub fn after(&self, row: What, closed: &HashSet<usize>) -> Option<(usize, usize)> {
        let behind = |block: usize| match self.blocks[block].home {
            Home::List(list, at) => Some((list, at + 1)),
            Home::Input(_) => None,
        };
        match row {
            What::Start => Some((0, 0)),
            What::Else(list) | What::Empty(list) => Some((list, 0)),
            What::End(block) | What::Until(block) => behind(block),
            What::Block(block) | What::ElseIf(block) => {
                let mut lists = self.lists_of(block);
                let first = lists.find(|&list| self.is_line_list(list));
                let is_closed = closed.contains(&self.blocks[block].range.start);
                match first {
                    Some(list) if !is_closed => Some((list, 0)),
                    _ => behind(block),
                }
            }
        }
    }
}
