//! Where the lines between commits go when they are drawn below each other.

use crate::log::Commit;

/// A line through half of a row, from one column to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub from: usize,
    pub to: usize,
    pub color: usize,
}

/// How one commit is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub column: usize,
    /// A number for each line of commits. The window chooses the colors.
    pub color: usize,
    /// From the row above to the middle, where the commit is.
    pub upper: Vec<Line>,
    /// From the middle to the row below.
    pub lower: Vec<Line>,
}

/// A line that goes down until the commit with this id comes.
#[derive(Clone)]
struct Lane {
    until: String,
    color: usize,
}

/// Takes the commits one after the other, each before its parents. A line keeps
/// its column until it ends, so that eyes can follow it.
#[derive(Clone, Default)]
pub struct Graph {
    lanes: Vec<Option<Lane>>,
    colors: usize,
}

impl Graph {
    pub fn add(&mut self, commit: &Commit) -> Row {
        let is_here = |lane: &Option<Lane>| lane.as_ref().is_some_and(|it| it.until == commit.id);
        let known = self.lanes.iter().position(is_here);
        let column = known.unwrap_or_else(|| self.free());
        let color = match self.lanes.get(column) {
            Some(Some(lane)) => lane.color,
            _ => self.new_color(),
        };
        let lines = |lanes: &[Option<Lane>], to: &dyn Fn(usize, &Lane) -> usize| -> Vec<Line> {
            let lanes = lanes.iter().enumerate();
            lanes
                .filter_map(|(from, lane)| {
                    let lane = lane.as_ref()?;
                    Some(Line {
                        from,
                        to: to(from, lane),
                        color: lane.color,
                    })
                })
                .collect()
        };
        let upper = lines(&self.lanes, &|from, lane| {
            if lane.until == commit.id {
                column
            } else {
                from
            }
        });
        for lane in &mut self.lanes {
            if is_here(lane) {
                *lane = None;
            }
        }
        // What goes on beside this commit.
        let mut lower = lines(&self.lanes, &|from, _| from);
        for (index, parent) in commit.parents.iter().enumerate() {
            let is_parent = |lane: &Option<Lane>| {
                let lane = lane.as_ref();
                lane.is_some_and(|lane| lane.until == *parent)
            };
            // The first one goes on in this column, also when another line leads to
            // the same commit. They meet there.
            let known = self.lanes.iter().position(is_parent);
            let (to, color) = match known.filter(|_| index > 0) {
                Some(to) => (to, self.color_of(to)),
                None if index == 0 => (column, color),
                None => (self.free(), self.new_color()),
            };
            if to >= self.lanes.len() {
                self.lanes.resize(to + 1, None);
            }
            self.lanes[to] = Some(Lane {
                until: parent.clone(),
                color,
            });
            lower.push(Line {
                from: column,
                to,
                color,
            });
        }
        while self.lanes.last().is_some_and(Option::is_none) {
            self.lanes.pop();
        }
        Row {
            column,
            color,
            upper,
            lower,
        }
    }

    fn free(&self) -> usize {
        let free = self.lanes.iter().position(Option::is_none);
        free.unwrap_or(self.lanes.len())
    }

    fn color_of(&self, column: usize) -> usize {
        self.lanes[column].as_ref().map_or(0, |lane| lane.color)
    }

    fn new_color(&mut self) -> usize {
        self.colors += 1;
        self.colors - 1
    }
}

impl Row {
    /// How many columns this row needs.
    pub fn width(&self) -> usize {
        let lines = self.upper.iter().chain(&self.lower);
        let last = lines.map(|line| line.from.max(line.to)).max().unwrap_or(0);
        last.max(self.column) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(commits: &[(&str, &[&str])]) -> Vec<Row> {
        let mut graph = Graph::default();
        commits
            .iter()
            .map(|(id, parents)| {
                graph.add(&Commit {
                    id: (*id).into(),
                    parents: parents.iter().map(|&parent| parent.into()).collect(),
                    author: String::new(),
                    when: 0,
                    names: Vec::new(),
                    subject: String::new(),
                })
            })
            .collect()
    }

    fn line(from: usize, to: usize, color: usize) -> Line {
        Line { from, to, color }
    }

    #[test]
    fn one_line_stays_in_one_column() {
        let rows = rows(&[("b", &["a"]), ("a", &[])]);
        assert_eq!(
            (&rows[0].upper[..], &rows[0].lower[..]),
            (&[][..], &[line(0, 0, 0)][..])
        );
        assert_eq!(
            (&rows[1].upper[..], &rows[1].lower[..]),
            (&[line(0, 0, 0)][..], &[][..])
        );
    }

    #[test]
    fn a_merge_leaves_and_comes_back() {
        let rows = rows(&[
            ("merge", &["main", "side"]),
            ("side", &["start"]),
            ("main", &["start"]),
            ("start", &[]),
        ]);
        assert_eq!(rows[0].lower, [line(0, 0, 0), line(0, 1, 1)]);
        assert_eq!((rows[1].column, rows[1].color), (1, 1));
        assert_eq!(rows[1].upper, [line(0, 0, 0), line(1, 1, 1)]);
        assert_eq!(rows[2].lower, [line(1, 1, 1), line(0, 0, 0)]);
        assert_eq!(rows[3].upper, [line(0, 0, 0), line(1, 0, 1)]);
        assert_eq!(rows[0].width(), 2);
    }

    #[test]
    fn branches_without_a_merge_start_in_new_columns() {
        let rows = rows(&[
            ("one", &["start"]),
            ("two", &["start"]),
            ("start", &["older"]),
            ("other", &["older"]),
            ("older", &[]),
        ]);
        assert_eq!((rows[1].column, rows[1].color), (1, 1));
        assert_eq!(rows[1].lower, [line(0, 0, 0), line(1, 1, 1)]);
        assert_eq!(rows[2].upper, [line(0, 0, 0), line(1, 0, 1)]);
        // The second column is free again and gets another color.
        assert_eq!((rows[3].column, rows[3].color), (1, 2));
        assert_eq!(rows[4].upper, [line(0, 0, 0), line(1, 0, 2)]);
    }
}
