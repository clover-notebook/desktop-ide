//! What the window knows about the repository of the open folder, and the queue of
//! what Git has to do.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use clover_build::system::shelf;
use clover_git::branches::Branch;
use clover_git::changes::Lines;
use clover_git::own;
use clover_git::program::{Door, Problem, Repository, find, root_around};
use clover_git::status::{Kind, Status};
use clover_git::submodules::Submodule;
use clover_git::worktrees::Worktree;
use clover_words::t;
use gpui_kit::{prelude::*, *};

/// How often a download shows how far it is.
const BLINK: Duration = Duration::from_millis(200);

type Job = Box<dyn FnOnce() + Send>;

/// Why there is something to show, or what is missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    NoFolder,
    /// This computer has no Git.
    NoGit,
    /// The folder belongs to a repository, but nobody trusts it yet.
    Untrusted(PathBuf),
    NoRepository,
    Looking,
    Ready,
    Failed(String),
}

/// Everything that one look at the repository finds.
#[derive(Clone, Default)]
pub struct Picture {
    pub status: Status,
    pub branches: Vec<Branch>,
    /// What was put aside, newest first.
    pub aside: Vec<String>,
    pub lines: Lines,
    pub has_server: bool,
    /// The names of the servers here, and their addresses.
    pub servers: Vec<(String, String)>,
    /// The folders of this repository, if it has several.
    pub folders: Vec<Worktree>,
    /// Repositories inside of this one.
    pub submodules: Vec<Submodule>,
    kinds: HashMap<PathBuf, Kind>,
    /// Those repositories inside of this one whose files someone has open.
    inside: HashMap<PathBuf, Inside>,
}

/// A repository inside of the open one, such as a submodule.
#[derive(Clone)]
pub struct Inside {
    pub repository: Arc<Repository>,
    /// Its own last commit.
    pub commit: String,
}

pub enum GitEvent {
    /// There is a new picture. The flag says whether the last commit is another one.
    Looked { other_commit: bool },
    /// The server has commits that aren't here, and nobody knew yet.
    News,
}

struct Waiting {
    number: usize,
    words: &'static str,
    stop: Arc<AtomicBool>,
}

pub struct Git {
    folder: Option<PathBuf>,
    is_trusted: bool,
    program: Option<PathBuf>,
    repository: Option<Arc<Repository>>,
    state: State,
    picture: Arc<Picture>,
    /// What runs or waits, the oldest first.
    tasks: Vec<Waiting>,
    number: usize,
    queue: async_channel::Sender<Job>,
    looking: Option<Task<()>>,
    /// A branch and its newest commit on the server, while that isn't here.
    newer: Option<(String, String)>,
    asking: Option<Task<()>>,
    asked: Option<Instant>,
    look_again: bool,
    /// The folders of repositories inside of this one that each look asks too.
    wanted: BTreeSet<PathBuf>,
    /// Lets Git into a server where the app is signed in.
    door: Option<Arc<dyn Door>>,
    /// Nothing until someone looked.
    has_program: Option<bool>,
    getting: Option<Getting>,
    /// Why Git couldn't be downloaded.
    pub problem: Option<String>,
}

/// Git itself comes from the internet.
struct Getting {
    percent: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
}

impl EventEmitter<GitEvent> for Git {}

impl Git {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // One after the other, because Git refuses to do two things at once.
        let (queue, jobs) = async_channel::unbounded::<Job>();
        cx.background_executor()
            .spawn(async move {
                while let Ok(job) = jobs.recv().await {
                    job();
                }
            })
            .detach();
        let work = cx
            .background_executor()
            .spawn(async { find(&shelf()).is_some() });
        cx.spawn(async move |this, cx| {
            let has_program = work.await;
            let _ = this.update(cx, |this, cx| {
                this.has_program = Some(has_program);
                cx.notify();
            });
        })
        .detach();
        Self {
            folder: None,
            is_trusted: false,
            program: None,
            repository: None,
            state: State::NoFolder,
            picture: Arc::default(),
            tasks: Vec::new(),
            number: 0,
            queue,
            looking: None,
            newer: None,
            asking: None,
            asked: None,
            look_again: false,
            wanted: BTreeSet::new(),
            door: None,
            has_program: None,
            getting: None,
            problem: None,
        }
    }

    pub fn set_door(&mut self, door: Option<Arc<dyn Door>>) {
        self.door = door;
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn picture(&self) -> &Arc<Picture> {
        &self.picture
    }

    pub fn repository(&self) -> Option<&Arc<Repository>> {
        self.repository.as_ref()
    }

    pub fn is_ready(&self) -> bool {
        self.state == State::Ready
    }

    /// This computer has no Git, neither its own nor ours.
    pub fn lacks_program(&self) -> bool {
        self.has_program == Some(false)
    }

    /// How far the download of Git itself is.
    pub fn percent(&self) -> Option<u8> {
        Some(self.getting.as_ref()?.percent.load(Ordering::Relaxed))
    }

    pub fn stop_getting(&self) {
        if let Some(getting) = &self.getting {
            getting.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Downloads Git for this app. Says whether it is there afterwards.
    pub fn get_program(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        if self.getting.is_some() {
            return Task::ready(false);
        }
        let getting = Getting {
            percent: Arc::default(),
            stop: Arc::default(),
        };
        let (percent, stop) = (getting.percent.clone(), getting.stop.clone());
        self.getting = Some(getting);
        self.problem = None;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            own::get(&shelf(), &stop, |now| percent.store(now, Ordering::Relaxed))
        });
        cx.spawn(async move |this, cx| {
            let redrawing = this.update(cx, |_, cx| {
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(BLINK).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                })
            });
            let result = work.await;
            drop(redrawing);
            let is_there = result.is_ok();
            let _ = this.update(cx, |this, cx| {
                this.getting = None;
                match result {
                    Ok(()) => {
                        this.has_program = Some(true);
                        this.look_from_the_start(cx);
                    }
                    Err(own::Problem::Stopped) => {}
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            });
            is_there
        })
    }

    /// The downloads of the app are in another folder now.
    pub fn moved(&mut self, cx: &mut Context<Self>) {
        self.program = None;
        self.look_from_the_start(cx);
    }

    /// Whether the server has commits for this branch that aren't even downloaded.
    pub fn has_news(&self) -> bool {
        let branch = &self.picture.status.branch;
        (self.newer.as_ref()).is_some_and(|(news, _)| Some(news) == branch.as_ref())
    }

    /// Asks the server for its newest commit, unless it answered less than `pause` ago.
    /// This runs beside everything else, because it changes nothing.
    pub fn ask_server(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let is_early = self.asked.is_some_and(|asked| asked.elapsed() < pause);
        let status = &self.picture.status;
        if !self.is_ready() || self.asking.is_some() || is_early || status.upstream.is_none() {
            return;
        }
        let Some((repository, branch)) = self.repository.clone().zip(status.branch.clone()) else {
            return;
        };
        self.asked = Some(Instant::now());
        let repository = repository.as_ref().clone().with_door(self.door.clone());
        let status = status.clone();
        let work = cx
            .background_executor()
            .spawn(async move { repository.newer_on_server(&status, &AtomicBool::new(false)) });
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = work.await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                // Without a connection it tries again later.
                let Ok(newest) = answer else { return };
                let newer = newest.map(|commit| (branch, commit));
                if this.newer == newer {
                    return;
                }
                this.newer = newer;
                if this.has_news() {
                    cx.emit(GitEvent::News);
                }
                cx.notify();
            });
        }));
    }

    /// What Git is busy with, in words such as "Pushing".
    pub fn busy(&self) -> Option<&'static str> {
        self.tasks.first().map(|task| task.words)
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        for task in &self.tasks {
            task.stop.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    /// How a file differs from the last commit. A folder has the kind of what is
    /// inside.
    pub fn kind_of(&self, path: &Path) -> Option<Kind> {
        self.picture.kinds.get(path).copied()
    }

    /// The folder of the repository that a file belongs to, if that isn't the open one
    /// but one inside of it.
    pub fn folder_inside(&self, file: &Path) -> Option<PathBuf> {
        folder_inside(file, &self.picture.submodules)
    }

    /// What is known about a repository inside of this one.
    pub fn inside(&self, folder: &Path) -> Option<&Inside> {
        self.picture.inside.get(folder)
    }

    /// Someone opened a file of a repository inside of this one.
    pub fn look_inside(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.wanted.insert(folder) {
            self.refresh(cx);
        }
    }

    /// The open folder changed, or whether its code is trusted.
    pub fn open(&mut self, folder: Option<PathBuf>, is_trusted: bool, cx: &mut Context<Self>) {
        if self.folder == folder && self.is_trusted == is_trusted {
            return;
        }
        self.folder = folder;
        self.is_trusted = is_trusted;
        self.look_from_the_start(cx);
    }

    /// Also finds a Git or a repository that wasn't there before.
    pub fn look_from_the_start(&mut self, cx: &mut Context<Self>) {
        self.repository = None;
        self.picture = Arc::default();
        self.wanted.clear();
        self.looking = None;
        (self.newer, self.asking, self.asked) = (None, None, None);
        self.state = match &self.folder {
            None => State::NoFolder,
            Some(folder) => match root_around(folder) {
                Some(root) if !self.is_trusted => State::Untrusted(root.to_owned()),
                Some(_) => State::Looking,
                None => State::NoRepository,
            },
        };
        if self.state == State::Looking {
            self.look(cx);
        }
        cx.emit(GitEvent::Looked { other_commit: true });
        cx.notify();
    }

    /// Something may have changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.state {
            // Someone may have made a repository in a terminal.
            State::NoRepository | State::NoGit => {
                let folder = self.folder.as_deref();
                if folder.and_then(root_around).is_some() {
                    self.look_from_the_start(cx);
                }
            }
            State::NoFolder | State::Untrusted(_) => {}
            // It looks when the work is done.
            _ if !self.tasks.is_empty() => {}
            _ => self.look(cx),
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        if self.looking.is_some() {
            self.look_again = true;
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let (program, repository) = (self.program.clone(), self.repository.clone());
        let newer = self.newer.clone();
        let (before, wanted) = (self.picture.clone(), self.wanted.clone());
        let work = cx.background_executor().spawn(async move {
            let Some(program) = program.or_else(|| find(&shelf())) else {
                return (None, None, Ok(Picture::default()), None);
            };
            let repository =
                repository.or_else(|| Repository::around(&program, &folder).map(Arc::new));
            let picture = repository
                .as_ref()
                .map_or_else(|| Err(cannot_read()), |repository| draw(repository))
                .map(|mut picture| {
                    let folders = wanted.into_iter();
                    let inside = folders.filter_map(|folder| {
                        let known = before.inside.get(&folder);
                        let found = look_into(&program, &folder, known)?;
                        Some((folder, found))
                    });
                    picture.inside = inside.collect();
                    picture
                });
            // A pull may have brought it.
            let arrived = newer.filter(|(_, commit)| {
                (repository.as_ref()).is_some_and(|repository| repository.has_commit(commit))
            });
            (Some(program), repository, picture, arrived)
        });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let (program, repository, picture, arrived) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.looking = None;
                if arrived.is_some() && this.newer == arrived {
                    this.newer = None;
                }
                let before = this.picture.status.commit.clone();
                this.state = match picture {
                    _ if program.is_none() => State::NoGit,
                    Ok(picture) => {
                        this.picture = Arc::new(picture);
                        State::Ready
                    }
                    Err(problem) => State::Failed(problem.to_string()),
                };
                this.has_program = Some(program.is_some());
                this.program = program;
                this.repository = repository;
                if std::mem::take(&mut this.look_again) {
                    this.look(cx);
                }
                let other_commit = this.picture.status.commit != before;
                cx.emit(GitEvent::Looked { other_commit });
                cx.notify();
            });
        }));
    }

    /// Lets Git do something after everything that already waits. It gets a flag
    /// that says when someone wants it to stop.
    pub fn work<T: Send + 'static>(
        &mut self,
        words: &'static str,
        job: impl FnOnce(&Repository, &AtomicBool) -> Result<T, Problem> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, Problem>> {
        let Some(repository) = self.repository.clone() else {
            return Task::ready(Err(cannot_read()));
        };
        let repository = repository.as_ref().clone().with_door(self.door.clone());
        let stop = Arc::new(AtomicBool::new(false));
        self.number += 1;
        let number = self.number;
        self.tasks.push(Waiting {
            number,
            words,
            stop: stop.clone(),
        });
        let (sender, answer) = async_channel::bounded(1);
        let job = move || {
            let result = if stop.load(Ordering::Relaxed) {
                Err(Problem::Stopped)
            } else {
                job(&repository, &stop)
            };
            let _ = sender.try_send(result);
        };
        let _ = self.queue.try_send(Box::new(job));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = answer.recv().await.unwrap_or(Err(Problem::Stopped));
            let _ = this.update(cx, |this, cx| {
                this.tasks.retain(|task| task.number != number);
                this.refresh(cx);
                cx.notify();
            });
            result
        })
    }

    /// Makes a repository of the open folder.
    pub fn create(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Problem>> {
        let (Some(folder), program) = (self.folder.clone(), self.program.clone()) else {
            return Task::ready(Ok(()));
        };
        let work = cx.background_executor().spawn(async move {
            let program = program.or_else(|| find(&shelf())).ok_or_else(no_git)?;
            Repository::create(&program, &folder).map(|_| ())
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.look_from_the_start(cx));
            result
        })
    }
}

fn cannot_read() -> Problem {
    Problem::Refused(t("Git can't read this repository.").into())
}

fn no_git() -> Problem {
    Problem::Refused(t("This computer has no Git.").into())
}

fn draw(repository: &Repository) -> Result<Picture, Problem> {
    let status = repository.status()?;
    let names = repository.remotes()?;
    let has_server = !names.is_empty();
    let servers = names.into_iter().filter_map(|name| {
        let address = repository.address(&name)?;
        Some((name, address))
    });
    let mut folders = if repository.may_have_worktrees() {
        repository.worktrees()?
    } else {
        Vec::new()
    };
    if folders.len() < 2 {
        folders.clear();
    }
    Ok(Picture {
        folders,
        submodules: repository.submodules(&status)?,
        servers: servers.collect(),
        branches: repository.branches()?,
        aside: if status.put_aside > 0 {
            repository.aside()?
        } else {
            Vec::new()
        },
        lines: repository.count_lines(&status),
        has_server,
        kinds: kinds(&status, &repository.root),
        inside: HashMap::new(),
        status,
    })
}

fn look_into(program: &Path, folder: &Path, known: Option<&Inside>) -> Option<Inside> {
    let repository = match known {
        Some(known) => known.repository.clone(),
        None => Arc::new(Repository::around(program, folder)?),
    };
    // Without a commit there is nothing to compare with.
    let commit = repository.last_commit()?;
    Some(Inside { repository, commit })
}

fn folder_inside(file: &Path, submodules: &[Submodule]) -> Option<PathBuf> {
    let is_around = |it: &&Submodule| file.starts_with(&it.folder);
    let outer = &submodules.iter().find(is_around)?.folder;
    // A submodule can have some of its own.
    file.ancestors()
        .skip(1)
        .take_while(|folder| folder.starts_with(outer))
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_owned)
}

fn kinds(status: &Status, root: &Path) -> HashMap<PathBuf, Kind> {
    let mut kinds = HashMap::new();
    for change in &status.changes {
        let kind = change.kind();
        kinds.insert(change.path.clone(), kind);
        let folders = change.path.ancestors().skip(1);
        for folder in folders.take_while(|folder| *folder != root) {
            let inside = if kind == Kind::Conflict {
                kind
            } else {
                Kind::Changed
            };
            let known = kinds.entry(folder.to_owned()).or_insert(inside);
            if inside == Kind::Conflict {
                *known = inside;
            }
        }
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;
    use clover_git::status::Change;
    use core::prelude::v1::test;

    #[test]
    fn a_file_belongs_to_the_nearest_repository() {
        let place = tempfile::tempdir().unwrap();
        let root = place.path();
        for folder in [
            "libs/list/.git",
            "libs/list/deep/.git",
            "libs/list/src",
            "libs/new",
        ] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let submodule = |name: &str| Submodule {
            name: name.into(),
            folder: root.join(name),
            state: clover_git::submodules::State::AsNoted,
            has_changes: false,
        };
        let submodules = [submodule("libs/list"), submodule("libs/new")];
        let of = |name: &str| folder_inside(&root.join(name), &submodules);
        assert_eq!(of("libs/list/src/list.c"), Some(root.join("libs/list")));
        assert_eq!(of("libs/list/deep/a.c"), Some(root.join("libs/list/deep")));
        assert_eq!(of("libs/list.c"), None);
        assert_eq!(of("main.c"), None);
        // Nobody downloaded this one yet.
        assert_eq!(of("libs/new/a.c"), None);
    }

    #[test]
    fn folders_show_what_is_inside() {
        let root = Path::new("/project");
        let change = |name: &str, kind| Change {
            path: root.join(name),
            name: name.into(),
            before: None,
            chosen: None,
            open: Some(kind),
            submodule: None,
        };
        let status = Status {
            changes: vec![
                change("a/b/new.c", Kind::New),
                change("a/both.c", Kind::Conflict),
                change("a/other.c", Kind::Changed),
            ],
            ..Status::default()
        };
        let kinds = kinds(&status, root);
        let of = |name: &str| kinds.get(&root.join(name)).copied();
        assert_eq!(of("a/b/new.c"), Some(Kind::New));
        assert_eq!(of("a/b"), Some(Kind::Changed));
        assert_eq!(of("a"), Some(Kind::Conflict));
        assert_eq!(kinds.get(root), None);
    }
}
