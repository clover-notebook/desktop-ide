//! Which place of a snippet someone is filling in, while the text around it changes.

use std::ops::Range;

use crate::body::Expansion;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    stops: Vec<Vec<Range<usize>>>,
    at: usize,
    /// The whole snippet.
    area: Range<usize>,
}

impl Session {
    /// For a snippet that was just written at `start`.
    pub fn new(expansion: &Expansion, start: usize) -> Self {
        let moved = |range: &Range<usize>| range.start + start..range.end + start;
        let stops = expansion.stops.iter();
        Self {
            stops: stops
                .map(|places| places.iter().map(moved).collect())
                .collect(),
            at: 0,
            area: start..start + expansion.text.len(),
        }
    }

    /// The places to fill in now, all with the same text.
    pub fn here(&self) -> &[Range<usize>] {
        &self.stops[self.at]
    }

    /// The other places that wait.
    pub fn later(&self) -> impl Iterator<Item = &Range<usize>> {
        self.stops[self.at + 1..].iter().flatten()
    }

    /// At the last place, nothing is left to do.
    pub fn is_done(&self) -> bool {
        self.at + 1 == self.stops.len()
    }

    /// Goes to the next place or back to the one before. Places that are gone because
    /// someone removed the text around them are left out.
    pub fn go(&mut self, forward: bool) -> bool {
        let mut at = self.at;
        loop {
            let next = if forward {
                Some(at + 1).filter(|next| *next < self.stops.len())
            } else {
                at.checked_sub(1)
            };
            let Some(next) = next else {
                return false;
            };
            at = next;
            if !self.stops[at].is_empty() {
                self.at = at;
                return true;
            }
        }
    }

    pub fn contains(&self, cursor: usize) -> bool {
        (self.area.start..=self.area.end).contains(&cursor)
    }

    /// The text in `edit` was replaced by one that is `length` long.
    pub fn follow(&mut self, edit: &Range<usize>, length: usize) {
        let now = self.at;
        for (index, places) in self.stops.iter_mut().enumerate() {
            places.retain_mut(|place| follow(place, edit, length, index, now));
        }
        let touches = edit.start <= self.area.end && edit.end >= self.area.start;
        if touches {
            let end = self.area.end.max(edit.end) - (edit.end - edit.start) + length;
            self.area = self.area.start.min(edit.start)..end;
        } else if edit.end < self.area.start {
            let by = |at: usize| at - (edit.end - edit.start) + length;
            self.area = by(self.area.start)..by(self.area.end);
        }
    }
}

/// Moves one place. Text at its edges belongs to it only while someone fills it in.
fn follow(
    place: &mut Range<usize>,
    edit: &Range<usize>,
    length: usize,
    index: usize,
    now: usize,
) -> bool {
    let after = |at: usize| at - (edit.end - edit.start) + length;
    let holds = edit.start >= place.start && edit.end <= place.end;
    let is_at_edge = edit.start == place.end || edit.end == place.start;
    if holds && (index == now || !is_at_edge || edit.len() == place.len() && !edit.is_empty()) {
        place.end = after(place.end);
    } else if edit.start >= place.end && (index < now || edit.start > place.end) {
        // It is before the edit.
    } else if edit.end <= place.start {
        *place = after(place.start)..after(place.end);
    } else if edit.start < place.end {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Context, expand};

    /// Writes `new` at all places of now, like an editor with several cursors.
    fn fill(session: &mut Session, text: &mut String, new: &str) {
        let count = session.here().len();
        for index in 0..count {
            let place = session.here()[index].clone();
            text.replace_range(place.clone(), new);
            session.follow(&place, new.len());
        }
    }

    fn start(body: &str) -> (Session, String) {
        let expansion = expand(body, &Context::default());
        (
            Session::new(&expansion, 2),
            "> ".to_owned() + &expansion.text,
        )
    }

    #[test]
    fn follows_what_is_filled_in() {
        let (mut session, mut text) = start("for (${1:i} = 0; $1 < ${2:n}; $1++) $0;");
        fill(&mut session, &mut text, "row");
        assert_eq!(text, "> for (row = 0; row < n; row++) ;");
        assert!(
            session
                .here()
                .iter()
                .all(|place| &text[place.clone()] == "row")
        );
        assert!(session.go(true));
        assert_eq!(&text[session.here()[0].clone()], "n");
        fill(&mut session, &mut text, "count");
        assert!(session.go(false));
        assert!(
            session
                .here()
                .iter()
                .all(|place| &text[place.clone()] == "row")
        );
        assert!(!session.go(false));
        assert!(session.go(true) && session.go(true));
        assert!(session.is_done());
        assert_eq!(session.here(), [text.len() - 1..text.len() - 1]);
        assert!(!session.go(true));
    }

    #[test]
    fn grows_while_someone_types() {
        let (mut session, mut text) = start("f(${1:a}$2)");
        fill(&mut session, &mut text, "");
        for letter in ["b", "c"] {
            let end = session.here()[0].end;
            text.insert_str(end, letter);
            session.follow(&(end..end), 1);
        }
        assert_eq!(text, "> f(bc)");
        assert_eq!(session.here(), [4..6]);
        // The empty place after it stays after it.
        assert!(session.go(true));
        assert_eq!(session.here(), [6..6]);
        // What is typed there doesn't belong to the first place.
        session.follow(&(6..6), 1);
        assert_eq!(session.here(), [6..7]);
        assert!(session.go(false));
        assert_eq!(session.here(), [4..6]);
    }

    #[test]
    fn leaves_out_places_that_are_gone() {
        let (mut session, mut text) = start("f(${1:a, ${2:b}}, ${3:c})");
        fill(&mut session, &mut text, "x");
        assert_eq!(text, "> f(x, c)");
        assert!(session.go(true));
        assert_eq!(&text[session.here()[0].clone()], "c");
    }

    #[test]
    fn follows_edits_elsewhere() {
        let (mut session, _) = start("f(${1:a})");
        assert_eq!(session.here(), [4..5]);
        session.follow(&(0..1), 3);
        assert_eq!(session.here(), [6..7]);
        assert!(session.contains(4) && session.contains(8));
        assert!(!session.contains(3) && !session.contains(9));
        session.follow(&(20..21), 0);
        assert_eq!(session.here(), [6..7]);
    }
}
