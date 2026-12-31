//! The window for a new test.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_project::includes;
use clover_tests::find::Found;
use clover_tests::place;
use clover_tests::write::{self, Fresh, Wish};
use clover_tests::{Framework, Test};
use clover_words::{all_of, t};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::code_form::{Target, folder_of, option, short};
use crate::look::{look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::Titled;
use crate::widgets::{column, paragraph, row};

/// More files than this only fill the window.
const MOST_FILES: usize = 6;

pub struct TestFile {
    pub path: PathBuf,
    pub found: Found,
    /// The lines with which it reaches its framework.
    pub start: Option<String>,
}

/// What the window knows about the project.
pub struct Around {
    pub root: PathBuf,
    /// The code in front.
    pub here: Option<PathBuf>,
    /// The same, unless it has tests itself.
    pub tested: Option<PathBuf>,
    pub header: Option<PathBuf>,
    pub function: Option<String>,
    pub is_cpp: bool,
    /// Of C++ source files, such as `cpp`.
    pub endings: &'static str,
    pub tests: Vec<TestFile>,
    /// What the project builds from tests, and whether it already has a `main`.
    pub targets: Vec<(bool, Target)>,
    pub include_folders: Vec<PathBuf>,
    /// Our header for tests without a framework, if the project has it.
    pub check: Option<PathBuf>,
    pub indent: String,
}

/// `Wish`, for later.
#[derive(Clone, Debug)]
pub struct Words {
    pub framework: Framework,
    pub name: String,
    pub suite: String,
    pub indent: String,
}

impl Words {
    pub fn as_wish(&self) -> Wish<'_> {
        Wish {
            framework: self.framework,
            name: &self.name,
            suite: &self.suite,
            indent: &self.indent,
        }
    }
}

/// The answer of the window.
pub enum Made {
    /// One more test in a file.
    Added { file: PathBuf, wish: Words },
    File {
        /// The one with the test is first.
        files: Vec<(PathBuf, String)>,
        line: u32,
        column: u32,
        target: Option<Target>,
    },
}

struct TestForm {
    around: Around,
    /// The files to choose from, by their number in `around.tests`.
    choices: Vec<usize>,
    /// One of them, or a new file.
    chosen: Option<usize>,
    is_cpp: bool,
    framework: Framework,
    name: Entity<InputState>,
    suite: Entity<InputState>,
    file: Entity<InputState>,
    problem: Option<String>,
}

fn is_cpp(path: &Path) -> bool {
    !path.extension().is_some_and(|ending| ending == "c")
}

/// The frameworks for a new file. Boost has to be on the computer, so it is only there
/// for those who use it.
fn frameworks(around: &Around, is_cpp: bool) -> Vec<Framework> {
    let uses_boost = around
        .tests
        .iter()
        .any(|test| test.found.framework == Framework::Boost);
    let mut frameworks = match is_cpp {
        true => vec![Framework::GoogleTest, Framework::Catch2, Framework::Doctest],
        false => vec![Framework::Unity],
    };
    if is_cpp && uses_boost {
        frameworks.push(Framework::Boost);
    }
    frameworks.push(Framework::Plain);
    frameworks
}

/// The one that most tests use, or none.
fn usual_framework(around: &Around, is_cpp: bool) -> Framework {
    let count = |framework: &Framework| {
        let tests = around.tests.iter().filter(|test| {
            test.found.framework == *framework && self::is_cpp(&test.path) == is_cpp
        });
        tests.count()
    };
    let frameworks = frameworks(around, is_cpp);
    let most = frameworks.iter().rev().max_by_key(|it| count(it));
    match most {
        Some(most) if count(most) > 0 => *most,
        _ => Framework::Plain,
    }
}

/// The files that can get one more test, the likely one first.
fn choices(around: &Around) -> (Vec<usize>, Option<usize>) {
    let can_have_more = |test: &&(usize, &TestFile)| test.1.found.framework != Framework::Plain;
    let all: Vec<_> = around.tests.iter().enumerate().collect();
    let all: Vec<_> = all.iter().filter(can_have_more).copied().collect();
    let paths: Vec<&Path> = all.iter().map(|(_, test)| test.path.as_path()).collect();
    let likely = match (&around.here, &around.tested) {
        (_, Some(tested)) => place::of_tested(tested, &paths),
        (Some(here), None) => paths.iter().find(|path| *path == here).copied(),
        (None, None) => None,
    };
    let likely = all
        .iter()
        .find(|(_, test)| Some(test.path.as_path()) == likely)
        .map(|(index, _)| *index);
    let others = all.iter().map(|(index, _)| *index);
    let others = others.filter(|index| Some(*index) != likely);
    let choices = likely.into_iter().chain(others).take(MOST_FILES).collect();
    (choices, likely)
}

/// How the window names a framework.
fn title(framework: Framework) -> &'static str {
    match framework {
        Framework::Plain => t("Without a library"),
        framework => framework.name(),
    }
}

impl TestForm {
    /// The tests that are already where the new one goes.
    fn others(&self) -> &[Test] {
        self.chosen
            .map_or(&[], |index| &self.around.tests[index].found.tests)
    }

    fn proposed_file(&self) -> String {
        let of_kind = |test: &&TestFile| is_cpp(&test.path) == self.is_cpp;
        let others = self.around.tests.iter().filter(of_kind);
        let others: Vec<&Path> = others.map(|test| test.path.as_path()).collect();
        let tested = self.around.tested.as_deref();
        let ending = if self.is_cpp {
            self.around.endings
        } else {
            "c"
        };
        short(
            &self.around.root,
            &place::new_file(&self.around.root, tested, &others, ending),
        )
    }

    fn propose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.proposed_file();
        self.file
            .update(cx, |field, cx| field.set_value(path, window, cx));
    }

    fn propose_suite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stem = |path: &PathBuf| path.file_stem().map(|it| it.to_string_lossy().into_owned());
        let suite = match write::last_suite(self.others()) {
            Some(suite) => suite.to_owned(),
            None => {
                let stem = self.around.tested.as_ref().and_then(stem);
                write::suite_of(stem.as_deref().unwrap_or("program"))
            }
        };
        self.suite
            .update(cx, |field, cx| field.set_value(suite, window, cx));
    }

    fn choose(&mut self, chosen: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = chosen;
        self.problem = None;
        if let Some(index) = chosen {
            self.framework = self.around.tests[index].found.framework;
        } else {
            self.framework = usual_framework(&self.around, self.is_cpp);
        }
        self.propose_suite(window, cx);
        cx.notify();
    }

    fn words(&self, cx: &App) -> Words {
        Words {
            framework: self.framework,
            name: self.name.read(cx).value().trim().to_owned(),
            suite: self.suite.read(cx).value().trim().to_owned(),
            indent: self.around.indent.clone(),
        }
    }

    /// What the project builds the new file into: whatever has tests of this kind.
    fn target(&self) -> Option<&(bool, Target)> {
        // Each file of these is a program.
        if matches!(self.framework, Framework::Unity | Framework::Plain) {
            return None;
        }
        self.around.targets.iter().find(|(has_main, target)| {
            let mut tests = self.around.tests.iter();
            *has_main
                && tests.any(|test| {
                    test.found.framework == self.framework && target.files.contains(&test.path)
                })
        })
    }

    fn made(&self, cx: &App) -> Result<Made, String> {
        let words = self.words(cx);
        if let Some(problem) = write::problem(&words.as_wish(), self.others()) {
            return Err(problem);
        }
        if let Some(index) = self.chosen {
            let file = self.around.tests[index].path.clone();
            return Ok(Made::Added { file, wish: words });
        }
        let root = &self.around.root;
        let path = folder_of(root, &self.file.read(cx).value())?;
        let ending = path.extension().and_then(|it| it.to_str()).unwrap_or("");
        let is_fine = match self.is_cpp {
            true => ["cpp", "cc", "cxx"].contains(&ending),
            false => ending == "c",
        };
        if !is_fine {
            let example = if self.is_cpp { "cpp" } else { "c" };
            return Err(t!(
                "Write a file such as tests/test_list.{example}.",
                example
            ));
        }
        if path.exists() {
            let name = short(root, &path);
            return Err(t!(
                "There is already a file {name}. Choose another name.",
                name
            ));
        }
        let folder = path.parent().unwrap_or(root);
        let target = self.target().map(|(_, target)| target.clone());
        // These tools don't look in the folder of the project by itself, as the app does.
        let mut include_folders = self.around.include_folders.clone();
        include_folders.retain(|include| target.is_none() || include != root);
        let name_of = |header: &Path| includes::name_from(folder, header, &include_folders);
        // C can't include what only C++ has.
        let header = self.around.header.as_ref();
        let header =
            header.filter(|header| self.is_cpp || header.extension().is_some_and(|it| it == "h"));
        let tested = header.and_then(|header| name_of(header));
        let mut files = Vec::new();
        let start = if self.framework == Framework::Plain {
            let check = self.around.check.clone().unwrap_or_else(|| {
                let check = folder.join("check.h");
                files.push((check.clone(), clover_templates::CHECK.to_owned()));
                check
            });
            if !files.is_empty() && check.exists() {
                return Err(t(
                    "There is another check.h in this folder. Choose a folder without one.",
                )
                .into());
            }
            name_of(&check).map(|name| format!("#include \"{name}\""))
        } else {
            let mut tests = self.around.tests.iter();
            // The way from another folder to the header can be different.
            let like = tests.find(|test| {
                let is_beside = test.path.parent() == path.parent();
                let start = test.start.as_deref();
                test.found.framework == self.framework
                    && is_cpp(&test.path) == self.is_cpp
                    && (is_beside || start.is_some_and(|start| !start.contains("\"../")))
            });
            like.and_then(|test| test.start.clone())
        };
        let fresh = Fresh {
            is_cpp: self.is_cpp,
            start: start.as_deref(),
            tested: tested.as_deref(),
            has_main: target.is_some(),
        };
        let written = write::file(&words.as_wish(), &fresh);
        if !write::is_found(&path, &written) {
            return Err(t("Put it in a folder called tests, or start its name with test_. This is how a program counts as a test.").into());
        }
        files.insert(0, (path, written.text));
        Ok(Made::File {
            files,
            line: written.line,
            column: words.indent.len() as u32 + 1,
            target,
        })
    }

    fn places(&self, cx: &mut Context<Self>) -> Div {
        let mut options = Vec::new();
        for index in &self.choices {
            let index = *index;
            let name = short(&self.around.root, &self.around.tests[index].path);
            let is_on = self.chosen == Some(index);
            options.push(option(name, is_on, cx).on_click(
                cx.listener(move |this, _, window, cx| this.choose(Some(index), window, cx)),
            ));
        }
        let new = option(t("New file"), self.chosen.is_none(), cx)
            .on_click(cx.listener(|this, _, window, cx| this.choose(None, window, cx)));
        options.push(new);
        row().flex_wrap().gap(u(6.)).children(options)
    }

    fn languages(&self, cx: &mut Context<Self>) -> Div {
        let options = [(false, "C"), (true, "C++")].map(|(is_cpp, words)| {
            option(words, self.is_cpp == is_cpp, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.is_cpp = is_cpp;
                    this.choose(None, window, cx);
                    this.propose_file(window, cx);
                },
            ))
        });
        row().gap(u(6.)).children(options)
    }

    fn frameworks(&self, cx: &mut Context<Self>) -> Div {
        let options = frameworks(&self.around, self.is_cpp)
            .into_iter()
            .map(|framework| {
                option(title(framework), self.framework == framework, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.framework = framework;
                        this.problem = None;
                        cx.notify();
                    },
                ))
            })
            .collect::<Vec<_>>();
        row().flex_wrap().gap(u(6.)).children(options)
    }

    /// What there will be.
    fn meaning(&self, cx: &App) -> String {
        let words = self.words(cx);
        if words.name.is_empty() && self.framework != Framework::Plain {
            return t("Write it in your own words, such as “keeps an empty list”.").into();
        }
        let made = match self.made(cx) {
            Ok(made) => made,
            Err(problem) => return problem,
        };
        let name = write::name_in_code(self.framework, &words.name);
        let name = match self.framework {
            Framework::GoogleTest => format!("{}.{name}", words.suite),
            _ => name,
        };
        match made {
            Made::Added { file, .. } => {
                t!(
                    "Adds {name} to {short}.",
                    name,
                    short = short(&self.around.root, &file)
                )
            }
            Made::File { files, target, .. } => {
                let paths = files.iter().map(|(path, _)| short(&self.around.root, path));
                let paths = all_of(&paths.collect::<Vec<_>>());
                let ending = match target {
                    Some(target) => t!(
                        " {tool} builds it into {name}.",
                        tool = target.tool.name(),
                        name = target.name
                    ),
                    None => String::new(),
                };
                match self.framework {
                    Framework::Plain => {
                        t!(
                            "Makes {paths}, a program that passes if every CHECK in it is true.",
                            paths
                        )
                    }
                    _ => t!("Makes {paths} with {name}.{ending}", paths, name, ending),
                }
            }
        }
    }
}

impl Render for TestForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let is_new = self.chosen.is_none();
        let field = |words, field: &Entity<InputState>, cx: &App| {
            part(words, Input::new(field).aria_label(words), cx)
                .flex_1()
                .min_w_0()
        };
        let has_name = self.framework != Framework::Plain;
        column()
            .gap(u(16.))
            .when(!self.choices.is_empty(), |form| {
                form.child(part(t("Put it in"), self.places(cx), cx))
            })
            .when(is_new, |form| {
                form.child(
                    row()
                        .items_end()
                        .justify_between()
                        .gap(u(12.))
                        .child(part(t("With"), self.frameworks(cx), cx))
                        .child(part(t("Language"), self.languages(cx), cx).flex_none()),
                )
            })
            .when(has_name, |form| {
                form.child(
                    row()
                        .gap(u(12.))
                        .child(field(t("What it checks"), &self.name, cx))
                        .when(self.framework == Framework::GoogleTest, |line| {
                            line.child(field(t("Group"), &self.suite, cx).max_w(u(200.)))
                        }),
                )
            })
            .when(is_new, |form| form.child(field(t("File"), &self.file, cx)))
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
    let name = field(
        t("Such as: keeps an empty list"),
        around.function.clone().unwrap_or_default(),
    );
    let suite = field(t("Such as WordCount"), String::new());
    let file = field(t("Such as tests/test_list.c"), String::new());
    let first = name.clone();
    let form = cx.new(|cx| {
        for field in [&name, &suite, &file] {
            cx.subscribe(field, |form: &mut TestForm, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    form.problem = None;
                    cx.notify();
                }
            })
            .detach();
        }
        let (choices, chosen) = choices(&around);
        let mut form = TestForm {
            is_cpp: around.is_cpp,
            framework: Framework::Plain,
            around,
            choices,
            chosen,
            name,
            suite,
            file,
            problem: None,
        };
        form.propose_file(window, cx);
        form.choose(chosen, window, cx);
        form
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
            .titled(t("New test"))
            .child(form.clone())
            .footer(buttons(t("Create"), act, cx))
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_tests::Kind;

    use super::*;

    fn around(here: &str, tested: bool, tests: &[(&str, Framework)]) -> Around {
        let test = |(path, framework): &(&str, Framework)| TestFile {
            path: path.into(),
            start: None,
            found: Found {
                framework: *framework,
                tests: vec![Test {
                    suite: None,
                    name: "a".into(),
                    kind: Kind::Single,
                    line: 1,
                }],
            },
        };
        Around {
            root: PathBuf::new(),
            here: Some(here.into()),
            tested: tested.then(|| here.into()),
            header: None,
            function: None,
            is_cpp: true,
            endings: "cpp",
            tests: tests.iter().map(test).collect(),
            targets: Vec::new(),
            include_folders: Vec::new(),
            check: None,
            indent: String::new(),
        }
    }

    #[test]
    fn proposes_the_file_with_the_tests_of_this_code() {
        let tests = [
            ("t/test_a.cpp", Framework::Catch2),
            ("t/test_b.cpp", Framework::Catch2),
            ("t/test_c.c", Framework::Plain),
        ];
        let of = |here, tested| choices(&around(here, tested, &tests));
        assert_eq!(of("src/b.cpp", true), (vec![1, 0], Some(1)));
        assert_eq!(of("t/test_b.cpp", false), (vec![1, 0], Some(1)));
        assert_eq!(of("src/d.cpp", true), (vec![0, 1], None));
        // One without a framework is a program, which has no place for another test.
        assert_eq!(of("src/c.c", true), (vec![0, 1], None));
    }

    #[test]
    fn uses_the_framework_of_the_project() {
        let tests = [
            ("a.cpp", Framework::Doctest),
            ("b.cpp", Framework::Boost),
            ("c.cpp", Framework::Boost),
            ("d.c", Framework::Unity),
        ];
        let project = around("x.cpp", true, &tests);
        assert_eq!(usual_framework(&project, true), Framework::Boost);
        assert_eq!(usual_framework(&project, false), Framework::Unity);
        let empty = around("x.cpp", true, &[]);
        assert_eq!(usual_framework(&empty, true), Framework::Plain);
        assert!(!frameworks(&empty, true).contains(&Framework::Boost));
    }
}
