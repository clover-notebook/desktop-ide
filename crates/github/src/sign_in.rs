//! Signing in: the app shows a code, and the person types it on GitHub's own page.
//! So the app never sees a password, and it needs no secret of its own.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::web::{Key, Problem, Server};

/// What GitHub knows the app by: the OAuth app "Clover Notebook for desktop". It is no
/// secret. If it is empty, people can only sign in with a key that they made themselves.
pub const CLIENT: &str = "Ov23liHlkNoJZxcdEHDA";

/// Reading and changing repositories, those with workflows too, and seeing the
/// organizations of the person.
const SCOPE: &str = "repo workflow read:org";

/// The code to type on the page.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Code {
    #[serde(rename = "user_code")]
    pub words: String,
    #[serde(rename = "verification_uri")]
    pub page: String,
    device_code: String,
    /// In seconds.
    pub expires_in: u64,
    interval: u64,
}

impl Code {
    /// How long to wait before asking whether someone typed it.
    pub fn pause(&self) -> Duration {
        // Asking at the very second counts as too early sometimes.
        Duration::from_secs(self.interval.max(1) + 1)
    }
}

/// What to keep after signing in, only in a safe place.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    access: String,
    /// Gets a new key once this one is over.
    refresh: Option<String>,
    /// In seconds since 1970. Some keys never end.
    ends: Option<u64>,
}

impl Keys {
    /// A key that someone made on GitHub's page.
    pub fn own(key: &str) -> Self {
        Self {
            access: key.trim().to_owned(),
            refresh: None,
            ends: None,
        }
    }

    pub fn access(&self) -> Key {
        Key::new(self.access.clone())
    }

    /// It ends within the next minutes and can be replaced.
    pub fn needs_renewal(&self, now: u64) -> bool {
        self.refresh.is_some() && self.ends.is_some_and(|ends| ends < now + 300)
    }

    /// They work longer than others.
    pub fn is_newer(&self, others: &Self) -> bool {
        let end = |keys: &Self| keys.ends.unwrap_or(u64::MAX);
        end(self) > end(others)
    }
}

/// What GitHub answers to "Did someone type it?".
#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    Yes(Keys),
    NotYet,
    /// Someone pressed Cancel on the page.
    No,
    /// Nobody typed it for a quarter of an hour.
    TooLate,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reply {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: String,
    error_description: String,
    interval: Option<u64>,
}

impl Reply {
    fn keys(self, now: u64) -> Keys {
        Keys {
            access: self.access_token,
            refresh: self.refresh_token,
            ends: self.expires_in.map(|seconds| now + seconds),
        }
    }

    fn problem(self) -> Problem {
        Problem::Refused(match self.error_description.is_empty() {
            true => self.error,
            false => self.error_description,
        })
    }
}

impl Server {
    pub fn new_code(&self, client: &str) -> Result<Code, Problem> {
        self.form(
            "/login/device/code",
            &[("client_id", client), ("scope", SCOPE)],
        )
    }

    /// The code learns how long it has to wait if this comes too often.
    pub fn was_typed(&self, client: &str, code: &mut Code, now: u64) -> Result<Answer, Problem> {
        let reply: Reply = self.form(
            "/login/oauth/access_token",
            &[
                ("client_id", client),
                ("device_code", &code.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        match reply.error.as_str() {
            "" if !reply.access_token.is_empty() => Ok(Answer::Yes(reply.keys(now))),
            "authorization_pending" => Ok(Answer::NotYet),
            "slow_down" => {
                code.interval = reply.interval.unwrap_or(code.interval + 5);
                Ok(Answer::NotYet)
            }
            "access_denied" => Ok(Answer::No),
            "expired_token" | "token_expired" => Ok(Answer::TooLate),
            _ => Err(reply.problem()),
        }
    }

    /// New keys for old ones.
    pub fn renew(&self, client: &str, keys: &Keys, now: u64) -> Result<Keys, Problem> {
        let refresh = keys.refresh.as_deref().ok_or(Problem::Key)?;
        let reply: Reply = self.form(
            "/login/oauth/access_token",
            &[
                ("client_id", client),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh),
            ],
        )?;
        match reply.error.as_str() {
            "" if !reply.access_token.is_empty() => Ok(reply.keys(now)),
            "bad_refresh_token" => Err(Problem::Key),
            _ => Err(reply.problem()),
        }
    }
}
