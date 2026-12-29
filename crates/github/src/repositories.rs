//! The person, and the repositories they can use.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::web::{Key, Problem, Server};

const PAGE: usize = 100;
/// Nobody goes through more than this in a list.
const MOST_PAGES: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: u64,
    /// Such as `octocat`.
    pub login: String,
    pub name: Option<String>,
    #[serde(rename = "avatar_url")]
    pub picture: String,
}

impl Account {
    /// The address for commits that keeps the real one private.
    pub fn address(&self) -> String {
        format!("{}+{}@users.noreply.github.com", self.id, self.login)
    }

    pub fn page(&self) -> String {
        format!("https://github.com/{}", self.login)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Repository {
    /// Such as `octocat/hello`.
    #[serde(rename = "full_name")]
    pub name: String,
    pub description: Option<String>,
    #[serde(rename = "private")]
    pub is_private: bool,
    #[serde(rename = "fork")]
    pub is_fork: bool,
    #[serde(rename = "clone_url")]
    pub address: String,
    #[serde(rename = "html_url")]
    pub page: String,
}

impl Repository {
    pub fn short_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    pub fn owner(&self) -> &str {
        self.name.split('/').next().unwrap_or_default()
    }
}

/// What a new repository should be like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    /// The account or an organization.
    pub owner: String,
    pub name: String,
    pub description: String,
    pub is_private: bool,
    /// It starts with a README, so that there is something to download.
    pub has_readme: bool,
}

/// "owner/name", for a repository that is in no list.
pub fn is_full_name(words: &str) -> bool {
    let is_part = |part: &str| {
        // The page of an organization is in one called ".github".
        !["", ".", ".."].contains(&part)
            && part
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter))
    };
    words
        .split_once('/')
        .is_some_and(|(owner, name)| is_part(owner) && is_part(name))
}

/// GitHub turns everything else in a name into "-". It is better to show that before.
pub fn allowed_name(words: &str) -> String {
    let mut name = String::new();
    for letter in words.trim().chars() {
        if letter.is_ascii_alphanumeric() || "-_.".contains(letter) {
            name.push(letter);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    name.trim_matches('-').to_owned()
}

impl Server {
    pub fn account(&self, key: &Key) -> Result<Account, Problem> {
        self.get("/user", Some(key))
    }

    /// All repositories that the account can use, the ones with news first.
    pub fn repositories(&self, key: &Key) -> Result<Vec<Repository>, Problem> {
        let mut found = Vec::new();
        for page in 1..=MOST_PAGES {
            let path = format!("/user/repos?sort=pushed&per_page={PAGE}&page={page}");
            let mut more: Vec<Repository> = self.get(&path, Some(key))?;
            let is_last = more.len() < PAGE;
            found.append(&mut more);
            if is_last {
                break;
            }
        }
        Ok(found)
    }

    pub fn repository(&self, name: &str, key: Option<&Key>) -> Result<Repository, Problem> {
        self.get(&format!("/repos/{name}"), key)
    }

    /// The names of the organizations that the person belongs to.
    pub fn organizations(&self, key: &Key) -> Result<Vec<String>, Problem> {
        #[derive(Deserialize)]
        struct Organization {
            login: String,
        }
        let path = format!("/user/orgs?per_page={PAGE}");
        let found: Vec<Organization> = self.get(&path, Some(key))?;
        Ok(found.into_iter().map(|it| it.login).collect())
    }

    pub fn new_repository(
        &self,
        account: &Account,
        wish: &Wish,
        key: &Key,
    ) -> Result<Repository, Problem> {
        let path = if wish.owner == account.login {
            "/user/repos".to_owned()
        } else {
            format!("/orgs/{}/repos", wish.owner)
        };
        let body = json!({
            "name": wish.name,
            "description": wish.description,
            "private": wish.is_private,
            "auto_init": wish.has_readme,
        });
        self.post(&path, key, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_names() {
        for name in ["octocat/hello", "a-b/c.d_e", "octocat/.github"] {
            assert!(is_full_name(name), "{name}");
        }
        for name in [
            "hello", "a/b/c", "/b", "a/", "a b/c", "../x", "a/..", "a/b?x",
        ] {
            assert!(!is_full_name(name), "{name}");
        }
        assert_eq!(allowed_name(" Mon été, v2 "), "Mon-t-v2");
        assert_eq!(allowed_name("été"), "t");
    }
}
