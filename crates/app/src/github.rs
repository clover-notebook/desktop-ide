//! What the window knows about GitHub: who is signed in, their repositories, and
//! what is being downloaded.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use clover_build::system::shelf;
use clover_git::program::{self, Access, Door};
use clover_github::keeper::{Keeper, now};
use clover_github::repositories::{Account, Repository};
use clover_github::sign_in::{Answer, CLIENT, Code, Keys};
use clover_github::topics::repository_of;
use clover_github::web::{Key, Problem, Server};
use clover_words::t;
use gpui_kit::{prelude::*, *};

use crate::git::Git;

/// The name of our entry in the safe of the system.
const SAFE: &str = "https://clover-notebook.net/desktop/github";
/// Between two looks at how far a download is.
const BLINK: Duration = Duration::from_millis(100);
/// Between two looks at whether the key ends soon.
const CHECK_KEYS: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq, Eq)]
pub enum State {
    SignedOut,
    /// GitHub is asked for a code, or who a key belongs to.
    Asking,
    /// The person has to type this code on the page.
    Typing(Code),
    SignedIn,
}

pub struct Download {
    pub name: String,
    percent: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
}

impl Download {
    pub fn percent(&self) -> u8 {
        self.percent.load(Ordering::Relaxed)
    }
}

pub enum GitHubEvent {
    /// The account or the copies are others, so the session has to be saved.
    Changed,
    /// Something went wrong that the panel doesn't show.
    Trouble(String),
}

/// Lets Git into GitHub with the key of the app.
struct Entrance(Arc<Keeper>);

impl Door for Entrance {
    fn access(&self) -> Option<Access> {
        Some(Access {
            server: self.0.server.site().to_owned(),
            // GitHub only looks at the key.
            name: "x-access-token".into(),
            key: self.0.key().ok()?.reveal().to_owned(),
        })
    }
}

pub struct GitHub {
    keeper: Arc<Keeper>,
    state: State,
    account: Option<Account>,
    pub picture: Option<Arc<Image>>,
    organizations: Vec<String>,
    repositories: Option<Arc<Vec<Repository>>>,
    /// Folders on this computer, by the full name of the repository.
    pub copies: BTreeMap<String, PathBuf>,
    pub problem: Option<String>,
    pub download: Option<Download>,
    signing: Option<Task<()>>,
    loading: Option<Task<()>>,
    git: Entity<Git>,
    _events: Subscription,
}

impl EventEmitter<GitHubEvent> for GitHub {}

fn server() -> (Server, String) {
    // Only for trying the app without the real GitHub.
    if cfg!(debug_assertions)
        && let Ok(address) = std::env::var("CLOVER_PRETENDED_GITHUB")
    {
        return (Server::pretended(&address), "pretended".into());
    }
    (Server::github(), CLIENT.into())
}

impl GitHub {
    /// `account` is who was signed in when the app was closed.
    pub fn new(
        git: Entity<Git>,
        account: Option<Account>,
        copies: BTreeMap<String, PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (server, client) = server();
        let keeper = Arc::new(Keeper::new(server, &client));
        // Git may have needed a new key.
        let events = cx.observe(&git, |this, _, cx| this.save_new_keys(cx));
        let mut this = Self {
            keeper,
            state: State::SignedOut,
            account: None,
            picture: None,
            organizations: Vec::new(),
            repositories: None,
            copies,
            problem: None,
            download: None,
            signing: None,
            loading: None,
            git,
            _events: events,
        };
        if let Some(account) = account {
            this.open_safe(account, cx);
        }
        // Git asks for a key from elsewhere, where the safe can't be read.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CHECK_KEYS).await;
                let Ok(renewing) = this.update(cx, |this, cx| this.renew_in_time(cx)) else {
                    return;
                };
                renewing.await;
            }
        })
        .detach();
        this
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    pub fn repositories(&self) -> Option<&Arc<Vec<Repository>>> {
        self.repositories.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    /// People can sign in with a code, and don't have to make a key.
    pub fn has_codes(&self) -> bool {
        !self.keeper.client.is_empty()
    }

    /// The account and the organizations, for a new repository.
    pub fn owners(&self) -> Vec<String> {
        let account = self.account.iter().map(|account| account.login.clone());
        account.chain(self.organizations.iter().cloned()).collect()
    }

    fn open_safe(&mut self, account: Account, cx: &mut Context<Self>) {
        self.state = State::Asking;
        let reading = cx.read_credentials(SAFE);
        self.signing = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            let _ = this.update(cx, |this, cx| {
                let keys = match found {
                    Ok(Some((_, bytes))) => serde_json::from_slice::<Keys>(&bytes).ok(),
                    Ok(None) => None,
                    Err(error) => {
                        eprintln!("The safe of the system can't be read: {error}");
                        None
                    }
                };
                match keys {
                    Some(keys) => this.welcome(account, keys, cx),
                    None => {
                        this.state = State::SignedOut;
                        cx.notify();
                    }
                }
            });
        }));
    }

    /// Takes the keys of the safe if another window of the app has renewed them there.
    fn read_safe_again(&self, cx: &mut Context<Self>) -> Task<()> {
        let Some(login) = self.account.as_ref().map(|account| account.login.clone()) else {
            return Task::ready(());
        };
        let keeper = self.keeper.clone();
        let reading = cx.read_credentials(SAFE);
        cx.background_executor().spawn(async move {
            if let Ok(Some((name, bytes))) = reading.await
                && name == login
                && let Ok(keys) = serde_json::from_slice(&bytes)
            {
                keeper.adopt(keys);
            }
        })
    }

    fn renew_in_time(&mut self, cx: &mut Context<Self>) -> Task<()> {
        if !self.keeper.needs_renewal() {
            return Task::ready(());
        }
        // Whoever needs the key next hears of a problem.
        let asking = self.ask(|keeper| keeper.key().map(|_| ()), cx);
        cx.background_executor().spawn(async move {
            let _ = asking.await;
        })
    }

    fn welcome(&mut self, account: Account, keys: Keys, cx: &mut Context<Self>) {
        self.keeper.put(Some(keys));
        self.state = State::SignedIn;
        self.problem = None;
        let door: Arc<dyn Door> = Arc::new(Entrance(self.keeper.clone()));
        self.git.update(cx, |git, _| git.set_door(Some(door)));
        self.load_picture(&account, cx);
        self.account = Some(account);
        cx.notify();
    }

    fn load_picture(&mut self, account: &Account, cx: &mut Context<Self>) {
        let (keeper, address) = (self.keeper.clone(), account.picture.clone());
        let work = cx.background_executor().spawn(async move {
            let separator = if address.contains('?') { '&' } else { '?' };
            let address = format!("{address}{separator}s=96");
            keeper.server.picture(&address)
        });
        cx.spawn(async move |this, cx| {
            // Without one, the panel shows the first letter.
            let Ok(bytes) = work.await else { return };
            let Some(format) = format_of(&bytes) else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.picture = Some(Arc::new(Image::from_bytes(format, bytes)));
                cx.notify();
            });
        })
        .detach();
    }

    /// Gets a code, and waits until the person typed it on GitHub's page.
    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        self.state = State::Asking;
        self.problem = None;
        cx.notify();
        let keeper = self.keeper.clone();
        self.signing = Some(cx.spawn(async move |this, cx| {
            let background = cx.background_executor().clone();
            let asked = keeper.clone();
            let code = background.spawn(async move { asked.server.new_code(&asked.client) });
            let mut code = match code.await {
                Ok(code) => code,
                Err(problem) => {
                    let _ = this.update(cx, |this, cx| this.stay_out(problem.to_string(), cx));
                    return;
                }
            };
            let shown = code.clone();
            let _ = this.update(cx, |this, cx| {
                this.state = State::Typing(shown);
                cx.notify();
            });
            let ends = now() + code.expires_in;
            let keys = loop {
                background.timer(code.pause()).await;
                let (asked, mut known) = (keeper.clone(), code.clone());
                let work = background.spawn(async move {
                    let answer = asked.server.was_typed(&asked.client, &mut known, now());
                    (answer, known)
                });
                let answer;
                (answer, code) = work.await;
                let trouble = match answer {
                    Ok(Answer::Yes(keys)) => break keys,
                    Ok(Answer::NotYet) if now() < ends => continue,
                    // The connection may come back.
                    Err(Problem::Offline(_)) if now() < ends => continue,
                    Ok(Answer::No) => t("Signing in was cancelled on GitHub.").to_owned(),
                    Ok(Answer::NotYet | Answer::TooLate) => {
                        t("The code is too old. Try again.").to_owned()
                    }
                    Err(problem) => problem.to_string(),
                };
                let _ = this.update(cx, |this, cx| this.stay_out(trouble, cx));
                return;
            };
            let _ = this.update(cx, |this, cx| this.use_keys(keys, cx));
        }));
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.signing = None;
        self.state = State::SignedOut;
        self.problem = None;
        cx.notify();
    }

    fn stay_out(&mut self, trouble: String, cx: &mut Context<Self>) {
        self.state = State::SignedOut;
        self.problem = Some(trouble);
        cx.notify();
    }

    /// Finds out whose keys they are, and signs in with them.
    pub fn use_keys(&mut self, keys: Keys, cx: &mut Context<Self>) {
        self.state = State::Asking;
        self.problem = None;
        cx.notify();
        let (keeper, key) = (self.keeper.clone(), keys.access());
        let work = cx
            .background_executor()
            .spawn(async move { keeper.server.account(&key) });
        self.signing = Some(cx.spawn(async move |this, cx| {
            let account = work.await;
            let _ = this.update(cx, |this, cx| match account {
                Ok(account) => {
                    this.save(&account.login, &keys, cx);
                    this.welcome(account, keys, cx);
                    this.load(cx);
                    cx.emit(GitHubEvent::Changed);
                }
                Err(Problem::Key) => this.stay_out(t("GitHub doesn't know this key.").into(), cx),
                Err(problem) => this.stay_out(problem.to_string(), cx),
            });
        }));
    }

    fn save(&self, login: &str, keys: &Keys, cx: &mut Context<Self>) {
        let bytes = serde_json::to_vec(keys).expect("keys are only words and numbers");
        let writing = cx.write_credentials(SAFE, login, &bytes);
        cx.spawn(async move |this, cx| {
            if let Err(error) = writing.await {
                eprintln!("The safe of the system can't be used: {error}");
                let words = t("Your computer has no safe place for the key of GitHub, so you stay signed in only until you close the app.");
                let _ = this.update(cx, |_, cx| cx.emit(GitHubEvent::Trouble(words.into())));
            }
        })
        .detach();
    }

    fn save_new_keys(&mut self, cx: &mut Context<Self>) {
        if let (Some(keys), Some(account)) = (self.keeper.new_keys(), &self.account) {
            let login = account.login.clone();
            self.save(&login, &keys, cx);
        }
    }

    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.keeper.put(None);
        self.git.update(cx, |git, _| git.set_door(None));
        (self.signing, self.loading) = (None, None);
        self.state = State::SignedOut;
        (self.account, self.picture, self.repositories) = (None, None, None);
        self.organizations.clear();
        self.problem = None;
        let deleting = cx.delete_credentials(SAFE);
        cx.spawn(async move |this, cx| {
            if let Err(error) = deleting.await {
                let words = t!(
                    "The key of GitHub is still in the safe of your system: {error}",
                    error
                );
                let _ = this.update(cx, |_, cx| cx.emit(GitHubEvent::Trouble(words)));
            }
        })
        .detach();
        cx.emit(GitHubEvent::Changed);
        cx.notify();
    }

    /// Asks GitHub something in the background, with a key that works.
    pub fn ask<T: Send + 'static>(
        &mut self,
        question: impl FnOnce(&Keeper) -> Result<T, Problem> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, Problem>> {
        let keeper = self.keeper.clone();
        let is_old = keeper.needs_renewal();
        let reading = is_old.then(|| self.read_safe_again(cx));
        let work = cx.background_executor().spawn(async move {
            if let Some(reading) = reading {
                reading.await;
            }
            question(&keeper)
        });
        cx.spawn(async move |this, cx| {
            let answer = work.await;
            let _ = this.update(cx, |this, cx| {
                this.save_new_keys(cx);
                if matches!(answer, Err(Problem::Key)) {
                    // Two windows can ask at the same moment. The next question works then.
                    this.read_safe_again(cx).detach();
                }
            });
            answer
        })
    }

    /// The same for what everybody may see, also without signing in.
    pub fn look<T: Send + 'static>(
        &mut self,
        question: impl FnOnce(&Server, Option<&Key>) -> Result<T, Problem> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, Problem>> {
        let is_in = self.state == State::SignedIn;
        self.ask(
            move |keeper| {
                let key = if is_in { Some(keeper.key()?) } else { None };
                question(&keeper.server, key.as_ref())
            },
            cx,
        )
    }

    /// The repository at GitHub that an address belongs to.
    pub fn repository_at(&self, address: &str) -> Option<String> {
        repository_of(address, self.keeper.server.site())
    }

    /// The page of a repository or of something in it.
    pub fn page_of(&self, path: &str) -> String {
        format!("{}/{path}", self.keeper.server.site())
    }

    /// Reads the list of repositories.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        let work = self.ask(
            |keeper| {
                let key = keeper.key()?;
                let found = keeper.server.repositories(&key)?;
                // A key that someone made may not be allowed to see them.
                let organizations = keeper.server.organizations(&key).unwrap_or_default();
                Ok((found, organizations))
            },
            cx,
        );
        self.loading = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = None;
                match found {
                    Ok((repositories, organizations)) => {
                        this.repositories = Some(Arc::new(repositories));
                        this.organizations = organizations;
                    }
                    Err(Problem::Key) => {
                        // Someone took the access back on GitHub's page.
                        this.sign_out(cx);
                        this.problem = Some(Problem::Key.to_string());
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Where a repository is on this computer.
    pub fn copy_of(&self, name: &str) -> Option<&Path> {
        self.copies.get(name).map(PathBuf::as_path)
    }

    /// Downloads a repository into a folder.
    pub fn download(
        &mut self,
        repository: &Repository,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), program::Problem>> {
        let (percent, stop) = (Arc::<AtomicU8>::default(), Arc::<AtomicBool>::default());
        self.download = Some(Download {
            name: repository.name.clone(),
            percent: percent.clone(),
            stop: stop.clone(),
        });
        cx.notify();
        let door = (self.state == State::SignedIn).then(|| Entrance(self.keeper.clone()));
        let (address, name) = (repository.address.clone(), repository.name.clone());
        let place = folder.clone();
        let work = cx.background_executor().spawn(async move {
            let git = program::find(&shelf())
                .ok_or_else(|| program::Problem::Refused(t("This computer has no Git.").into()))?;
            let door = door.as_ref().map(|door| door as &dyn Door);
            program::Repository::download(&git, &address, &place, door, &stop, &percent)
        });
        cx.spawn(async move |this, cx| {
            let blinking = this.update(cx, |_, cx| {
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
            drop(blinking);
            let _ = this.update(cx, |this, cx| {
                this.download = None;
                this.save_new_keys(cx);
                if result.is_ok() {
                    this.copies.insert(name, folder);
                    cx.emit(GitHubEvent::Changed);
                }
                cx.notify();
            });
            result
        })
    }

    pub fn stop_download(&mut self) {
        if let Some(download) = &self.download {
            download.stop.store(true, Ordering::Relaxed);
        }
    }
}

fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xff, 0xd8, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ImageFormat::Webp,
        _ => return None,
    })
}
