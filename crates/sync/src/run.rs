//! One sync: read GitHub, bring its changes here, then save ours there as one commit. It
//! can stop at any point without harm. What was already done looks like "both sides are
//! the same" the next time.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use clover_github::branch::{Change, Entry, Head, Trouble};
use clover_github::web::{Key, Problem, Server};
use clover_words::t;
use clover_workspace::history::History;
use serde_json::{Map, Value};

use crate::content::Hash;
use crate::folder::{self, Contents, Editor, contents_of, parents};
use crate::merge::{Step, plan};
use crate::settings::{self, PLACE, Shared};
use crate::state::{Known, State, Synced};
use crate::workspaces::{self, DESCRIPTION, Workspace, describe, new_folder, new_name};

const ATTEMPTS: usize = 4;
const DOWNLOADS: usize = 6;
const README: &str = "# Clover workspaces\n\nClover Notebook keeps your projects here. Each folder is one of them.\n";

/// What doesn't have to be read again a minute later.
#[derive(Default)]
pub struct Memory {
    head: Option<Head>,
    files: folder::Memory,
    /// Descriptions and settings, by their names in Git.
    texts: HashMap<String, Vec<u8>>,
}

/// A project in the repository that isn't on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    pub id: String,
    pub name: String,
    pub files: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Both {
    /// The file with the version of this computer.
    pub mine: PathBuf,
    /// The new one beside it with that of the other.
    pub theirs: PathBuf,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Files that are new, others or gone here.
    pub received: Vec<PathBuf>,
    pub sent: usize,
    pub both: Vec<Both>,
    /// The files with settings that changed here.
    pub settings: Vec<&'static str>,
    pub others: Vec<Other>,
    /// What stays only here or only there, by folder: too large, links, strange names.
    pub left_out: BTreeMap<PathBuf, Vec<String>>,
    /// Folders that weren't synced, and why.
    pub problems: Vec<(PathBuf, String)>,
}

pub struct Syncer<'a> {
    pub server: &'a Server,
    pub key: &'a Key,
    /// Such as `octocat/clover-workspaces`.
    pub repository: &'a str,
    pub history: &'a History,
    pub settings: &'a [Shared],
}

/// A folder with its counterpart in the repository.
struct Pair {
    /// In the state.
    index: usize,
    remote: Workspace,
    steps: BTreeMap<String, Step>,
    blocked: BTreeSet<String>,
}

impl Pair {
    /// Whether changing this path could touch something that has to stay.
    fn is_blocked(&self, path: &str) -> bool {
        is_blocked(path, &self.blocked)
    }
}

fn is_blocked(path: &str, blocked: &BTreeSet<String>) -> bool {
    let is_inside = |inner: &str, outer: &str| {
        let rest = inner.strip_prefix(outer);
        rest.is_some_and(|rest| rest.starts_with('/'))
    };
    blocked.contains(path)
        || parents(path).any(|parent| blocked.contains(parent))
        || blocked.iter().any(|it| is_inside(it, path))
}

/// What becomes true once the commit is there.
enum After {
    File(usize, String, Option<String>),
    Settings(&'static str, Value),
}

impl Syncer<'_> {
    /// `state` is worth saving also after a failure.
    pub fn sync(&self, state: &mut State, memory: &mut Memory) -> Result<Report, Trouble> {
        let mut report = Report::default();
        for attempt in 1.. {
            match self.once(state, memory, &mut report) {
                // Another computer was faster, so its changes come first.
                Err(Trouble::Moved) if attempt < ATTEMPTS => {}
                Err(trouble) => return Err(trouble),
                Ok(()) => break,
            }
        }
        Ok(report)
    }

    fn once(
        &self,
        state: &mut State,
        memory: &mut Memory,
        report: &mut Report,
    ) -> Result<(), Trouble> {
        report.problems.clear();
        report.left_out.clear();
        let known = memory.head.as_ref();
        let head = (self.server).private_head(self.repository, self.key, known, README)?;
        memory.head = Some(head.clone());
        let hash = Hash::of(&head.commit);
        let mut remotes = self.workspaces(&head, memory)?;
        let mut folders: BTreeSet<String> = BTreeSet::new();
        let mut pairs = Vec::new();
        for index in 0..state.folders.len() {
            let synced = &mut state.folders[index];
            let found = folder::read(&synced.folder, hash, &mut memory.files);
            let problem = match &found {
                Err(error) => Some(error.to_string()),
                // More likely a disk that isn't connected than someone who meant it.
                Ok(contents) if contents.files.is_empty() && !synced.files.is_empty() => Some(
                    t("This folder is empty now. Nothing was deleted on your other computers.")
                        .into(),
                ),
                Ok(_) => None,
            };
            let place = remotes.iter().position(|it| it.id == synced.id);
            let (Ok(contents), None) = (found, &problem) else {
                if let Some(place) = place {
                    remotes.swap_remove(place);
                }
                let why = problem.unwrap_or_default();
                report.problems.push((synced.folder.clone(), why));
                continue;
            };
            if synced.repository != head.repository {
                // What is known is about another repository.
                (synced.files, synced.folders) = Default::default();
                synced.repository = head.repository;
            }
            let place = place.or_else(|| {
                let is_same = |it: &Workspace| {
                    it.name == synced.name
                        && it.blocked.is_empty()
                        && it
                            .files
                            .iter()
                            .eq(contents.files.iter().map(|(path, it)| (path, &it.sha)))
                };
                synced
                    .id
                    .is_empty()
                    .then(|| remotes.iter().position(is_same))?
            });
            let remote = match place {
                Some(place) => remotes.swap_remove(place),
                // New, or its folder was deleted on GitHub, which never deletes one here.
                None => {
                    (synced.files, synced.folders) = Default::default();
                    let others = remotes.iter().map(|it| it.name.as_str());
                    let others =
                        others.chain(pairs.iter().map(|it: &Pair| it.remote.name.as_str()));
                    let name = new_name(&synced.name, others);
                    let taken = folders.iter().map(String::as_str);
                    let folder = new_folder(&name, &head.entries, taken);
                    folders.insert(folder.clone());
                    Workspace {
                        id: match synced.id.as_str() {
                            "" => new_id(&synced.folder, hash),
                            id => id.to_owned(),
                        },
                        folder,
                        name,
                        ..Workspace::default()
                    }
                }
            };
            synced.id.clone_from(&remote.id);
            synced.name.clone_from(&remote.name);
            let blocked: BTreeSet<_> = remote.blocked.union(&contents.left_out).cloned().collect();
            let mut steps = plan(&contents.files, &synced.files, &remote.files);
            steps.retain(|path, _| !is_blocked(path, &blocked));
            let strange = blocked
                .iter()
                .filter(|path| !path.split('/').any(folder::is_private));
            let strange: Vec<_> = strange.cloned().collect();
            if !strange.is_empty() {
                report.left_out.insert(synced.folder.clone(), strange);
            }
            pairs.push(Pair {
                index,
                remote,
                steps,
                blocked,
            });
        }
        report.others = remotes
            .iter()
            .map(|it| Other {
                id: it.id.clone(),
                name: it.name.clone(),
                files: it.files.len(),
            })
            .collect();

        // Everything is downloaded before anything changes.
        let wanted = pairs.iter().flat_map(|pair| {
            let is_wanted = |step: &Step| matches!(step, Step::Receive | Step::KeepBoth);
            let steps = pair.steps.iter().filter(move |(_, step)| is_wanted(step));
            steps.filter_map(|(path, _)| pair.remote.files.get(path).cloned())
        });
        let arrived = self.download(&head, wanted.collect())?;
        for pair in &pairs {
            let synced = &mut state.folders[pair.index];
            self.apply(pair, synced, &arrived, hash, report)
                .map_err(local)?;
        }

        let (mut changes, mut after) = (Vec::new(), Vec::new());
        let mut described = Vec::new();
        for pair in &pairs {
            let synced = &state.folders[pair.index];
            let now = folder::read(&synced.folder, hash, &mut memory.files).map_err(local)?;
            collect(pair, synced, &now, hash, &mut changes, &mut after).map_err(local)?;
            let empty: BTreeSet<String> = now.empty.union(&pair.remote.strange).cloned().collect();
            let text = describe(&pair.remote.id, &pair.remote.name, &empty);
            if pair.remote.description.as_deref() != Some(&hash.name(text.as_bytes())) {
                changes.push(Change {
                    path: format!("{}/{DESCRIPTION}", pair.remote.folder),
                    contents: Some(text.into_bytes()),
                    can_start: false,
                });
            }
            described.push((pair.index, now.empty));
        }
        if state.has_settings {
            for file in self.settings {
                self.join(
                    file,
                    state,
                    &head,
                    memory,
                    (&mut changes, &mut after),
                    report,
                )?;
            }
        }
        if !changes.is_empty() {
            let message = message(&changes);
            report.sent += changes.len();
            let count = changes.len();
            let name = |bytes: &[u8]| hash.name(bytes);
            let saved = self.server.commit(&head, changes, &message, name, self.key);
            memory.head = saved.as_ref().ok().cloned();
            if let Err(trouble) = saved {
                report.sent -= count;
                return Err(trouble);
            }
        }
        for it in after {
            match it {
                After::File(index, path, Some(sha)) => {
                    let (here, there) = (sha.clone(), sha);
                    state.folders[index]
                        .files
                        .insert(path, Known { here, there });
                }
                After::File(index, path, None) => {
                    state.folders[index].files.remove(&path);
                }
                After::Settings(name, value) => {
                    state.settings.insert(name.into(), value);
                }
            }
        }
        for (index, empty) in described {
            state.folders[index].folders = empty;
        }
        Ok(())
    }

    fn workspaces(&self, head: &Head, memory: &mut Memory) -> Result<Vec<Workspace>, Trouble> {
        let mut all: Vec<Workspace> = Vec::new();
        for (folder, entry) in workspaces::descriptions(&head.entries) {
            let text = self.text(head, entry, memory)?;
            // Going on would save this project a second time.
            let read = workspaces::read(folder, &text, &entry.sha, &head.entries);
            let read = read.ok_or_else(|| {
                Problem::Refused(t!("{file} has a form that this version of the app doesn't know. Look for an update, or restore that file.", file = entry.path))
            })?;
            // Someone copied the folder there. Only the first counts.
            if all.iter().all(|it| it.id != read.id) {
                all.push(read);
            }
        }
        Ok(all)
    }

    fn text(&self, head: &Head, entry: &Entry, memory: &mut Memory) -> Result<Vec<u8>, Trouble> {
        if let Some(known) = memory.texts.get(&entry.sha) {
            return Ok(known.clone());
        }
        let bytes = self.server.contents(head, &entry.sha, self.key)?;
        check(&bytes, &entry.sha)?;
        memory.texts.insert(entry.sha.clone(), bytes.clone());
        Ok(bytes)
    }

    fn download(
        &self,
        head: &Head,
        wanted: BTreeSet<String>,
    ) -> Result<HashMap<String, Vec<u8>>, Trouble> {
        let queue = Mutex::new(wanted.into_iter());
        let arrived = Mutex::new(HashMap::new());
        let failed = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..DOWNLOADS {
                scope.spawn(|| {
                    loop {
                        let next = queue.lock().expect("no thread fails").next();
                        let Some(sha) = next else { return };
                        if failed.lock().expect("no thread fails").is_some() {
                            return;
                        }
                        let bytes = self.server.contents(head, &sha, self.key);
                        let bytes = bytes.and_then(|bytes| check(&bytes, &sha).map(|()| bytes));
                        match bytes {
                            Ok(bytes) => {
                                arrived.lock().expect("no thread fails").insert(sha, bytes);
                            }
                            Err(problem) => {
                                *failed.lock().expect("no thread fails") = Some(problem);
                            }
                        }
                    }
                });
            }
        });
        match failed.into_inner().expect("no thread fails") {
            Some(problem) => Err(problem.into()),
            None => Ok(arrived.into_inner().expect("no thread fails")),
        }
    }

    /// Brings the changes of the others here.
    fn apply(
        &self,
        pair: &Pair,
        synced: &mut Synced,
        arrived: &HashMap<String, Vec<u8>>,
        hash: Hash,
        report: &mut Report,
    ) -> io::Result<()> {
        let root = synced.folder.clone();
        let editor = Editor {
            root: &root,
            hash,
            history: self.history,
        };
        let remote = &pair.remote;
        let place = |path: &str| path.split('/').fold(root.clone(), |all, it| all.join(it));
        let is_removal = |step: &&Step| **step == Step::Remove;
        let removals = pair.steps.iter().filter(|(_, step)| is_removal(step));
        let mut left = BTreeSet::new();
        // First, because a new file can have the name of a folder that goes.
        for (path, _) in removals {
            let expected = synced.files.get(path).map(|it| it.here.clone());
            if editor.remove(path, &expected.unwrap_or_default())? {
                synced.files.remove(path);
                report.received.push(place(path));
                left.extend(parents(path).map(str::to_owned));
            }
        }
        let gone = synced
            .folders
            .iter()
            .filter(|it| !remote.empty.contains(*it));
        left.extend(gone.cloned());
        let is_there = |folder: &String| {
            let inside = |path: &String| {
                path.strip_prefix(folder.as_str())
                    .is_some_and(|it| it.starts_with('/'))
            };
            remote.empty.contains(folder) || remote.files.keys().any(inside)
        };
        editor.tidy(left.into_iter().filter(|folder| !is_there(folder)));
        for (path, step) in &pair.steps {
            let theirs = remote.files.get(path);
            let settled = |here: String, there: &String| Known {
                here,
                there: there.clone(),
            };
            match (step, theirs) {
                (Step::Settle, Some(sha)) => {
                    synced.files.insert(path.clone(), settled(sha.clone(), sha));
                }
                (Step::Settle | Step::Send, None) => {
                    synced.files.remove(path);
                }
                (Step::Receive, Some(sha)) => {
                    let expected = synced.files.get(path).map(|it| it.here.clone());
                    // Deleted here and changed there.
                    let expected = expected.filter(|_| place(path).exists());
                    let starts = remote.starts.contains(path);
                    let here = editor.put(path, &arrived[sha], expected.as_deref(), starts)?;
                    if let Some(here) = here {
                        synced.files.insert(path.clone(), settled(here, sha));
                        report.received.push(place(path));
                    }
                }
                (Step::KeepBoth, Some(sha)) => {
                    let mine = place(path);
                    let bytes = crate::content::shared(&mine, arrived[sha].clone());
                    if bytes != contents_of(&root, path)? {
                        let copy = editor.free_copy(path);
                        let starts = remote.starts.contains(path);
                        editor.put(&copy, &arrived[sha], None, starts)?;
                        report.received.push(place(&copy));
                        report.both.push(Both {
                            mine,
                            theirs: place(&copy),
                        });
                        // The one here counts as changed, so it goes there now.
                        synced.files.insert(path.clone(), settled(sha.clone(), sha));
                    } else {
                        // The same notebook, only written in another way.
                        let here = hash.name(&bytes);
                        synced.files.insert(path.clone(), settled(here, sha));
                    }
                }
                _ => {}
            }
        }
        for folder in &remote.empty {
            if !synced.folders.contains(folder) && !pair.is_blocked(folder) {
                editor.add_folder(folder)?;
            }
        }
        Ok(())
    }

    fn join(
        &self,
        file: &Shared,
        state: &State,
        head: &Head,
        memory: &mut Memory,
        (changes, after): (&mut Vec<Change>, &mut Vec<After>),
        report: &mut Report,
    ) -> Result<(), Trouble> {
        let mistake = |report: &mut Report, whose: &str| {
            let words = t!("{whose} has a mistake, so it wasn't synced.", whose);
            report.problems.push((file.path.clone(), words));
        };
        let Some(raw) = file.read().map_err(local)? else {
            mistake(report, t("This file"));
            return Ok(());
        };
        let mine = file.shared(&raw);
        let path = format!("{PLACE}/{}", file.name);
        let entry = head.entries.iter().find(|entry| entry.path == path);
        let theirs = match entry {
            Some(entry) => match settings::parse(&self.text(head, entry, memory)?) {
                Some(theirs) => Some(file.shared(&theirs)),
                None => {
                    mistake(report, t("The one on GitHub"));
                    return Ok(());
                }
            },
            None => None,
        };
        let joined = match &theirs {
            Some(theirs) => {
                settings::join(&mine, state.settings.get(file.name), theirs, file.depth)
            }
            None => mine.clone(),
        };
        if joined != mine {
            if let Ok(bytes) = std::fs::read(&file.path) {
                self.history.keep(&file.path, &bytes).map_err(local)?;
            }
            file.write(&file.with(&raw, &joined)).map_err(local)?;
            report.settings.push(file.name);
        }
        let is_nothing = theirs.is_none() && joined == Value::Object(Map::new());
        if theirs.as_ref() != Some(&joined) && !is_nothing {
            changes.push(Change {
                path,
                contents: Some(settings::text(&joined).into_bytes()),
                can_start: false,
            });
        }
        after.push(After::Settings(file.name, joined));
        Ok(())
    }
}

/// What is new here. Where GitHub has something newer that isn't here yet, the next sync
/// decides.
fn collect(
    pair: &Pair,
    synced: &Synced,
    now: &Contents,
    hash: Hash,
    changes: &mut Vec<Change>,
    after: &mut Vec<After>,
) -> io::Result<()> {
    let remote = &pair.remote;
    let paths: BTreeSet<&String> = now.files.keys().chain(remote.files.keys()).collect();
    for path in paths {
        let known = synced.files.get(path);
        let (mine, theirs) = (now.files.get(path), remote.files.get(path));
        let is_news = known.map(|it| &it.there) != theirs;
        let is_old = known.map(|it| &it.here) == mine.map(|it| &it.sha);
        if is_news || is_old || pair.is_blocked(path) || is_blocked(path, &now.left_out) {
            continue;
        }
        let contents = match mine {
            Some(_) => Some(contents_of(&synced.folder, path)?),
            None => None,
        };
        let sha = contents.as_ref().map(|bytes| hash.name(bytes));
        after.push(After::File(pair.index, path.clone(), sha));
        changes.push(Change {
            path: format!("{}/{path}", remote.folder),
            contents,
            can_start: mine.is_some_and(|it| it.can_start),
        });
    }
    Ok(())
}

fn local(error: io::Error) -> Trouble {
    Trouble::Here(error.to_string())
}

/// A connection can break in the middle of a file.
fn check(bytes: &[u8], sha: &str) -> Result<(), Problem> {
    if Hash::of(sha).name(bytes) == sha {
        Ok(())
    } else {
        Err(Problem::Offline(t("a file arrived incomplete").into()))
    }
}

fn new_id(folder: &Path, hash: Hash) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or_default().as_nanos();
    let words = format!("{} {now} {}", folder.display(), std::process::id());
    hash.name(words.as_bytes())[..24].to_owned()
}

fn message(changes: &[Change]) -> String {
    let names = changes
        .iter()
        .map(|it| it.path.rsplit('/').next().unwrap_or(&it.path));
    let names: Vec<_> = names.filter(|name| *name != DESCRIPTION).collect();
    match names[..] {
        [] => "Update project details from Clover Notebook".into(),
        [name] => format!("Update {name} from Clover Notebook"),
        [first, ..] => format!(
            "Update {first} and {} more from Clover Notebook",
            names.len() - 1
        ),
    }
}
