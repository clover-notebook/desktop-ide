//! What screen readers say about the texts of the window. Without this they would only
//! know its buttons, fields and lists.

use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::{prelude::*, *};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

thread_local! {
    static IS_ON: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<HashMap<u64, usize>> = RefCell::default();
}

/// Each window calls this before it draws anything.
pub fn start_picture(window: &Window) {
    IS_ON.set(window.is_a11y_active());
    SEEN.with_borrow_mut(HashMap::clear);
}

/// Lets screen readers find a text. `words` can differ from what is drawn, such as when
/// a line is drawn in pieces. While nobody uses one, this costs nothing.
pub fn spoken(words: &SharedString, drawn: impl IntoElement) -> AnyElement {
    if !is_on() || words.trim().is_empty() {
        return drawn.into_any_element();
    }
    div()
        .id(name_of(words))
        .role(Role::Label)
        .aria_value(words.clone())
        .child(drawn)
        .into_any_element()
}

/// Says something that nothing else on the screen tells, such as which line of a list
/// is chosen while the keyboard stays in the field above it. It is said again whenever
/// the words change.
pub fn announced(id: &'static str, words: impl Into<SharedString>) -> Option<AnyElement> {
    is_on().then(|| {
        let region = LiveRegion::new(id, words);
        region
            .absolute()
            .size_0()
            .overflow_hidden()
            .into_any_element()
    })
}

/// Whether someone uses a screen reader.
pub fn is_on() -> bool {
    IS_ON.get()
}

/// A text keeps its name from one picture to the next, or a screen reader would take
/// it for a new one each time. The same text can be there more than once.
fn name_of(words: &str) -> ElementId {
    let mut hasher = DefaultHasher::new();
    words.hash(&mut hasher);
    let hash = hasher.finish();
    let before = SEEN.with_borrow_mut(|seen| {
        let count = seen.entry(hash).or_default();
        *count += 1;
        *count
    });
    ElementId::Name(format!("text {hash:x} {before}").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn names_stay_and_differ() {
        SEEN.with_borrow_mut(HashMap::clear);
        let first = [name_of("Run"), name_of("Stop"), name_of("Run")];
        assert_ne!(first[0], first[1]);
        assert_ne!(first[0], first[2]);
        SEEN.with_borrow_mut(HashMap::clear);
        // Something new before them changes nothing.
        let next = [
            name_of("New"),
            name_of("Run"),
            name_of("Stop"),
            name_of("Run"),
        ];
        assert_eq!(first, next[1..]);
    }
}
