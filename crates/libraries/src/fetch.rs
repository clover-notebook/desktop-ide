//! Gets the files of a library and checks that they are the right ones.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::pattern::any_fits;
use crate::recipe::{Recipe, Site, Source};
use crate::{Problem, Watch};

/// Files by their path in the library.
pub type Files = BTreeMap<String, Vec<u8>>;

/// More than any library of the catalog has, so that a wrong answer can't fill the
/// memory.
const MOST_BYTES: u64 = 400 << 20;
const AT_ONCE: usize = 6;
const TRIES: u32 = 5;

/// Puts the files of a library in `place`, unless they are there already.
pub fn fetch(recipe: &Recipe, place: &Path, watch: &Watch) -> Result<(), Problem> {
    if place.is_dir() {
        return Ok(());
    }
    let files = download(&recipe.source, watch)?;
    if fingerprint(&files) != recipe.source.fingerprint {
        return Err(Problem::Changed);
    }
    // The folder gets its name only once it is complete, so nobody finds half of it.
    let parent = place.parent().unwrap_or(place);
    fs::create_dir_all(parent)?;
    let folder = tempfile::tempdir_in(parent)?;
    let inside = folder.path().join("files");
    for (name, bytes) in &files {
        let path = inside.join(name);
        fs::create_dir_all(path.parent().unwrap_or(&inside))?;
        fs::write(path, bytes)?;
    }
    match fs::rename(&inside, place) {
        // Another window of the app was faster.
        Err(_) if place.is_dir() => Ok(()),
        result => Ok(result?),
    }
}

pub fn download(source: &Source, watch: &Watch) -> Result<Files, Problem> {
    let agent = clover_web::agent(true, None);
    let mut files = if source.files.is_empty() {
        archive(&agent, source, watch)?
    } else {
        one_by_one(&agent, source, watch)?
    };
    for (name, from) in &source.copies {
        let bytes = files.get(from).ok_or(Problem::Changed)?.clone();
        files.insert(name.clone(), bytes);
    }
    Ok(files)
}

fn archive(agent: &Agent, source: &Source, watch: &Watch) -> Result<Files, Problem> {
    let (repository, commit) = (&source.repository, &source.commit);
    let address = match source.site {
        Site::GitHub => format!("https://codeload.github.com/{repository}/tar.gz/{commit}"),
        Site::GitLab => {
            let name = repository.rsplit('/').next().unwrap_or(repository);
            format!("https://gitlab.com/{repository}/-/archive/{commit}/{name}-{commit}.tar.gz")
        }
    };
    patiently(watch, || {
        let body = ask(agent, &address)?;
        let reader = Counted {
            inner: body.take(MOST_BYTES),
            read: 0,
            size: source.size,
            watch,
        };
        unpack(reader, source).map_err(|error| match watch.is_stopped() {
            true => Problem::Stopped,
            false => Problem::Offline(error.to_string()),
        })
    })
}

fn unpack(reader: impl Read, source: &Source) -> io::Result<Files> {
    let mut files = Files::new();
    let mut left = MOST_BYTES;
    for entry in tar::Archive::new(GzDecoder::new(reader)).entries()? {
        let mut entry = entry?;
        // Links could lead out of the folder, and no library here needs one.
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Some(name) = inner_name(&entry.path()?) else {
            continue;
        };
        if !any_fits(&source.keep, &name) || any_fits(&source.leave_out, &name) {
            continue;
        }
        left = left
            .checked_sub(entry.size())
            .ok_or_else(|| io::Error::other("the library is too large"))?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        files.insert(name, bytes);
    }
    Ok(files)
}

/// The path without the folder around everything, if it stays inside.
fn inner_name(path: &Path) -> Option<String> {
    let mut parts = path.components();
    parts.next()?;
    let names = parts.map(|part| match part {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });
    let names: Vec<_> = names.collect::<Option<_>>()?;
    (!names.is_empty()).then(|| names.join("/"))
}

fn one_by_one(agent: &Agent, source: &Source, watch: &Watch) -> Result<Files, Problem> {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Ok(Files::new()));
    let get = || {
        while let Some(name) = source.files.get(next.fetch_add(1, Ordering::Relaxed)) {
            let address = format!(
                "https://raw.githubusercontent.com/{}/{}/{name}",
                source.repository, source.commit
            );
            let bytes = patiently(watch, || {
                let mut bytes = Vec::new();
                ask(agent, &address)?
                    .take(MOST_BYTES)
                    .read_to_end(&mut bytes)
                    .map_err(|error| Problem::Offline(error.to_string()))?;
                Ok(bytes)
            });
            let mut found = found.lock().expect("no thread fails");
            match (bytes, &mut *found) {
                (Ok(bytes), Ok(files)) => {
                    files.insert(name.clone(), bytes);
                    let read: usize = files.values().map(Vec::len).sum();
                    watch.downloaded(read as u64, source.size);
                }
                (Err(problem), Ok(_)) => *found = Err(problem),
                (_, Err(_)) => return,
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(source.files.len()) {
            scope.spawn(get);
        }
    });
    found.into_inner().expect("no thread fails")
}

/// Servers have bad moments, mostly with many questions at once.
fn patiently<T>(watch: &Watch, work: impl Fn() -> Result<T, Problem>) -> Result<T, Problem> {
    let mut tries = 0;
    loop {
        if watch.is_stopped() {
            return Err(Problem::Stopped);
        }
        tries += 1;
        match work() {
            Err(Problem::Offline(_)) if tries < TRIES => {
                thread::sleep(Duration::from_millis(300) * 2_u32.pow(tries));
            }
            result => return result,
        }
    }
}

fn ask(agent: &Agent, address: &str) -> Result<impl Read, Problem> {
    let answer = agent
        .get(address)
        .call()
        .map_err(|error| Problem::Offline(error.to_string()))?;
    let status = answer.status().as_u16();
    match status {
        200 => Ok(answer.into_body().into_reader()),
        404 => Err(Problem::Gone),
        _ => Err(Problem::Offline(format!("the server says {status}"))),
    }
}

/// Tells how far a download is, and ends it when someone stops it.
struct Counted<'a, R> {
    inner: R,
    read: u64,
    size: u64,
    watch: &'a Watch,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.watch.is_stopped() {
            return Err(io::Error::other("stopped"));
        }
        let count = self.inner.read(buffer)?;
        self.read += count as u64;
        self.watch.downloaded(self.read, self.size);
        Ok(count)
    }
}

/// Stands for the names and contents of all files. The archives themselves can
/// change: servers pack them again from time to time.
pub fn fingerprint(files: &Files) -> String {
    let mut all = Sha256::new();
    for (name, bytes) in files {
        all.update(name.as_bytes());
        all.update([0]);
        all.update(Sha256::digest(bytes));
    }
    all.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Files of a library that fit patterns, relative to its folder.
pub fn matching(folder: &Path, patterns: &[String]) -> io::Result<Vec<PathBuf>> {
    let mut found = BTreeSet::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(open) = folders.pop() {
        for entry in fs::read_dir(&open)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                folders.push(path);
                continue;
            }
            let inside = path.strip_prefix(folder).expect("it is inside");
            let parts: Vec<_> = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            if any_fits(patterns, &parts.join("/")) {
                found.insert(inside.to_owned());
            }
        }
    }
    Ok(found.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_the_folder() {
        let name = |path: &str| inner_name(Path::new(path));
        assert_eq!(name("raylib-1/src/a.c").as_deref(), Some("src/a.c"));
        assert_eq!(name("raylib-1/../../a.c"), None);
        assert_eq!(name("raylib-1"), None);
    }

    #[test]
    fn a_fingerprint_knows_names_and_contents() {
        let files = |name: &str, text: &str| Files::from([(name.into(), text.into())]);
        let one = fingerprint(&files("a.c", "int a;"));
        assert_eq!(one, fingerprint(&files("a.c", "int a;")));
        assert_ne!(one, fingerprint(&files("a.c", "int b;")));
        assert_ne!(one, fingerprint(&files("b.c", "int a;")));
        assert_eq!(one.len(), 64);
    }
}
