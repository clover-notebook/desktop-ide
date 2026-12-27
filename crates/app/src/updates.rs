//! Asks GitHub whether there is a newer version. Nothing is downloaded or
//! installed, and the question says nothing about the user.

use std::fmt;

use clover_github::web::Server;
use serde::{Deserialize, Serialize};

const RELEASES: &str = "/repos/clover-notebook/desktop-ide/releases?per_page=20";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(u32, u32, u32);

impl fmt::Display for Version {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        write!(out, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Version {
    /// This app.
    pub fn ours() -> Self {
        Self::read(env!("CARGO_PKG_VERSION")).expect("Cargo checks the version")
    }

    /// Reads tags such as `v0.2.0` and leaves everything else alone.
    fn read(tag: &str) -> Option<Self> {
        let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
        let mut part = || parts.next()?.parse().ok();
        let version = Self(part()?, part()?, part()?);
        parts.next().is_none().then_some(version)
    }

    pub fn page(self) -> String {
        format!("https://github.com/clover-notebook/desktop-ide/releases/tag/v{self}")
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
}

fn newest_of(releases: Vec<Release>) -> Option<Version> {
    let published = releases.into_iter().filter(|release| !release.draft);
    published
        .filter_map(|release| Version::read(&release.tag_name))
        .max()
}

/// The newest version, or nothing before the first one is published.
pub fn newest() -> Result<Option<Version>, String> {
    let releases = Server::github()
        .get(RELEASES, None)
        .map_err(|problem| problem.to_string())?;
    Ok(newest_of(releases))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_the_newest_published_version() {
        let answer = r#"[
            { "tag_name": "v0.11.0", "draft": true },
            { "tag_name": "v0.9.3", "draft": false, "prerelease": true },
            { "tag_name": "v0.10.0", "draft": false },
            { "tag_name": "experiment", "draft": false },
            { "tag_name": "v1.0.0/../../evil", "draft": false }
        ]"#;
        let newest = newest_of(serde_json::from_str(answer).unwrap()).unwrap();
        assert_eq!(newest.to_string(), "0.10.0");
        assert!(newest.page().ends_with("/releases/tag/v0.10.0"));
        assert!(newest > Version::read("0.9.12").unwrap());
        assert_eq!(newest_of(Vec::new()), None);
    }
}
