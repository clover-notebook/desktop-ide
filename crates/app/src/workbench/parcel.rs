//! A finished program for other people. It is built fast and small, someone chooses which
//! files come along, and everything goes into one ZIP file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clover_libraries::Shelf;
use clover_parcel::{Notice, Parcel, find, licenses_in, needs};
use clover_toolchain::language;
use clover_toolchain::options::{Options, Ready};
use clover_words::{msg, plural, t};
use gpui_kit::*;

use super::Workbench;
use super::run::Plan;
use crate::ask::{Answer, ask, failed, no_file_window};
use crate::parcel_form::{self, Choice, Found};
use crate::profiler::size;
use crate::save_file::file_name;

pub(super) const NOT_BOXED: &str = msg(
    "Programs for the safe box only run in Clover Notebook. Choose another compiler in Settings to pack one for others.",
);
pub(super) const NOT_IN_WSL: &str = msg(
    "Programs from WSL only start on Linux. Choose another compiler in the menu beside Run or in Settings to pack one for others.",
);
pub(super) const NO_NOTEBOOK: &str = msg(
    "A notebook runs in Clover Notebook. Save it as a source file from the Notebook menu, then pack that one.",
);

/// The licenses of the libraries that a build got. It finds out while it builds.
pub(super) type Notices = Arc<Mutex<Vec<Notice>>>;

/// Words that wait for something typed. Such a program needs its terminal, also with a window.
const READS_INPUT: &[&str] = &[
    "scanf", "getchar", "std::cin", "cin >>", "fgets(", "getline(",
];

/// Prepares a build for others. `ready` are the libraries of the program.
pub(super) fn make_shareable(
    options: &mut Options,
    ready: &[Ready],
    main: &str,
    folder: &Path,
    shelf: &Shelf,
) -> Vec<Notice> {
    options.drawings = None;
    // What stops in an assert would name the folders of this computer.
    let folder = folder.display();
    options.extra.push(format!("-ffile-prefix-map={folder}=."));
    let recipes: Vec<_> = ready.iter().filter_map(|it| shelf.of(it)).collect();
    let reads = READS_INPUT.iter().any(|words| main.contains(words));
    options.windowed = !reads && recipes.iter().any(|recipe| recipe.opens_window);
    let mut notices: Vec<_> = recipes
        .iter()
        .flat_map(|recipe| {
            let files = licenses_in(&shelf.files(recipe)).into_iter();
            files.map(|file| Notice {
                library: recipe.name.clone(),
                file,
            })
        })
        .collect();
    notices.sort();
    notices.dedup();
    notices
}

/// The licenses of libraries that CMake downloaded for a project.
fn notices_of_cmake(place: &Path) -> Vec<Notice> {
    let Ok(all) = fs::read_dir(place.join("_deps")) else {
        return Vec::new();
    };
    let mut notices = Vec::new();
    for entry in all.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(library) = name.strip_suffix("-src") {
            let files = licenses_in(&entry.path()).into_iter();
            notices.extend(files.map(|file| Notice {
                library: library.to_owned(),
                file,
            }));
        }
    }
    notices.sort();
    notices
}

impl Workbench {
    pub(super) fn pack_program(
        &mut self,
        program: PathBuf,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (place, files) = (plan.place.clone(), self.files.clone());
        let is_new = plan.target.main.starts_with(crate::places::data());
        let folders = plan.library_folders();
        let mut notices = std::mem::take(&mut *plan.notices.lock().expect("no thread fails"));
        let tool_place = plan.tool_place.clone();
        let title = Path::new(&plan.title)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Many files with main are called that. Then the folder says more.
        let folder = plan
            .folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let title = match title.eq_ignore_ascii_case("main") && !is_new {
            true => folder.into_owned(),
            false => title,
        };
        let name = file_name(&title, "program");
        let work = cx.background_executor().spawn(async move {
            let code = files
                .iter()
                .filter(|path| language::of_source(path).is_some() || language::is_header(path));
            let texts: Vec<_> = code
                .filter_map(|path| fs::read_to_string(path).ok())
                .collect();
            let contents = match is_new {
                true => Vec::new(),
                false => find(&place, &texts).unwrap_or_default(),
            };
            if let Some(tool_place) = tool_place {
                notices.extend(notices_of_cmake(&tool_place));
            }
            let mut licensed: Vec<_> = notices.iter().map(|it| it.library.clone()).collect();
            licensed.dedup();
            let needs = needs(&program, &folders);
            let parcel = Parcel {
                name: name.clone(),
                program,
                libraries: needs.libraries.clone(),
                place,
                contents: Vec::new(),
                notices,
            };
            let found = Found {
                name,
                contents,
                needs,
                licensed,
            };
            (parcel, found)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (parcel, found) = work.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let this = cx.entity();
                let parcel = Mutex::new(Some(parcel));
                let done = move |choice: Choice, window: &mut Window, cx: &mut App| {
                    let parcel = parcel.lock().expect("no thread fails").take();
                    if let Some(mut parcel) = parcel {
                        (parcel.name, parcel.contents) = (choice.name, choice.contents);
                        this.update(cx, |this, cx| this.save_parcel(parcel, window, cx));
                    }
                };
                parcel_form::open(found, done, window, cx);
            });
        })
        .detach();
    }

    fn save_parcel(&mut self, parcel: Parcel, window: &mut Window, cx: &mut Context<Self>) {
        // In the project, the next one would find it there.
        let project = self.folder.clone().unwrap_or(parcel.place.clone());
        let beside = project.parent().unwrap_or(&project);
        let answer = cx.prompt_for_new_path(beside, Some(&format!("{}.zip", parcel.name)));
        cx.spawn_in(window, async move |this, cx| {
            let target = match answer.await {
                Ok(Ok(Some(target))) => target,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |_, window, cx| no_file_window(&error, window, cx));
                    return;
                }
                _ => return,
            };
            let (place, program) = (target.clone(), parcel.program_name());
            let work = cx
                .background_executor()
                .spawn(async move { parcel.write(&target) });
            let written = work.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let name = place.file_name().unwrap_or_default().to_string_lossy();
                match written {
                    Ok(written) => {
                        let files = plural(written.files, "{count} file", "{count} files", &[]);
                        let detail = t!(
                            "It has {files} and takes {size}. Whoever gets it unpacks it and starts {program}.",
                            files,
                            size = size(written.bytes),
                            program
                        );
                        let shown = place.clone();
                        ask(
                            t!("{name} is ready", name),
                            detail,
                            vec![
                                Answer::close(t("Close")),
                                Answer::new(t("Show it in its folder"), move |_, cx| {
                                    cx.reveal_path(&shown);
                                })
                                .main(),
                            ],
                            window,
                            cx,
                        );
                    }
                    Err(error) => {
                        failed(t!("{name} wasn't saved. {error}.", name, error), window, cx)
                    }
                }
            });
        })
        .detach();
    }
}
