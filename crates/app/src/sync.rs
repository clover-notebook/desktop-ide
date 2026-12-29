//! Keeps chosen folders and the settings the same on all computers of the person. This
//! decides when, and remembers what the window shows about it.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clover_github::branch::Trouble;
use clover_github::keeper::Keeper;
use clover_github::repositories::Wish;
use clover_github::web::{Key, Problem};
use clover_sync::REPOSITORY;
use clover_sync::run::{Memory, Report, Syncer};
use clover_sync::settings::Shared;
use clover_sync::state::{State, Synced};
use clover_words::t;
use clover_workspace::history::History;
use gpui_kit::{prelude::*, *};

use crate::document::Stores;
use crate::github::{self, GitHub};
use crate::{places, preferences, snippets};

/// After the last change of a file, so that a sync doesn't come between two words.
const PAUSE: Duration = Duration::from_secs(5);
/// Other computers don't tell when they saved something.
const LOOK_AGAIN: Duration = Duration::from_mins(1);

/// What the person decided. It is kept until a sync has written it down, because another
/// window of the app may be at work.
#[derive(Clone)]
pub enum Wanted {
    Share(Synced),
    Stop(PathBuf),
    Settings(bool),
}

pub enum SyncEvent {
    Done(Report),
}

pub struct Sync {
    github: Entity<GitHub>,
    state: State,
    wanted: Vec<Wanted>,
    memory: Arc<Mutex<Memory>>,
    working: Option<Task<()>>,
    waiting: Option<Task<()>>,
    /// Something changed while a sync was at work.
    again: bool,
    /// When the last one went well.
    pub last: Option<Instant>,
    pub problem: Option<String>,
    /// From the last one.
    pub report: Report,
    _ticking: Task<()>,
    _signed_in: Subscription,
}

impl EventEmitter<SyncEvent> for Sync {}

fn path() -> PathBuf {
    places::data().join("sync.json")
}

fn shared_settings() -> [Shared; 2] {
    [
        Shared {
            name: "settings.json",
            path: preferences::path(),
            depth: 2,
            // Paths and the size of the screen are different on each computer.
            own: &[
                "appearance.zoom",
                "build.compiler",
                "build.own_compilers",
                "build.downloads",
                "build.setup_done",
                "terminal.shell",
            ],
        },
        Shared {
            name: "snippets.json",
            path: snippets::path(),
            depth: 1,
            own: &[],
        },
    ]
}

fn decide(state: &mut State, wanted: Wanted) {
    match wanted {
        Wanted::Share(synced) => {
            if state.of(&synced.folder).is_none() {
                state.folders.push(synced);
            }
        }
        Wanted::Stop(folder) => state.folders.retain(|it| it.folder != folder),
        Wanted::Settings(on) => {
            state.has_settings = on;
            state.settings.clear();
        }
    }
}

/// Everything that happens in the background, for one sync.
fn work(
    keeper: &Keeper,
    login: &str,
    wanted: Vec<Wanted>,
    history: &History,
    memory: &Mutex<Memory>,
) -> Result<(State, Result<Report, String>), String> {
    let path = path();
    let folder = places::data();
    // Two windows of the app would take each other's news for changes of the person.
    let door = fs::create_dir_all(&folder).and_then(|()| File::create(folder.join("sync.lock")));
    let door = door.map_err(|error| {
        t!(
            "{folder} can't be used: {error}",
            folder = folder.display(),
            error
        )
    })?;
    door.lock()
        .map_err(|error| t!("Another window is at it: {error}", error))?;
    let mut state = State::load(&path).map_err(|error| {
        t!(
            "{path} can't be read: {error}",
            path = path.display(),
            error
        )
    })?;
    for it in wanted {
        decide(&mut state, it);
    }
    let save = |state: &State| {
        let saved = state.save(&path);
        saved.map_err(|error| {
            t!(
                "{path} can't be saved: {error}",
                path = path.display(),
                error
            )
        })
    };
    save(&state)?;
    let mut memory = memory.lock().unwrap_or_else(|broken| {
        // Only what can be asked again.
        let mut memory = broken.into_inner();
        *memory = Memory::default();
        memory
    });
    let result = keeper.key().map_err(Trouble::from).and_then(|key| {
        let name = format!("{login}/{REPOSITORY}");
        let settings = shared_settings();
        let syncer = Syncer {
            server: &keeper.server,
            key: &key,
            repository: &name,
            history,
            settings: &settings,
        };
        match syncer.sync(&mut state, &mut memory) {
            // Looking must not make anything on GitHub.
            Err(Trouble::Other(Problem::Missing)) if !state.is_on() => Ok(Report::default()),
            Err(Trouble::Other(Problem::Missing)) => {
                make_repository(keeper, login, &key)?;
                syncer.sync(&mut state, &mut memory)
            }
            other => other,
        }
    });
    save(&state)?;
    Ok((state, result.map_err(|trouble| trouble.to_string())))
}

fn make_repository(keeper: &Keeper, login: &str, key: &Key) -> Result<(), Problem> {
    let account = keeper.server.account(key)?;
    let wish = Wish {
        owner: login.to_owned(),
        name: REPOSITORY.into(),
        description: t("My projects and settings of Clover Notebook").into(),
        is_private: true,
        has_readme: false,
    };
    keeper.server.new_repository(&account, &wish, key).map(drop)
}

impl Sync {
    pub fn new(github: Entity<GitHub>, cx: &mut Context<Self>) -> Self {
        let (state, problem) = match State::load(&path()) {
            Ok(state) => (state, None),
            Err(error) => {
                let words = t!(
                    "{path} can't be read: {error}",
                    path = path().display(),
                    error
                );
                (State::default(), Some(words))
            }
        };
        let ticking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let looked = this.update(cx, |this, cx| {
                    if cx.active_window().is_some() {
                        this.now(cx);
                    }
                });
                if looked.is_err() {
                    return;
                }
            }
        });
        let signed_in = cx.observe(&github, |this, github, cx| {
            let is_in = *github.read(cx).state() == github::State::SignedIn;
            if is_in && this.last.is_none() && this.problem.is_none() {
                this.now(cx);
            }
            if !is_in {
                // Someone else may sign in.
                (this.last, this.problem) = (None, None);
                this.report = Report::default();
            }
            cx.notify();
        });
        Self {
            github,
            state,
            wanted: Vec::new(),
            memory: Arc::default(),
            working: None,
            waiting: None,
            again: false,
            last: None,
            problem,
            report: Report::default(),
            _ticking: ticking,
            _signed_in: signed_in,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn is_working(&self) -> bool {
        self.working.is_some()
    }

    pub fn is_signed_in(&self, cx: &App) -> bool {
        *self.github.read(cx).state() == github::State::SignedIn
    }

    /// The address of the repository, once there is one.
    pub fn page(&self, cx: &App) -> Option<String> {
        if !self.state.is_on() && self.report.others.is_empty() {
            return None;
        }
        let github = self.github.read(cx);
        let login = &github.account()?.login;
        Some(github.page_of(&format!("{login}/{REPOSITORY}")))
    }

    /// Why this folder can't be synced.
    pub fn problem_with(&self, folder: &Path) -> Option<String> {
        if folder.join(".git").exists() {
            return Some(
                t("This project has its own Git. Push it to GitHub, and it is on all your computers with its whole history.").into(),
            );
        }
        let is_near = |it: &&Synced| {
            it.folder != folder && (it.folder.starts_with(folder) || folder.starts_with(&it.folder))
        };
        let other = self.state.folders.iter().find(is_near)?;
        Some(t!(
            "{folder} is synced already, and one folder can't be in two projects.",
            folder = other.folder.display()
        ))
    }

    pub fn want(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        decide(&mut self.state, wanted.clone());
        self.wanted.push(wanted);
        self.problem = None;
        self.now(cx);
        cx.notify();
    }

    /// A file changed.
    pub fn soon(&mut self, cx: &mut Context<Self>) {
        if !self.state.is_on() {
            return;
        }
        self.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| this.now(cx));
        }));
    }

    /// Looks for the list of projects too when nothing is synced here yet.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.start(cx);
    }

    pub fn now(&mut self, cx: &mut Context<Self>) {
        if self.state.is_on() || !self.wanted.is_empty() {
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.working.is_some() {
            self.again = true;
            return;
        }
        if !self.is_signed_in(cx) {
            return;
        }
        let Some(account) = self.github.read(cx).account() else {
            return;
        };
        let login = account.login.clone();
        self.waiting = None;
        let wanted = std::mem::take(&mut self.wanted);
        let taken = wanted.clone();
        let history = cx.global::<Stores>().history.clone();
        let memory = self.memory.clone();
        let asked = self.github.update(cx, |github, cx| {
            github.ask(
                move |keeper| Ok(work(keeper, &login, wanted, &history, &memory)),
                cx,
            )
        });
        self.working = Some(cx.spawn(async move |this, cx| {
            let result = asked.await;
            let _ = this.update(cx, |this, cx| {
                this.working = None;
                match result {
                    Ok(Ok((state, result))) => {
                        this.state = state;
                        for it in this.wanted.clone() {
                            decide(&mut this.state, it);
                        }
                        match result {
                            Ok(report) => {
                                (this.last, this.problem) = (Some(Instant::now()), None);
                                this.report = report;
                                let news = std::mem::take(&mut this.report.received);
                                let event = Report {
                                    received: news,
                                    both: std::mem::take(&mut this.report.both),
                                    settings: std::mem::take(&mut this.report.settings),
                                    ..Report::default()
                                };
                                cx.emit(SyncEvent::Done(event));
                            }
                            Err(problem) => this.problem = Some(problem),
                        }
                    }
                    Ok(Err(problem)) => {
                        // It wasn't written down, so it is still to do.
                        this.wanted.splice(0..0, taken);
                        this.problem = Some(problem);
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                if std::mem::take(&mut this.again)
                    || !this.wanted.is_empty() && this.problem.is_none()
                {
                    this.now(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
