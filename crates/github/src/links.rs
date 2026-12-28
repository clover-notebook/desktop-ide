//! Links that open code. The web IDE reads and makes the same ones, with everything
//! after the "#", which browsers never send to a server:
//!
//! - `#repo=owner/name&branch=main&file=src/main.c`, a repository on GitHub
//! - `#name=plot.c&code=<UTF-8 as base64url>`, one file
//!
//! With `clover-notebook://open` before the "#", a browser gives them to this app.
//!
//! Addresses of GitHub are understood too. Anyone can write a link, so it can't say
//! anything about whether its code is safe.

use std::collections::HashMap;

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use url::Url;
use url::form_urlencoded::parse;

use crate::repositories::is_full_name;
use crate::topics::{Id, Kind, repository_of};

const SITE: &str = "https://github.com";
const WEB_IDE: &str = "https://ide.clover-notebook.net/";
/// The installers tell the system that the app opens addresses that start with it.
const APP: &str = "clover-notebook:";
/// Chats and mail programs cut longer ones.
const LONGEST: usize = 8000;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Repository {
        /// Such as `ada/engine`.
        name: String,
        place: Place,
    },
    File {
        name: String,
        text: String,
    },
    Topic(Id, Kind),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// It leads somewhere else.
    Unknown,
    /// A part of it is missing, as after a chat cut it.
    Damaged,
}

/// Where in a repository a link leads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// What can be meant. In an address of GitHub, nothing tells where the name of a
    /// branch such as `fix/names` ends and the path of a file begins.
    choices: Vec<Choice>,
    pub line: Option<u32>,
}

/// A branch, or nothing for the usual one, and a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub branch: Option<String>,
    pub file: Option<String>,
}

impl Place {
    /// What is meant, now that the branches and files are known. The branch can also
    /// be a tag or a commit, which is no branch. Then the file tells.
    pub fn settle(
        &self,
        is_branch: impl Fn(&str) -> bool,
        is_file: impl Fn(&str) -> bool,
    ) -> Choice {
        let mut choices = self.choices.iter();
        let known = choices.clone().find(|choice| {
            let branch = choice.branch.as_deref();
            branch.is_none_or(&is_branch)
        });
        let known = known
            .or_else(|| choices.find(|choice| choice.file.as_deref().is_some_and(&is_file)))
            .or(self.choices.first());
        known.cloned().unwrap_or_default()
    }

    /// The parts after `tree/` or `blob/` in an address of GitHub.
    fn in_address(parts: &[String], line: Option<u32>) -> Self {
        let choices = (1..=parts.len()).map(|length| {
            let (branch, file) = parts.split_at(length);
            Choice {
                branch: Some(branch.join("/")),
                file: Some(file.join("/")).filter(|file| !file.is_empty()),
            }
        });
        Self {
            choices: choices.collect(),
            line,
        }
    }
}

/// Whether the system gave the app this address because it is one of its own. Systems
/// may write it in capitals.
pub fn is_for_app(words: &str) -> bool {
    let start = words.get(..APP.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(APP))
}

pub fn read(words: &str) -> Result<Link, Problem> {
    // Chats put brackets around some addresses.
    let words = words.trim().trim_matches(['<', '>']);
    // `localhost` and copies of the web IDE elsewhere have the same links.
    if let Some((_, hash)) = words.split_once('#')
        && let Some(link) = read_hash(hash)
    {
        return link;
    }
    if let Some(name) = repository_of(words, SITE) {
        let place = Place::default();
        return Ok(Link::Repository { name, place });
    }
    if is_full_name(words) {
        return Ok(Link::Repository {
            name: words.to_owned(),
            place: Place::default(),
        });
    }
    let whole = match words.contains("://") {
        true => words.to_owned(),
        false => format!("https://{words}"),
    };
    let address = Url::parse(&whole).map_err(|_| Problem::Unknown)?;
    if !matches!(address.host_str(), Some("github.com" | "www.github.com")) {
        return Err(Problem::Unknown);
    }
    read_page(&address)
}

fn read_page(address: &Url) -> Result<Link, Problem> {
    let parts: Option<Vec<String>> = address
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .map(decoded)
        .collect();
    let parts = parts.ok_or(Problem::Damaged)?;
    let [owner, name, rest @ ..] = &parts[..] else {
        return Err(Problem::Unknown);
    };
    let name = format!("{owner}/{}", name.strip_suffix(".git").unwrap_or(name));
    if !is_full_name(&name) {
        return Err(Problem::Unknown);
    }
    let kind = rest.first().map(String::as_str);
    match (kind, rest.get(1..).unwrap_or_default()) {
        (Some(kind @ ("pull" | "issues")), [number, ..]) => {
            let number = number.parse().map_err(|_| Problem::Unknown)?;
            let kind = match kind {
                "pull" => Kind::Pull,
                _ => Kind::Issue,
            };
            let id = Id {
                repository: name,
                number,
            };
            Ok(Link::Topic(id, kind))
        }
        (Some("tree" | "blob"), parts) if !parts.is_empty() => {
            if !parts.iter().all(|part| is_part(part)) {
                return Err(Problem::Damaged);
            }
            // Such as `L12` or `L12-L20`.
            let line = address.fragment().and_then(|words| {
                let words = words.strip_prefix('L')?;
                let end = words.find(|letter: char| !letter.is_ascii_digit());
                words[..end.unwrap_or(words.len())].parse().ok()
            });
            let place = Place::in_address(parts, line);
            Ok(Link::Repository { name, place })
        }
        _ => Ok(Link::Repository {
            name,
            place: Place::default(),
        }),
    }
}

/// Nothing if this isn't one of our links at all.
fn read_hash(hash: &str) -> Option<Result<Link, Problem>> {
    let values: HashMap<_, _> = parse(hash.as_bytes()).into_owned().collect();
    let value = |name: &str| values.get(name).filter(|value| !value.is_empty()).cloned();
    if let Some(repository) = values.get("repo") {
        let (branch, file) = (value("branch"), value("file"));
        let is_whole = |path: &Option<String>| {
            let path = path.as_deref();
            path.is_none_or(|path| path.split('/').all(is_part))
        };
        if !is_full_name(repository) || !is_whole(&branch) || !is_whole(&file) {
            return Some(Err(Problem::Damaged));
        }
        return Some(Ok(Link::Repository {
            name: repository.clone(),
            place: Place {
                choices: vec![Choice { branch, file }],
                line: None,
            },
        }));
    }
    let code = values.get("code")?;
    let text = BASE64.decode(code).ok();
    let text = text.and_then(|bytes| String::from_utf8(bytes).ok());
    Some(match (value("name"), text) {
        (Some(name), Some(text)) => Ok(Link::File { name, text }),
        _ => Err(Problem::Damaged),
    })
}

/// Parts such as `..` would lead out of the repository, or to something else than a
/// branch. A backslash separates folders on Windows, and a colon follows a drive.
fn is_part(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.contains(['\\', ':', '\0'])
}

fn decoded(part: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = part.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

/// Brackets are written as numbers too, because chats often leave one at the end out
/// of the link.
fn encoded(words: &str) -> String {
    let mut link = String::new();
    for byte in words.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                link.push(byte.into());
            }
            byte => link += &format!("%{byte:02X}"),
        }
    }
    link
}

/// Opens a file of a repository in Clover Notebook.
pub fn to_file(repository: &str, branch: &str, file: &str) -> String {
    let (branch, file) = (encoded(branch), encoded(file));
    format!("{WEB_IDE}#repo={repository}&branch={branch}&file={file}")
}

/// Opens this text in Clover Notebook. Nothing if the link would be too long.
pub fn to_text(name: &str, text: &str) -> Option<String> {
    let (name, code) = (encoded(name), BASE64.encode(text));
    let link = format!("{WEB_IDE}#name={name}&code={code}");
    (link.len() <= LONGEST).then_some(link)
}

/// A file on GitHub, or some of its lines. With the number of a commit, the page
/// always shows the same.
pub fn to_page(repository: &str, commit: &str, file: &str, lines: Option<(u32, u32)>) -> String {
    let (commit, file) = (encoded(commit), encoded(file));
    let lines = match lines {
        None => String::new(),
        Some((first, last)) if first == last => format!("#L{first}"),
        Some((first, last)) => format!("#L{first}-L{last}"),
    };
    format!("{SITE}/{repository}/blob/{commit}/{file}{lines}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(words: &str, branches: &[&str]) -> (Option<String>, Option<String>, Option<u32>) {
        let Ok(Link::Repository { name, place }) = read(words) else {
            panic!("{words}");
        };
        assert_eq!(name, "ada/engine", "{words}");
        let is_file = |file: &str| ["src/my list.c", "src/a b.c"].contains(&file);
        let choice = place.settle(|branch| branches.contains(&branch), is_file);
        (choice.branch, choice.file, place.line)
    }

    fn some(words: &str) -> Option<String> {
        Some(words.to_owned())
    }

    #[test]
    fn reads_repositories() {
        for words in [
            "ada/engine",
            "github.com/ada/engine",
            " https://github.com/ada/engine/ ",
            "<https://github.com/ada/engine.git>",
            "git@github.com:ada/engine.git",
            "https://github.com/ada/engine?tab=readme-ov-file#readme",
            "https://github.com/ada/engine/releases",
            "https://ide.clover-notebook.net/#repo=ada/engine",
            "http://localhost:5173/?lang=fr#repo=ada%2Fengine",
            "clover-notebook://open#repo=ada/engine",
            "clover-notebook://open/#repo=ada/engine",
        ] {
            assert_eq!(place(words, &["main"]), (None, None, None), "{words}");
        }
    }

    #[test]
    fn reads_places_in_repositories() {
        let link =
            "https://ide.clover-notebook.net/#repo=ada/engine&branch=fix/a&file=src/my+l%C3%A9.c";
        let (branch, file) = (some("fix/a"), some("src/my lé.c"));
        assert_eq!(place(link, &[]), (branch, file, None));

        let link = "https://github.com/ada/engine/blob/fix/names/src/my%20list.c#L12-L20";
        let file = some("src/my list.c");
        assert_eq!(
            place(link, &["main", "fix/names"]),
            (some("fix/names"), file, Some(12))
        );
        // A tag is no branch, but its file is there.
        assert_eq!(
            place(link, &["main"]),
            (some("fix/names"), some("src/my list.c"), Some(12))
        );
        let link = "https://github.com/ada/engine/blob/v1.0/gone.c";
        assert_eq!(place(link, &["main"]), (some("v1.0"), some("gone.c"), None));
        let link = "https://github.com/ada/engine/tree/fix/names";
        assert_eq!(place(link, &["fix/names"]), (some("fix/names"), None, None));
    }

    #[test]
    fn reads_topics() {
        let id = |number| Id {
            repository: "ada/engine".into(),
            number,
        };
        assert_eq!(
            read("https://github.com/ada/engine/pull/12/files"),
            Ok(Link::Topic(id(12), Kind::Pull))
        );
        assert_eq!(
            read("https://github.com/ada/engine/issues/7#issuecomment-1"),
            Ok(Link::Topic(id(7), Kind::Issue))
        );
    }

    #[test]
    fn knows_addresses_of_the_app() {
        assert!(is_for_app("clover-notebook://open#repo=ada/engine"));
        assert!(is_for_app("CLOVER-NOTEBOOK://OPEN/"));
        for words in ["", "clover", "clover-notebook", "/a/clover-notebook:", "é:"] {
            assert!(!is_for_app(words), "{words}");
        }
    }

    #[test]
    fn refuses_what_is_no_link() {
        for words in [
            "",
            "hello",
            "https://example.com/ada/engine",
            "https://github.com.evil.net/ada/engine",
            "https://github.com/ada",
            "file:///etc/passwd",
            "clover-notebook://open",
        ] {
            assert_eq!(read(words), Err(Problem::Unknown), "{words}");
        }
        for hash in [
            "repo=ada",
            "repo=../engine",
            "repo=ada/engine&branch=../../pull/1",
            "repo=ada/engine&file=../../.bashrc",
            "repo=ada/engine&file=C:%5CWindows",
            "repo=ada/engine&file=/etc/passwd",
            "code=aGk",
            "name=a.c&code=%%%",
            "name=a.c&code=_w",
        ] {
            let link = format!("https://ide.clover-notebook.net/#{hash}");
            assert_eq!(read(&link), Err(Problem::Damaged), "{hash}");
        }
        let link = "https://github.com/ada/engine/blob/main/%2e%2e/%2e%2e/a";
        assert!(!matches!(read(link), Ok(Link::Repository { place, .. })
            if place.settle(|_| true, |_| true).file.is_some_and(|file| file.contains(".."))));
    }

    #[test]
    fn makes_links_that_it_reads() {
        let link = to_file("ada/engine", "fix/a&b", "src/été (1).c");
        assert_eq!(
            link,
            "https://ide.clover-notebook.net/#repo=ada/engine&branch=fix/a%26b&file=src/%C3%A9t%C3%A9%20%281%29.c"
        );
        assert_eq!(
            place(&link, &[]),
            (some("fix/a&b"), some("src/été (1).c"), None)
        );

        let text = "// été ☘\r\nint main(void) { return 0; }\n";
        let link = to_text("my file.c", text).unwrap();
        let file = Link::File {
            name: "my file.c".into(),
            text: text.into(),
        };
        assert_eq!(read(&link), Ok(file));
        assert_eq!(to_text("a.c", &"x".repeat(LONGEST)), None);

        let link = to_page("ada/engine", "0f3a", "src/a b.c", Some((3, 9)));
        assert_eq!(
            link,
            "https://github.com/ada/engine/blob/0f3a/src/a%20b.c#L3-L9"
        );
        assert_eq!(
            place(&link, &["main"]),
            (some("0f3a"), some("src/a b.c"), Some(3))
        );
    }
}
