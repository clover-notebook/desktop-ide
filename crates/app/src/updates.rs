//! Asks GitHub whether there is a newer version. Nothing is downloaded or
//! installed, and the question says nothing about the user.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::tls::{RootCerts, TlsConfig};

const RELEASES: &str =
    "https://api.github.com/repos/clover-notebook/desktop-ide/releases?per_page=20";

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
    let tls = TlsConfig::builder()
        // Schools and companies add certificates of their own to the system.
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("Clover-Notebook")
        .build()
        .new_agent();
    let answer = agent
        .get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut answer| answer.body_mut().read_to_string())
        .map_err(|error| error.to_string())?;
    let releases = serde_json::from_str(&answer).map_err(|error| error.to_string())?;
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
