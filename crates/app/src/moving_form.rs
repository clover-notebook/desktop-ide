//! The window that asks where code goes, and says what that means.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_language::refactor::moving::Changes;
use clover_templates::code::{self, Kind, Style, Wish};
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::CppStandard;
use clover_words::t;
use clover_workspace::text;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::code::moving::{Found, file};
use crate::code_form::{folder_of, short};
use crate::look::{c, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::Titled;
use crate::widgets::{Reachable, column, paragraph, row, text as words};

/// How many files the window proposes.
const PROPOSED: usize = 6;

/// What the window knows about the project.
pub struct Around {
    pub root: PathBuf,
    /// All with code.
    pub files: Vec<PathBuf>,
    pub open: HashMap<PathBuf, String>,
    /// How headers are written here.
    pub style: Style,
}

/// The answer of the window.
#[derive(Clone)]
pub struct Chosen {
    pub path: PathBuf,
    pub is_new: bool,
    pub changes: Changes,
    /// The texts from which this was thought out.
    pub before: HashMap<PathBuf, String>,
}

struct MovingForm {
    found: Rc<Found>,
    around: Around,
    to: Entity<InputState>,
    /// What the written path comes to. Nothing while it is empty.
    chosen: Option<Result<Chosen, String>>,
}

/// The file that someone wrote, which has to be in the project.
fn path_of(root: &Path, written: &str) -> Result<PathBuf, String> {
    let written = written.trim().replace('\\', "/");
    let path = folder_of(root, &written).map_err(|why| {
        why.replace(
            "a folder of this project, such as src",
            "a file of this project, such as src/tools.c",
        )
    })?;
    match language::of_source(&path).is_some() || language::is_header(&path) {
        true => Ok(path),
        false => Err(t("Write a source file or header, such as tools.c or tools.h.").into()),
    }
}

/// The files that fit what someone writes, those with a similar name first.
fn proposals<'a>(around: &'a Around, from: &Path, written: &str) -> Vec<(&'a Path, String)> {
    let wanted = written.trim().to_lowercase().replace('\\', "/");
    let stem = from.file_stem();
    let mut found: Vec<_> = around
        .files
        .iter()
        .filter(|path| *path != from)
        .map(|path| (path.as_path(), short(&around.root, path)))
        .filter(|(_, name)| name.to_lowercase().contains(&wanted))
        .collect();
    found.sort_by_key(|(path, name)| {
        let is_beside = path.parent() == from.parent();
        (path.file_stem() != stem, !is_beside, name.clone())
    });
    found.truncate(PROPOSED);
    found
}

impl Around {
    fn text(&self, path: &Path) -> Option<String> {
        let open = self.open.get(path).cloned();
        open.or_else(|| Some(text::decode(&std::fs::read(path).ok()?)?.source))
    }

    /// The header of a source file: the one with its name beside it, or the only one with
    /// it anywhere.
    fn header_of(&self, path: &Path) -> Option<&PathBuf> {
        let has_name =
            |file: &&PathBuf| language::is_header(file) && file.file_stem() == path.file_stem();
        let mut headers: Vec<_> = self.files.iter().filter(has_name).collect();
        if headers.len() > 1 {
            headers.retain(|header| header.parent() == path.parent());
        }
        headers.first().copied().filter(|_| headers.len() == 1)
    }

    fn new_text(&self, path: &Path, is_cpp: bool) -> String {
        if !language::is_header(path) {
            return String::new();
        }
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        code::header(&Wish {
            kind: Kind::Header,
            name: stem.into_owned(),
            language: if is_cpp { Language::Cpp } else { Language::C },
            namespace: String::new(),
            style: self.style,
            indent: String::new(),
            cpp_standard: CppStandard::default(),
        })
    }

    fn choose(&self, found: &Found, written: &str) -> Result<Chosen, String> {
        let path = path_of(&self.root, written)?;
        let is_new = !path.exists();
        let text = match is_new {
            true => self.new_text(&path, found.moving.from.is_cpp),
            false => self
                .text(&path)
                .ok_or_else(|| t!("{short} can't be read.", short = short(&self.root, &path)))?,
        };
        let mut to = file(&path, text);
        if is_new && to.is_header {
            to.is_cpp = found.moving.from.is_cpp;
        }
        let header = self.header_of(&path).filter(|_| !to.is_header);
        let header = header.and_then(|path| Some(file(path, self.text(path)?)));
        let changes = found.moving.plan(&to, header.as_ref(), &found.texts)?;
        let before = std::iter::once(to).chain(header);
        Ok(Chosen {
            before: before.map(|file| (file.path, file.text)).collect(),
            changes,
            is_new,
            path,
        })
    }
}

impl MovingForm {
    fn think(&mut self, cx: &mut Context<Self>) {
        let written = self.to.read(cx).value();
        self.chosen = match written.trim() {
            "" => None,
            written => Some(self.around.choose(&self.found, written)),
        };
        cx.notify();
    }

    /// What happens to which file.
    fn meaning(&self, chosen: &Chosen) -> String {
        let from = &self.found.moving.from;
        let name = |path: &Path| short(&self.around.root, path);
        let mut lines = Vec::new();
        if chosen.is_new {
            lines.push(t!("Makes {name}.", name = name(&chosen.path)));
        }
        let others = chosen.changes.keys();
        let others = others.filter(|path| **path != chosen.path && **path != from.path);
        let others: Vec<_> = others.map(|path| name(path)).collect();
        if !others.is_empty() {
            lines.push(t!("Also changes {names}.", names = others.join(", ")));
        }
        lines.push(t("Every file gets the #include lines that it needs.").into());
        lines.join(" ")
    }

    fn finish(&mut self) -> Option<Chosen> {
        self.chosen.as_ref()?.as_ref().ok().cloned()
    }
}

/// Some names as one sentence can have them.
fn list(names: &[&str]) -> String {
    const MOST: usize = 6;
    let mut shown = names[..names.len().min(MOST)].join(", ");
    if names.len() > MOST {
        shown += &t!(" and {count} more", count = names.len() - MOST);
    }
    shown
}

impl Render for MovingForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let (names, helpers) = self.found.moving.names();
        let written = self.to.read(cx).value();
        let from = &self.found.moving.from.path;
        let files = proposals(&self.around, from, &written).into_iter();
        let files = files.filter(|(_, name)| **name != *written.trim());
        let files = files.map(|(_, name)| {
            let to = self.to.clone();
            row()
                .id(SharedString::from(name.clone()))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(name.clone())
                .h(u(28.))
                .px(u(10.))
                .rounded(u(7.))
                .border_1()
                .border_color(c(look.line))
                .cursor_pointer()
                .hover(|file| file.bg(c(look.accent).opacity(0.1)))
                .child(words(name.clone(), 12.5, look.soft))
                .on_click(move |_, window, cx| {
                    to.update(cx, |to, cx| to.set_value(name.clone(), window, cx));
                })
        });
        let files: Vec<_> = files.collect();
        column()
            .gap(u(14.))
            .child(part(t("Moves"), paragraph(list(&names), 13., look.fg), cx))
            .when(!helpers.is_empty(), |form| {
                form.child(part(
                    t("Comes along, because nothing else uses it"),
                    paragraph(list(&helpers), 13., look.fg),
                    cx,
                ))
            })
            .child(part(t("To"), Input::new(&self.to).aria_label(t("To")), cx))
            .when(!files.is_empty(), |form| {
                form.child(row().flex_wrap().gap(u(6.)).children(files))
            })
            .child(match &self.chosen {
                None => paragraph(t("Choose a file, or write a new name."), 12.5, look.muted),
                Some(Ok(chosen)) => paragraph(self.meaning(chosen), 12.5, look.muted),
                Some(Err(why)) => paragraph(why.clone(), 12.5, look.bad),
            })
    }
}

pub fn open(
    found: Rc<Found>,
    around: Around,
    done: impl Fn(Chosen, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let to = cx.new(|cx| InputState::new(window, cx).placeholder("src/tools.c"));
    let field = to.clone();
    let form = cx.new(|cx| {
        cx.subscribe(&to, |form: &mut MovingForm, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                form.think(cx);
            }
        })
        .detach();
        MovingForm {
            found,
            around,
            to,
            chosen: None,
        }
    });
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let chosen = form.update(cx, |form, _| form.finish());
                let is_done = chosen.is_some();
                if let Some(chosen) = chosen {
                    let done = done.clone();
                    // The next question comes once this window is gone.
                    window.defer(cx, move |window, cx| done(chosen, window, cx));
                }
                is_done
            }
        };
        dialog
            .w(px(620. * zoom(cx)))
            .titled(t("Move to another file"))
            .child(form.clone())
            .footer(buttons(t("Move"), act.clone(), cx))
            .on_ok(move |_, window, cx| act(window, cx))
    });
    window.defer(cx, move |window, cx| {
        field.update(cx, |field, cx| field.focus(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn around(files: &[&str]) -> Around {
        let root = std::env::temp_dir().join("no project");
        Around {
            files: files.iter().map(|name| root.join(name)).collect(),
            open: HashMap::new(),
            style: Style::of(Language::C, &[], &[]),
            root,
        }
    }

    #[test]
    fn proposes_files_that_fit() {
        let around = around(&["a.c", "lib/boat.h", "src/boat.c", "src/main.c", "src/sea.c"]);
        let from = around.root.join("src/boat.c");
        let names = |written: &str| -> Vec<String> {
            let found = proposals(&around, &from, written).into_iter();
            found.map(|(_, name)| name).collect()
        };
        assert_eq!(names(""), ["lib/boat.h", "src/main.c", "src/sea.c", "a.c"]);
        assert_eq!(names("SEA"), ["src/sea.c"]);
    }

    #[test]
    fn finds_the_header_of_a_source() {
        let around = around(&["lib/a.h", "b.h", "x/b.h", "x/b.c", "y/b.c", "main.c"]);
        let header = |name: &str| {
            let found = around.header_of(&around.root.join(name))?;
            Some(short(&around.root, found))
        };
        assert_eq!(header("src/a.c").as_deref(), Some("lib/a.h"));
        assert_eq!(header("x/b.c").as_deref(), Some("x/b.h"));
        assert_eq!(header("y/b.c"), None);
        assert_eq!(header("main.c"), None);
    }

    #[test]
    fn only_takes_files_with_code() {
        let root = std::env::temp_dir();
        assert_eq!(
            path_of(&root, "src\\new.c"),
            Ok(root.join("src").join("new.c"))
        );
        assert!(
            path_of(&root, "notes.txt")
                .unwrap_err()
                .contains("source file")
        );
        assert!(
            path_of(&root, "../a.c")
                .unwrap_err()
                .contains("src/tools.c")
        );
    }
}
