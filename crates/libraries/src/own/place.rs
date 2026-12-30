//! Where the files of an own library come from: a folder, a ZIP file or GitHub.

use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clover_web::Failure;
use clover_words::{msg, t};
use serde::{Deserialize, Serialize};

use super::read::{is_never_part, may_belong};
use crate::fetch::{Files, unpack};
use crate::{Problem, Watch};

const MOST_FILES: usize = 5000;
const MOST_BYTES: u64 = 64 << 20;
/// Someone can choose a folder with everything they have.
const MOST_NAMES: usize = 200_000;

const TOO_LARGE: &str = msg(
    "This is too large for one library. Clover Notebook takes up to 5,000 files of code and 64 MB. Choose the folder of the library itself.",
);

fn too_large() -> io::Error {
    io::Error::other(t(TOO_LARGE))
}

/// Lets us into the repositories that only some people may see.
#[derive(Clone)]
pub struct Door {
    /// Where GitHub answers programs, such as `https://api.github.com`.
    pub api: String,
    pub key: String,
}

/// The key never shows up in messages.
impl fmt::Debug for Door {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "Door({})", self.api)
    }
}

/// A repository on GitHub, or one folder of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// Such as `DaveGamble/cJSON`.
    pub repository: String,
    /// Without one, the main branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
}

impl Origin {
    /// Reads a name such as `DaveGamble/cJSON`, or the address of its page. That can lead
    /// to a branch and to a folder too.
    pub fn read(words: &str) -> Option<Self> {
        let words = words.trim().trim_end_matches('/');
        let words = words.split(['?', '#']).next()?;
        let path = ["https://", "http://"]
            .iter()
            .find_map(|start| words.strip_prefix(start))
            .unwrap_or(words);
        let path = path.strip_prefix("www.").unwrap_or(path);
        let path = path.strip_prefix("github.com/").unwrap_or(path);
        let mut parts = path.split('/');
        let (owner, name) = (parts.next()?, parts.next()?);
        let name = name.strip_suffix(".git").unwrap_or(name);
        let is_name = |part: &str| {
            let is_kept = |sign: char| sign.is_ascii_alphanumeric() || "-_.".contains(sign);
            !part.is_empty() && !part.starts_with('.') && part.chars().all(is_kept)
        };
        if !is_name(owner) || !is_name(name) || owner.contains('.') {
            return None;
        }
        let (branch, folder) = match parts.next() {
            None => (None, String::new()),
            Some("tree" | "blob") => {
                let branch = parts.next().filter(|branch| is_name(branch))?;
                (Some(branch.to_owned()), parts.collect::<Vec<_>>().join("/"))
            }
            Some(_) => return None,
        };
        Some(Self {
            repository: format!("{owner}/{name}"),
            branch,
            folder,
        })
    }

    /// The name for a library that doesn't say its own.
    pub fn name(&self) -> &str {
        let path = match self.folder.as_str() {
            "" => &self.repository,
            folder => folder,
        };
        path.rsplit('/').next().unwrap_or(path)
    }

    pub fn page(&self) -> String {
        let mut page = format!("https://github.com/{}", self.repository);
        if let Some(branch) = &self.branch {
            page = format!("{page}/tree/{branch}/{}", self.folder);
        }
        page
    }

    /// Everybody may see most of them, so nobody has to say who they are. Only for the
    /// others the door is needed.
    pub fn download(&self, door: Option<&Door>, watch: &Watch) -> Result<Files, Problem> {
        // Only a server that pretends to be GitHub, to try the app, has no certificate.
        let is_real = door.is_none_or(|door| door.api.starts_with("https://"));
        let agent = clover_web::agent(is_real, None);
        self.download_from("https://codeload.github.com", door, &agent, watch)
    }

    fn download_from(
        &self,
        public: &str,
        door: Option<&Door>,
        agent: &clover_web::Agent,
        watch: &Watch,
    ) -> Result<Files, Problem> {
        let repository = &self.repository;
        let version = self.branch.as_deref().unwrap_or("HEAD");
        let address = format!("{public}/{repository}/tar.gz/{version}");
        let files = match (self.fetch(agent, &address, None, watch), door) {
            (Err(Failure::Gone), Some(door)) => {
                let address = format!("{}/repos/{repository}/tarball/{version}", door.api);
                self.fetch(agent, &address, Some(&door.key), watch)
            }
            (files, _) => files,
        };
        let files = files.map_err(|failure| match failure {
            Failure::Gone => Problem::Hidden {
                repository: repository.clone(),
                is_signed_in: door.is_some(),
            },
            failure => failure.into(),
        })?;
        checked(files)
    }

    fn fetch(
        &self,
        agent: &clover_web::Agent,
        address: &str,
        key: Option<&str>,
        watch: &Watch,
    ) -> Result<Files, Failure> {
        let is_wanted = |path: &str| {
            let inside = match self.folder.as_str() {
                "" => Some(path),
                folder => path
                    .strip_prefix(folder)
                    .and_then(|rest| rest.strip_prefix('/')),
            };
            inside.is_some_and(is_wanted)
        };
        let take = |body: &mut dyn Read| unpack(body, MOST_BYTES, is_wanted);
        // GitHub doesn't say how large it is before.
        let on_bytes = |read, _| watch.downloaded(read, 0);
        clover_web::download_with_key(agent, address, key, watch.stopping(), on_bytes, take)
    }
}

fn checked(files: Files) -> Result<Files, Problem> {
    let size: usize = files.values().map(Vec::len).sum();
    match files.len() > MOST_FILES || size as u64 > MOST_BYTES {
        true => Err(too_large().into()),
        false => Ok(files),
    }
}

fn is_wanted(path: &str) -> bool {
    // Archives put everything in one folder, whose name says nothing.
    let inside = path.split_once('/').map_or("", |(_, inside)| inside);
    let mut folders = inside.split('/').rev().skip(1);
    may_belong(path) && !folders.any(is_never_part)
}

pub fn unzip(path: &Path) -> Result<Files, Problem> {
    let damaged = |_| io::Error::other(t("This ZIP file can't be read. It may be damaged."));
    if fs::metadata(path)?.len() > 4 * MOST_BYTES {
        return Err(too_large().into());
    }
    let archive = fs::read(path)?;
    let mut count = 0;
    let wanted = clover_workspace::zip::unzip(&archive, |name| {
        // Some programs for Windows write these.
        let name = name.replace('\\', "/");
        let stays = name
            .split('/')
            .all(|part| part != ".." && !part.contains(':'));
        let is_ours = stays && !name.starts_with('/') && is_wanted(&name);
        count += usize::from(is_ours);
        (is_ours && count <= MOST_FILES).then_some(name)
    });
    if count > MOST_FILES {
        return Err(too_large().into());
    }
    checked(wanted.map_err(damaged)?.into_iter().collect())
}

/// One file that may belong to a library, and what tells whether it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// With `/`, from the folder that was chosen.
    pub name: String,
    pub path: PathBuf,
    pub stamp: (Option<SystemTime>, u64),
}

pub fn list(folder: &Path) -> io::Result<Vec<Found>> {
    let mut found = Vec::new();
    let mut names = 0;
    let mut size = 0;
    let mut open = vec![(folder.to_owned(), String::new())];
    while let Some((folder, start)) = open.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            names += 1;
            if names > MOST_NAMES {
                return Err(too_large());
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let whole = format!("{start}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !is_never_part(&name) {
                    open.push((entry.path(), whole + "/"));
                }
            } else if kind.is_file() && may_belong(&whole) {
                let facts = entry.metadata()?;
                size += facts.len();
                found.push(Found {
                    name: whole,
                    path: entry.path(),
                    stamp: (facts.modified().ok(), facts.len()),
                });
                if found.len() > MOST_FILES || size > MOST_BYTES {
                    return Err(too_large());
                }
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// Writes the files into a new folder, or into the place of an older version. That one
/// stays until the new one is complete.
pub fn put(files: &Files, place: &Path) -> io::Result<()> {
    let parent = place.parent().unwrap_or(place);
    fs::create_dir_all(parent)?;
    let work = tempfile::tempdir_in(parent)?;
    let new = work.path().join("new");
    fs::create_dir(&new)?;
    for (name, bytes) in files {
        let path = new.join(name);
        fs::create_dir_all(path.parent().unwrap_or(&new))?;
        fs::write(path, bytes)?;
    }
    let old = work.path().join("old");
    let had_one = place.is_dir();
    if had_one {
        fs::rename(place, &old)?;
    }
    fs::rename(&new, place).inspect_err(|_| {
        if had_one {
            let _ = fs::rename(&old, place);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// Has nothing for everybody, and one archive for who shows the key.
    fn pretended_github(questions: usize) -> String {
        let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for name in ["ada-list-1a2b/list.h", "ada-list-1a2b/deep/tree.h"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(9);
            header.set_mode(0o644);
            header.set_cksum();
            archive
                .append_data(&mut header, name, &b"int one;\n"[..])
                .unwrap();
        }
        let archive = archive.into_inner().unwrap().finish().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for _ in 0..questions {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let lines = lines.map(Result::unwrap);
                let asked: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let has_key = asked.iter().any(|line| line.ends_with("Bearer secret"));
                let is_public = asked[0].contains(" /ada/list/tar.gz/");
                assert_eq!(has_key, !is_public, "{asked:?}");
                let is_there = asked[0].starts_with("GET /repos/ada/list/tarball/HEAD ");
                let (status, body) = if is_there {
                    ("200 OK", &archive[..])
                } else {
                    ("404 Not Found", &[][..])
                };
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n"
                )
                .unwrap();
                stream.write_all(body).unwrap();
            }
        });
        address
    }

    #[test]
    fn a_private_repository_needs_the_key() {
        let address = pretended_github(5);
        let agent = clover_web::agent(false, None);
        let watch = Watch::default();
        let door = Door {
            api: address.clone(),
            key: "secret".into(),
        };
        assert!(!format!("{door:?}").contains("secret"));
        let get = |words: &str, door: Option<&Door>| {
            let origin = Origin::read(words).unwrap();
            origin.download_from(&address, door, &agent, &watch)
        };
        let files = get("ada/list", Some(&door)).unwrap();
        let names: Vec<_> = files.keys().map(String::as_str).collect();
        assert_eq!(names, ["deep/tree.h", "list.h"]);

        let problem = get("ada/list", None).unwrap_err().to_string();
        assert!(problem.contains("sign in"), "{problem}");
        let other = get("github.com/ada/list/tree/other", Some(&door));
        let problem = other.unwrap_err().to_string();
        assert!(problem.contains("your account"), "{problem}");
    }

    #[test]
    fn reads_names_and_addresses() {
        let origin = |words: &str| {
            let origin = Origin::read(words)?;
            Some((origin.repository, origin.branch, origin.folder))
        };
        let simple = Some(("DaveGamble/cJSON".to_owned(), None, String::new()));
        for words in [
            "DaveGamble/cJSON",
            " https://github.com/DaveGamble/cJSON/ ",
            "github.com/DaveGamble/cJSON.git",
            "https://www.github.com/DaveGamble/cJSON?tab=readme#use",
        ] {
            assert_eq!(origin(words), simple, "{words}");
        }
        let link = "https://github.com/clover-notebook/website-ide/tree/main/examples/library";
        let inner = Origin::read(link).unwrap();
        assert_eq!(inner.branch.as_deref(), Some("main"));
        assert_eq!(
            (inner.folder.as_str(), inner.name()),
            ("examples/library", "library")
        );
        assert_eq!(inner.page(), link);
        for words in [
            "cJSON",
            "",
            "a/b/issues",
            "https://gitlab.com/a/b",
            "a/..",
            "a b/c",
        ] {
            assert_eq!(origin(words), None, "{words}");
        }
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("été");
        let files = |name: &str| Files::from([(name.to_owned(), b"int a;".to_vec())]);
        put(&files("src/old.c"), &place).unwrap();
        put(&files("src/new.c"), &place).unwrap();
        let names: Vec<_> = list(&place)
            .unwrap()
            .into_iter()
            .map(|it| it.name)
            .collect();
        assert_eq!(names, ["src/new.c"]);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
