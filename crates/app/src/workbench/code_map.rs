//! Opens the map of the code and keeps it up to date while people see it.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clover_cells::file::{Kind, Notebook, is_notebook};
use clover_map::unused::unused;
use clover_map::{Cell, Map, Source};
use clover_toolchain::language::{self, Language};
use clover_words::t;
use gpui_kit::*;

use super::testing::is_of_others;
use super::uses::{About, Use, Uses};
use super::{Panel, Tab, Workbench};
use crate::ask::tell;
use crate::code_map::{CodeMap, CodeMapEvent, Start};
use crate::notebook::text_name;

/// After the last letter that someone typed.
const PAUSE: Duration = Duration::from_millis(400);
/// All texts together. More than this takes too long after every change.
const MOST: usize = 24 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Mapped {
    /// The list of files that was read last, or nothing if a text changed.
    read: Option<Arc<Vec<PathBuf>>>,
    /// How long reading took. Large projects wait longer before the next time.
    took: Duration,
    reading: Option<Task<()>>,
    /// The file that the map began with. In a project that is too large for the map, it
    /// has what is near this one.
    around: Option<PathBuf>,
    /// For functions that nothing uses.
    looking: Option<Task<()>>,
}

impl Workbench {
    pub(super) fn code_map(&self) -> Option<Entity<CodeMap>> {
        let mut tabs = self.panes.iter().flat_map(|pane| &pane.tabs);
        tabs.find_map(|tab| match tab {
            Tab::CodeMap(map) => Some(map.clone()),
            _ => None,
        })
    }

    pub(super) fn show_code_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.active_document().map(|document| {
            let document = document.read(cx);
            let file = document.path.clone();
            let text = match document.notebook() {
                Some(notebook) => notebook.read(cx).path_of_chosen(),
                None => Some(file.clone()),
            };
            let editor = document.editor_in_use(cx);
            let cursor = text.zip(editor.map(|editor| editor.read(cx).cursor()));
            Start { file, cursor }
        });
        let map = match self.code_map() {
            Some(map) => {
                let place = self.panes.iter().enumerate().find_map(|(pane, tabs)| {
                    let mut tabs = tabs.tabs.iter();
                    let tab = tabs.position(|tab| matches!(tab, Tab::CodeMap(_)))?;
                    Some((pane, tab))
                });
                if let Some((pane, tab)) = place {
                    self.activate(pane, tab, window, cx);
                }
                map
            }
            None => {
                let map = cx.new(|cx| CodeMap::new(window, cx));
                cx.subscribe_in(&map, window, Self::on_code_map).detach();
                self.add_tab(Tab::CodeMap(map.clone()), window, cx);
                map
            }
        };
        if let Some(start) = &start {
            self.mapped.around = Some(start.file.clone());
        }
        map.update(cx, |map, cx| map.begin(start, cx));
        self.read_code_map(Duration::ZERO, cx);
    }

    /// Runs after every change here.
    pub(super) fn follow_code_map(&mut self, cx: &mut Context<Self>) {
        let is_seen = self.panes.iter().any(|pane| {
            let tab = pane.tabs.get(pane.active);
            matches!(tab, Some(Tab::CodeMap(_)))
        });
        let read = self.mapped.read.as_ref();
        if is_seen && read.is_none_or(|files| !Arc::ptr_eq(files, &self.files)) {
            self.read_code_map(PAUSE, cx);
        }
    }

    /// A text is different.
    pub(super) fn code_map_changed(&mut self, cx: &mut Context<Self>) {
        self.mapped.read = None;
        self.follow_code_map(cx);
    }

    /// All functions of the project that nothing uses, in the panel for uses.
    pub(super) fn find_unused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (files, open) = self.files_and_texts(cx);
        let (root, notebooks) = (self.folder.clone(), self.open_notebooks(cx));
        let work = cx.background_executor().spawn(async move {
            let (sources, left_out) = sources(files, open, notebooks, root.as_deref(), None);
            (unused_places(&sources), left_out)
        });
        self.mapped.looking = Some(cx.spawn_in(window, async move |this, cx| {
            let (places, left_out) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if left_out > 0 {
                    // One of these files could use what would be on the list.
                    return tell(
                        t(
                            "This project is too large to look for functions that nothing uses. Open one of its folders instead.",
                        ),
                        window,
                        cx,
                    );
                }
                this.uses = Some(Uses::new(String::new(), About::Unused, places, false));
                this.show_panel(Panel::Uses, cx);
            });
        }));
    }

    fn read_code_map(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.mapped.read = Some(self.files.clone());
        let pause = if pause.is_zero() {
            pause
        } else {
            pause + self.mapped.took * 2
        };
        let around = self.mapped.around.clone();
        self.mapped.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let Ok((root, (files, open), notebooks)) = this.update(cx, |this, cx| {
                let texts = this.files_and_texts(cx);
                (this.folder.clone(), texts, this.open_notebooks(cx))
            }) else {
                return;
            };
            let inside = root.clone();
            let work = cx.background_executor().spawn(async move {
                let start = Instant::now();
                let (root, around) = (inside.as_deref(), around.as_deref());
                let (sources, left_out) = sources(files, open, notebooks, root, around);
                (Map::read(sources), left_out, start.elapsed())
            });
            let (map, left_out, took) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.mapped.took = took;
                if let Some(view) = this.code_map() {
                    view.update(cx, |view, cx| view.show(root, map, left_out, cx));
                }
            });
        }));
    }

    fn open_notebooks(&self, cx: &App) -> HashMap<PathBuf, Cells> {
        let documents = self.documents().into_iter();
        let notebooks = documents.filter_map(|document| {
            let document = document.read(cx);
            let notebook = document.notebook()?.read(cx);
            Some((
                document.path.clone(),
                Cells {
                    sources: notebook.sources(cx),
                    is_cpp: notebook.is_cpp(),
                },
            ))
        });
        notebooks.collect()
    }

    fn on_code_map(
        &mut self,
        _: &Entity<CodeMap>,
        event: &CodeMapEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CodeMapEvent::Open(path, range) => self.open_range(path, range.clone(), window, cx),
            CodeMapEvent::Edit(path, range) => {
                self.open_range(path, range.clone(), window, cx);
                self.show_blocks(window, cx);
            }
        }
    }
}

fn unused_places(sources: &[Source]) -> Vec<Use> {
    let found = unused(sources).into_iter();
    found
        .map(|it| {
            let source = &sources[it.place.source];
            let start = source.text[..it.place.start]
                .rfind('\n')
                .map_or(0, |at| at + 1);
            let line = source.text[start..].lines().next().unwrap_or("");
            Use {
                file: source.path.clone(),
                line: it.place.line,
                column: (it.place.start - start) as u32 + 1,
                text: line.trim().trim_end_matches('{').trim_end().to_owned(),
                note: it
                    .used_by
                    .map(|user| t!("only “{name}” uses it", name = user)),
            }
        })
        .collect()
}

struct Cells {
    sources: Vec<(Kind, String)>,
    is_cpp: bool,
}

impl Cells {
    fn read(path: &Path) -> Option<Self> {
        let notebook = Notebook::read(&std::fs::read_to_string(path).ok()?).ok()?;
        let is_cpp = notebook.is_cpp(path);
        let cells = notebook.cells.into_iter();
        Some(Self {
            sources: cells.map(|cell| (cell.kind, cell.source)).collect(),
            is_cpp,
        })
    }

    fn into_sources(self, notebook: &Path) -> impl Iterator<Item = Source> {
        let is_cpp = self.is_cpp;
        let cells = self.sources.into_iter().enumerate();
        let cells = cells.filter(|(_, (kind, _))| *kind != Kind::Markdown);
        cells.map(move |(index, (kind, text))| Source {
            path: notebook.join(text_name(index, kind, is_cpp)),
            text: text.into(),
            is_cpp,
            cell: Some(Cell {
                notebook: notebook.to_owned(),
                number: index + 1,
                declares: kind == Kind::Declarations,
            }),
        })
    }
}

pub(super) fn source(path: PathBuf, text: String) -> Source {
    let language = language::of_source(&path);
    let language = language.unwrap_or_else(|| language::of_header(&path, &text));
    Source {
        path,
        text: text.into(),
        is_cpp: language == Language::Cpp,
        cell: None,
    }
}

/// The code of the project, and how many files are too much. Then those near `around`
/// come first.
fn sources(
    mut files: Vec<PathBuf>,
    mut open: HashMap<PathBuf, String>,
    mut notebooks: HashMap<PathBuf, Cells>,
    root: Option<&Path>,
    around: Option<&Path>,
) -> (Vec<Source>, usize) {
    files.retain(|path| {
        let is_code =
            is_notebook(path) || language::of_source(path).is_some() || language::is_header(path);
        is_code && root.is_none_or(|root| !is_of_others(path, root))
    });
    if let Some(around) = around {
        files.sort_by_cached_key(|path| {
            let shared = path.components().zip(around.components());
            let shared = shared.take_while(|(a, b)| a == b).count();
            let is_open = open.contains_key(path) || notebooks.contains_key(path);
            (path != around, !is_open, Reverse(shared), path.clone())
        });
    }
    let mut found: Vec<(PathBuf, Vec<Source>)> = Vec::new();
    let (mut size, mut left_out) = (0, 0);
    for path in files {
        // Nothing more is read then, because a large project would take minutes.
        if left_out > 0 {
            left_out += 1;
            continue;
        }
        let of_file: Vec<Source> = if is_notebook(&path) {
            let cells = notebooks.remove(&path).or_else(|| Cells::read(&path));
            cells
                .map(|cells| cells.into_sources(&path).collect())
                .unwrap_or_default()
        } else {
            let text = open.remove(&path).or_else(|| {
                let bytes = std::fs::read(&path).ok()?;
                Some(String::from_utf8_lossy(&bytes).into_owned())
            });
            let text = text.map(|text| source(path.clone(), text));
            text.into_iter().collect()
        };
        let length: usize = of_file.iter().map(|source| source.text.len()).sum();
        if size + length > MOST {
            left_out += 1;
            continue;
        }
        size += length;
        found.push((path, of_file));
    }
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    let sources = found.into_iter().flat_map(|(_, sources)| sources);
    (sources.collect(), left_out)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn takes_the_texts_that_are_open() {
        let folder = std::env::temp_dir().join(format!("clover map é {}", std::process::id()));
        std::fs::create_dir_all(folder.join("build")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        write("a.c", "int old;");
        write("b.h", "class B {};");
        write("build/made.c", "int made;");
        write("read.md", "int no;");
        let names = ["a.c", "b.h", "build/made.c", "read.md", "n.ccnb"];
        let files = names.map(|name| folder.join(name)).to_vec();
        let open = HashMap::from([(folder.join("a.c"), "int new;".to_owned())]);
        let cells = Cells {
            sources: vec![
                (Kind::Markdown, "# Notes".to_owned()),
                (Kind::Code, "f();".to_owned()),
                (Kind::Declarations, "void f(void) {}".to_owned()),
            ],
            is_cpp: false,
        };
        let notebooks = HashMap::from([(folder.join("n.ccnb"), cells)]);
        let (sources, left_out) = sources(files, open, notebooks, Some(&folder), None);
        std::fs::remove_dir_all(&folder).unwrap();
        let found = sources.iter().map(|source| {
            let name = source.path.strip_prefix(&folder).unwrap();
            let declares = source.cell.as_ref().map(|cell| cell.declares);
            (name.to_owned(), &*source.text, source.is_cpp, declares)
        });
        let found: Vec<_> = found.collect();
        let cell = |number: usize| Path::new("n.ccnb").join(format!("cell-{number}.c"));
        assert_eq!(
            found,
            [
                ("a.c".into(), "int new;", false, None),
                ("b.h".into(), "class B {};", true, None),
                (cell(2), "f();", false, Some(false)),
                (cell(3), "void f(void) {}", false, Some(true)),
            ]
        );
        assert_eq!(left_out, 0);
    }

    #[test]
    fn begins_near_the_file_in_a_huge_project() {
        let root = Path::new("/huge");
        let part = " ".repeat(MOST / 3);
        let names = ["a/1.c", "a/2.c", "m/x/3.c", "m/x/4.c", "z/5.c"];
        let files = names.map(|name| root.join(name)).to_vec();
        let open = files.iter().map(|path| (path.clone(), part.clone()));
        let around = root.join("m/x/4.c");
        let open = open.collect();
        let (sources, left_out) = sources(files, open, HashMap::new(), Some(root), Some(&around));
        let found: Vec<_> = sources.iter().map(|source| source.path.clone()).collect();
        assert_eq!(
            found,
            ["a/1.c", "m/x/3.c", "m/x/4.c"].map(|name| root.join(name))
        );
        assert_eq!(left_out, 2);
    }
}
