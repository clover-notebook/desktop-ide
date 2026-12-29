//! Asks where a new file should go, and writes it.

use std::path::Path;

use clover_words::t;
use clover_workspace::save;
use gpui_kit::*;

use crate::ask::{failed, no_file_window};

/// A title as a name that every system takes, without an extension.
pub fn file_name(title: &str, otherwise: &str) -> String {
    let fits = |letter: char| letter.is_alphanumeric() || " _-.".contains(letter);
    let name: String = title
        .chars()
        .map(|letter| if fits(letter) { letter } else { ' ' })
        .take(80)
        .collect();
    let words: Vec<_> = name.split_whitespace().collect();
    match words.join(" ").trim_matches(['.', ' ']) {
        "" => otherwise.to_owned(),
        name => name.to_owned(),
    }
}

/// Asks for a place and saves what `make` returns for it. The first name comes from a
/// title, which can have any letters.
pub fn save_file<T: 'static>(
    title: &str,
    otherwise: &str,
    extension: &str,
    folder: &Path,
    make: impl FnOnce(&Path) -> Result<Vec<u8>, String> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let name = file_name(title, otherwise);
    let answer = cx.prompt_for_new_path(folder, Some(&format!("{name}.{extension}")));
    cx.spawn_in(window, async move |this, cx| {
        let path = match answer.await {
            Ok(Ok(Some(path))) => path,
            Ok(Err(error)) => {
                let _ = this.update_in(cx, |_, window, cx| no_file_window(&error, window, cx));
                return;
            }
            _ => return,
        };
        let work = cx.background_executor().spawn(async move {
            let bytes = make(&path)?;
            save::write(&path, &bytes).map_err(|error| t!("It wasn't saved: {error}.", error))
        });
        if let Err(problem) = work.await {
            let _ = this.update_in(cx, |_, window, cx| failed(problem, window, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::file_name;

    #[test]
    fn names_fit_every_system() {
        assert_eq!(file_name("a/b: \"c\"?", "x"), "a b c");
        assert_eq!(file_name("../é v1.2.", "x"), "é v1.2");
        assert_eq!(file_name(" ... ", "x"), "x");
    }
}
