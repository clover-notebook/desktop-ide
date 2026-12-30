//! The window for a new class, or a header and its source file.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use clover_templates::code::{self, Folders, Kind, Style, Wish};
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::CppStandard;
use clover_words::{all_of, t};
use clover_workspace::names;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::build_tool::BuildTool;
use crate::look::{c, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::Titled;
use crate::widgets::{Reachable, column, paragraph, row, text};

/// A program or library that a CMake file, a Makefile or a `meson.build` makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    pub tool: BuildTool,
    /// The file that makes it.
    pub file: PathBuf,
    /// As far as they are written out.
    pub files: Vec<PathBuf>,
}

/// What the window knows about the project.
pub struct Around {
    pub root: PathBuf,
    pub folders: Folders,
    pub files: Vec<PathBuf>,
    /// The texts of some headers, which show how this project writes them.
    pub headers: Vec<String>,
    pub targets: Vec<Target>,
    pub language: Language,
    pub indent: String,
    pub cpp_standard: CppStandard,
    pub include_folders: Vec<PathBuf>,
}

/// The answer of the window.
pub struct Made {
    /// The header is first.
    pub files: Vec<(PathBuf, String)>,
    pub target: Option<Target>,
}

struct CodeForm {
    around: Around,
    kind: Kind,
    language: Language,
    name: Entity<InputState>,
    namespace: Entity<InputState>,
    source: Entity<InputState>,
    header: Entity<InputState>,
    /// `None` until someone chose, so that it follows the folder.
    target: Option<Option<usize>>,
    problem: Option<String>,
}

fn words(kind: Kind) -> &'static str {
    match kind {
        Kind::Pair => t("Header and source"),
        Kind::Class => t("Class"),
        Kind::Header => t("Header"),
        Kind::Source => t("Source file"),
    }
}

/// How the window shows a folder of the project.
pub fn short(root: &Path, folder: &Path) -> String {
    clover_project::within(root, folder).unwrap_or_default()
}

/// The folder that someone wrote, which has to be in the project.
pub fn folder_of(root: &Path, written: &str) -> Result<PathBuf, String> {
    let written = written.trim().replace('\\', "/");
    let mut folder = root.to_owned();
    let parts = Path::new(written.trim_end_matches('/')).components();
    for part in parts {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => {
                if let Some(problem) = names::problem(&name.to_string_lossy()) {
                    return Err(problem.into());
                }
                folder.push(name);
            }
            _ => return Err(t("Write a folder of this project, such as src.").into()),
        }
    }
    Ok(folder)
}

/// What a new file in this folder most likely belongs to. Nothing if several could be
/// meant.
pub fn likely(targets: &[Target], folder: &Path, language: Language) -> Option<usize> {
    let having = |is_wanted: &dyn Fn(&Path) -> bool| -> Vec<usize> {
        let targets = targets.iter().enumerate();
        targets
            .filter(|(_, target)| target.files.iter().any(|file| is_wanted(file)))
            .map(|(index, _)| index)
            .collect()
    };
    let is_there = |file: &Path| file.parent() == Some(folder);
    let there = having(&is_there);
    if there.len() < 2 {
        return there.first().copied().or((targets.len() == 1).then_some(0));
    }
    // A program in C beside one in C++.
    let alike = having(&|file| is_there(file) && language::of_source(file) == Some(language));
    match alike.as_slice() {
        [index] => Some(*index),
        _ => None,
    }
}

/// One of several choices beside each other.
pub fn option(words: impl Into<SharedString>, is_on: bool, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let words = words.into();
    row()
        .id(words.clone())
        .role(Role::RadioButton)
        .reachable(cx)
        .aria_label(words.clone())
        .aria_selected(is_on)
        .justify_center()
        .h(u(32.))
        .px(u(13.))
        .rounded(u(7.))
        .border_1()
        .border_color(c(if is_on { look.accent } else { look.line }))
        .when(is_on, |option| option.bg(c(look.accent).opacity(0.1)))
        .child(text(words, 13., if is_on { look.fg } else { look.soft }))
}

impl CodeForm {
    fn wish(&self, cx: &App) -> Wish {
        let around = &self.around;
        let paths: Vec<_> = around
            .files
            .iter()
            .map(|path| short(&around.root, path))
            .collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let is_cpp = self.language == Language::Cpp;
        let namespace = self.namespace.read(cx).value();
        Wish {
            kind: self.kind,
            name: self.name.read(cx).value().trim().to_owned(),
            language: self.language,
            namespace: match is_cpp {
                true => namespace.trim().to_owned(),
                false => String::new(),
            },
            style: Style::of(self.language, &paths, &around.headers),
            indent: around.indent.clone(),
            cpp_standard: around.cpp_standard,
        }
    }

    fn folders(&self, cx: &App) -> Result<Folders, String> {
        let root = &self.around.root;
        let written = |field: &Entity<InputState>| folder_of(root, &field.read(cx).value());
        let (source, header) = match self.kind {
            Kind::Source => (written(&self.source)?, root.clone()),
            Kind::Header => (root.clone(), written(&self.header)?),
            Kind::Pair | Kind::Class => (written(&self.source)?, written(&self.header)?),
        };
        Ok(Folders { source, header })
    }

    fn target(&self, cx: &App) -> Option<usize> {
        self.target.unwrap_or_else(|| {
            let folder = folder_of(&self.around.root, &self.source.read(cx).value()).ok()?;
            likely(&self.around.targets, &folder, self.language)
        })
    }

    fn made(&self, cx: &App) -> Result<Made, String> {
        let wish = self.wish(cx);
        if let Some(problem) = code::problem(&wish) {
            return Err(problem);
        }
        let folders = self.folders(cx)?;
        let files = code::files(&wish, &folders, &self.around.include_folders);
        if let Some((path, _)) = files.iter().find(|(path, _)| path.exists()) {
            let name = short(&self.around.root, path);
            return Err(t!(
                "There is already a file {name}. Choose another name.",
                name
            ));
        }
        let target = self.target(cx).filter(|_| self.kind.has_source());
        Ok(Made {
            files,
            target: target.map(|index| self.around.targets[index].clone()),
        })
    }

    fn kinds(&self, cx: &mut Context<Self>) -> Div {
        let options = Kind::ALL.map(|kind| {
            option(words(kind), self.kind == kind, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.kind = kind;
                    this.problem = None;
                    if kind == Kind::Class {
                        this.language = Language::Cpp;
                    }
                    cx.notify();
                },
            ))
        });
        row().flex_wrap().gap(u(6.)).children(options)
    }

    fn languages(&self, cx: &mut Context<Self>) -> Div {
        let options = [(Language::C, "C"), (Language::Cpp, "C++")].map(|(language, words)| {
            option(words, self.language == language, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.language = language;
                    this.problem = None;
                    if language == Language::C && this.kind == Kind::Class {
                        this.kind = Kind::Pair;
                    }
                    cx.notify();
                },
            ))
        });
        row().gap(u(6.)).children(options)
    }

    fn targets(&self, cx: &mut Context<Self>) -> Div {
        let chosen = self.target(cx);
        let names = self.around.targets.iter().map(|target| target.name.clone());
        let mut options = Vec::new();
        for (index, name) in names.enumerate() {
            let option = option(name, chosen == Some(index), cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.target = Some(Some(index));
                    cx.notify();
                },
            ));
            options.push(option);
        }
        let none = option(t("Nothing yet"), chosen.is_none(), cx).on_click(cx.listener(
            |this, _, _, cx| {
                this.target = Some(None);
                cx.notify();
            },
        ));
        options.push(none);
        row().flex_wrap().gap(u(6.)).children(options)
    }

    /// Which files there will be.
    fn meaning(&self, cx: &App) -> String {
        let wish = self.wish(cx);
        let Ok(folders) = self.folders(cx) else {
            return String::new();
        };
        if wish.name.is_empty() {
            return t("The files look like the others in this project.").into();
        }
        if let Some(problem) = code::problem(&wish) {
            return problem;
        }
        let files = code::files(&wish, &folders, &[]);
        let names: Vec<_> = files
            .iter()
            .map(|(path, _)| short(&self.around.root, path))
            .collect();
        t!("Makes {names}.", names = all_of(&names))
    }
}

impl Render for CodeForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let is_cpp = self.language == Language::Cpp;
        let (has_header, has_source) = (self.kind.has_header(), self.kind.has_source());
        let has_targets = has_source && !self.around.targets.is_empty();
        let field = |words, field: &Entity<InputState>, cx: &App| {
            part(words, Input::new(field).aria_label(words), cx)
                .flex_1()
                .min_w_0()
        };
        column()
            .gap(u(16.))
            .child(
                row()
                    .items_end()
                    .justify_between()
                    .gap(u(12.))
                    .child(part(t("New"), self.kinds(cx), cx))
                    .child(part(t("Language"), self.languages(cx), cx).flex_none()),
            )
            .child(
                row()
                    .gap(u(12.))
                    .child(field(t("Name"), &self.name, cx))
                    .when(is_cpp && self.kind != Kind::Source, |line| {
                        line.child(field(t("Namespace"), &self.namespace, cx))
                    }),
            )
            .child(
                row()
                    .gap(u(12.))
                    .when(has_header, |line| {
                        line.child(field(t("Folder of the header"), &self.header, cx))
                    })
                    .when(has_source, |line| {
                        line.child(field(t("Folder of the source file"), &self.source, cx))
                    }),
            )
            .when(has_targets, |form| {
                let tool = self.around.targets[0].tool.name();
                let title = t!("{tool} builds it into", tool);
                form.child(part(title, self.targets(cx), cx))
            })
            .child(match &self.problem {
                Some(problem) => paragraph(problem.clone(), 12.5, look.bad),
                None => paragraph(self.meaning(cx), 12.5, look.muted),
            })
    }
}

pub fn open(
    around: Around,
    done: impl Fn(Made, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let done = Rc::new(done);
    let mut field = |example: &'static str, value: String| {
        cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(example)
                .default_value(value)
        })
    };
    let name = field(t("Name"), String::new());
    let namespace = field(t("None"), String::new());
    let main = t("The folder of the project");
    let source = field(main, short(&around.root, &around.folders.source));
    let header = field(main, short(&around.root, &around.folders.header));
    let first = name.clone();
    let form = cx.new(|cx| {
        for field in [&name, &namespace, &source, &header] {
            cx.subscribe(field, |form: &mut CodeForm, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    form.problem = None;
                    cx.notify();
                }
            })
            .detach();
        }
        CodeForm {
            kind: match around.language {
                Language::Cpp => Kind::Class,
                Language::C => Kind::Pair,
            },
            language: around.language,
            around,
            name,
            namespace,
            source,
            header,
            target: None,
            problem: None,
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let made = form.read(cx).made(cx);
                match made {
                    Ok(made) => {
                        let done = done.clone();
                        window.defer(cx, move |window, cx| done(made, window, cx));
                        true
                    }
                    Err(problem) => {
                        form.update(cx, |form, cx| {
                            form.problem = Some(problem);
                            cx.notify();
                        });
                        false
                    }
                }
            }
        };
        let enter = act.clone();
        dialog
            .w(px(640. * zoom(cx)))
            .titled(t("New class or header"))
            .child(form.clone())
            .footer(buttons(t("Create"), act, cx))
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

/// The language of most of the code, if nobody is in a file that tells more.
pub fn usual_language(files: &[PathBuf]) -> Language {
    let count = |wanted| {
        let languages = files.iter().filter_map(|path| language::of_source(path));
        languages.filter(|language| *language == wanted).count()
    };
    match count(Language::Cpp) > count(Language::C) {
        true => Language::Cpp,
        false => Language::C,
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn stays_in_the_project() {
        let root = std::env::temp_dir().join("project");
        assert_eq!(folder_of(&root, ""), Ok(root.clone()));
        assert_eq!(folder_of(&root, " ./ "), Ok(root.clone()));
        assert_eq!(
            folder_of(&root, "src\\été/"),
            Ok(root.join("src").join("été"))
        );
        for wrong in ["..", "src/../..", "/etc", "a/con"] {
            assert!(folder_of(&root, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_proposes_a_clear_target() {
        let target = |name: &str, files: &[&str]| Target {
            name: name.into(),
            tool: BuildTool::CMake,
            file: "CMakeLists.txt".into(),
            files: files.iter().map(PathBuf::from).collect(),
        };
        let likely = |targets: &[Target], folder: &str| {
            super::likely(targets, Path::new(folder), Language::Cpp)
        };
        let app = target("app", &["src/main.cpp"]);
        let targets = [app.clone(), target("tests", &["tests/a.cpp"])];
        assert_eq!(likely(&targets, "tests"), Some(1));
        assert_eq!(likely(&targets, "new"), None);
        let both = [app.clone(), target("tests", &["src/a.cpp", "tests/a.cpp"])];
        assert_eq!(likely(&both, "src"), None);
        let mixed = [target("tool", &["src/tool.c"]), app.clone()];
        assert_eq!(likely(&mixed, "src"), Some(1));
        assert_eq!(likely(&[app], "new"), Some(0));
        assert_eq!(likely(&[], "new"), None);
    }
}
