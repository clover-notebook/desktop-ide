//! Asks GitHub whether there is a newer version. The question says nothing about the
//! user, and their browser downloads the file once they ask for it.

use std::fmt;
use std::path::Path;

use clover_github::web::Server;
use serde::{Deserialize, Serialize};

/// Only files from here are offered, whatever the answer says.
const FILES: &str = "https://github.com/clover-notebook/desktop-ide/releases/download/";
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
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    browser_download_url: String,
}

/// A version and, if it has one, the address of its installer for this system.
type Found = (Version, Option<String>);

fn newest_of(releases: Vec<Release>, ending: &str) -> Option<Found> {
    let published = releases.into_iter().filter(|release| !release.draft);
    let versions =
        published.filter_map(|release| Some((Version::read(&release.tag_name)?, release.assets)));
    let (version, files) = versions.max_by_key(|(version, _)| *version)?;
    let place = format!("{FILES}v{version}/");
    let files = files.into_iter().map(|file| file.browser_download_url);
    let mut files = files.filter(|file| {
        let name = file.strip_prefix(&place);
        name.is_some_and(|name| name.ends_with(ending) && !name.contains(['/', '?', '#']))
    });
    Some((version, files.next()))
}

/// How the name of the installer for this system ends.
fn ending() -> &'static str {
    let has = |place: &str| Path::new(place).exists();
    if cfg!(windows) {
        "-setup.exe"
    } else if cfg!(target_os = "macos") {
        ".dmg"
    } else if has("/etc/debian_version") {
        ".deb"
    } else if has("/etc/redhat-release") || has("/etc/zypp") {
        ".rpm"
    } else {
        ".tar.xz"
    }
}

/// The newest version, or nothing before the first one is published.
pub fn newest() -> Result<Option<Found>, String> {
    let releases = Server::github()
        .get(RELEASES, None)
        .map_err(|problem| problem.to_string())?;
    Ok(newest_of(releases, ending()))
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
            { "tag_name": "v0.10.0", "draft": false, "assets": [
                { "browser_download_url": "https://example.com/v0.10.0/app.dmg" },
                { "browser_download_url": "https://github.com/clover-notebook/desktop-ide/releases/download/v0.10.0/../evil.dmg" },
                { "browser_download_url": "https://github.com/clover-notebook/desktop-ide/releases/download/v0.10.0/app.exe" },
                { "browser_download_url": "https://github.com/clover-notebook/desktop-ide/releases/download/v0.10.0/app.dmg" }
            ] },
            { "tag_name": "experiment", "draft": false },
            { "tag_name": "v1.0.0/../../evil", "draft": false }
        ]"#;
        let read = || serde_json::from_str(answer).unwrap();
        let (newest, file) = newest_of(read(), ".dmg").unwrap();
        assert!(file.unwrap().ends_with("/v0.10.0/app.dmg"));
        assert_eq!(newest_of(read(), ".deb").unwrap().1, None);
        assert_eq!(newest.to_string(), "0.10.0");
        assert!(newest.page().ends_with("/releases/tag/v0.10.0"));
        assert!(newest > Version::read("0.9.12").unwrap());
        assert_eq!(newest_of(Vec::new(), ".dmg"), None);
    }
}
