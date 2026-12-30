//! Questions to GitHub's servers and what can go wrong with them.

use std::fmt;
use std::time::Duration;

use clover_words::t;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ureq::http::Response;
use ureq::typestate::WithBody;
use ureq::{Body, RequestBuilder};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No answer came.
    Offline(String),
    /// GitHub doesn't accept the key anymore.
    Key,
    /// Too many questions in a short time.
    Limit,
    /// It isn't there, or this account may not see it.
    Missing,
    /// What GitHub says.
    Refused(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Offline(why) => formatter.write_str(&t!("GitHub can't be reached: {why}", why)),
            Self::Key => formatter.write_str(t(
                "GitHub doesn't accept your sign-in anymore. Sign in again.",
            )),
            Self::Limit => formatter.write_str(t(
                "GitHub answers no more questions for now. Try again in a few minutes.",
            )),
            Self::Missing => {
                formatter.write_str(t("GitHub can't find it, or your account may not see it."))
            }
            Self::Refused(words) => formatter.write_str(&t!("GitHub says: {words}", words)),
        }
    }
}

impl std::error::Error for Problem {}

/// What proves to GitHub who asks. It never shows up in messages.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// Only for the place that needs it.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("Key(…)")
    }
}

/// GitHub's own servers, or the ones of a test.
#[derive(Clone, Debug)]
pub struct Server {
    agent: ureq::Agent,
    /// The same, with time for whole files on a slow line.
    patient: ureq::Agent,
    site: String,
    pub(crate) api: String,
}

impl Server {
    pub fn github() -> Self {
        Self::new("https://github.com", "https://api.github.com", true)
    }

    /// A server that only pretends to be GitHub.
    pub fn pretended(address: &str) -> Self {
        Self::new(address, address, false)
    }

    fn new(site: &str, api: &str, https_only: bool) -> Self {
        let agent = clover_web::agent(https_only, Some(Duration::from_secs(20)));
        Self {
            agent,
            patient: clover_web::agent(https_only, Some(Duration::from_mins(5))),
            site: site.to_owned(),
            api: api.to_owned(),
        }
    }

    /// Where it answers programs: `https://api.github.com`.
    pub fn api(&self) -> &str {
        &self.api
    }

    /// Where people go, and Git too: `https://github.com`.
    pub fn site(&self) -> &str {
        &self.site
    }

    /// Asks for something, without a key for what everybody may see.
    pub fn get<T: DeserializeOwned>(&self, path: &str, key: Option<&Key>) -> Result<T, Problem> {
        let mut request = self
            .agent
            .get(self.at(path))
            .header("Accept", "application/vnd.github+json");
        if let Some(key) = key {
            request = request.header("Authorization", format!("Bearer {}", key.reveal()));
        }
        read(request.call())
    }

    pub fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        key: &Key,
        body: &Value,
    ) -> Result<T, Problem> {
        self.send(self.agent.post(self.at(path)), key, body)
    }

    /// The same for something that can be long.
    pub(crate) fn upload<T: DeserializeOwned>(
        &self,
        path: &str,
        key: &Key,
        body: &Value,
    ) -> Result<T, Problem> {
        self.send(self.patient.post(self.at(path)), key, body)
    }

    /// The contents of a file, as they are.
    pub(crate) fn download(&self, path: &str, key: &Key) -> Result<Vec<u8>, Problem> {
        let request = self
            .patient
            .get(self.at(path))
            .header("Accept", "application/vnd.github.raw+json")
            .header("Authorization", format!("Bearer {}", key.reveal()));
        let mut answer = request.call().map_err(offline)?;
        if !answer.status().is_success() {
            return read(Ok(answer));
        }
        answer.body_mut().read_to_vec().map_err(offline)
    }

    pub(crate) fn put<T: DeserializeOwned>(
        &self,
        path: &str,
        key: &Key,
        body: &Value,
    ) -> Result<T, Problem> {
        self.send(self.agent.put(self.at(path)), key, body)
    }

    pub(crate) fn patch<T: DeserializeOwned>(
        &self,
        path: &str,
        key: &Key,
        body: &Value,
    ) -> Result<T, Problem> {
        self.send(self.agent.patch(self.at(path)), key, body)
    }

    pub(crate) fn delete(&self, path: &str, key: &Key) -> Result<(), Problem> {
        let request = self
            .agent
            .delete(self.at(path))
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", format!("Bearer {}", key.reveal()));
        read(request.call())
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.api)
    }

    fn send<T: DeserializeOwned>(
        &self,
        request: RequestBuilder<WithBody>,
        key: &Key,
        body: &Value,
    ) -> Result<T, Problem> {
        let request = request
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", format!("Bearer {}", key.reveal()));
        read(request.send(body.to_string()))
    }

    /// The other way to ask GitHub, for the few things that only it can do.
    pub(crate) fn graph<T: DeserializeOwned>(
        &self,
        key: &Key,
        question: &str,
        values: &Value,
    ) -> Result<T, Problem> {
        #[derive(Deserialize)]
        struct Answer<T> {
            data: Option<T>,
            #[serde(default)]
            errors: Vec<Refusal>,
        }
        #[derive(Deserialize)]
        struct Refusal {
            message: String,
        }
        let body = json!({ "query": question, "variables": values });
        let answer: Answer<T> = self.post("/graphql", key, &body)?;
        // It says that everything went well also when it didn't.
        if let Some(refusal) = answer.errors.into_iter().next() {
            return Err(Problem::Refused(refusal.message));
        }
        answer.data.ok_or(Problem::Missing)
    }

    /// Sends a form to the site itself, as signing in needs it.
    pub(crate) fn form<T: DeserializeOwned>(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<T, Problem> {
        let request = self
            .agent
            .post(format!("{}{path}", self.site))
            .header("Accept", "application/json");
        read(request.send_form(fields.iter().copied()))
    }

    /// A picture of an account. It lies on another server, which gets no key.
    pub fn picture(&self, address: &str) -> Result<Vec<u8>, Problem> {
        let mut answer = self.agent.get(address).call().map_err(offline)?;
        if !answer.status().is_success() {
            return Err(Problem::Missing);
        }
        answer.body_mut().read_to_vec().map_err(offline)
    }
}

fn offline(error: ureq::Error) -> Problem {
    Problem::Offline(error.to_string())
}

fn read<T: DeserializeOwned>(answer: Result<Response<Body>, ureq::Error>) -> Result<T, Problem> {
    let mut answer = answer.map_err(offline)?;
    let status = answer.status().as_u16();
    let is_used_up = answer
        .headers()
        .get("x-ratelimit-remaining")
        .is_some_and(|left| left == "0");
    let text = answer.body_mut().read_to_string().map_err(offline)?;
    if (200..300).contains(&status) {
        // After a deletion there is nothing to say.
        let text = if text.is_empty() { "null" } else { &text };
        return serde_json::from_str(text)
            .map_err(|error| Problem::Refused(t!("something unexpected ({error})", error)));
    }
    Err(explain(status, is_used_up, &text))
}

fn explain(status: u16, is_used_up: bool, text: &str) -> Problem {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Refusal {
        message: String,
        errors: Vec<Value>,
    }
    let refusal: Refusal = serde_json::from_str(text).unwrap_or_default();
    match status {
        401 => return Problem::Key,
        403 | 429 if is_used_up || refusal.message.contains("rate limit") => return Problem::Limit,
        404 => return Problem::Missing,
        _ => {}
    }
    // The exact reason is in the list, such as a name that is taken.
    let reasons = refusal.errors.iter().filter_map(|error| {
        let words = error.get("message").unwrap_or(error);
        words.as_str().map(str::to_owned)
    });
    let mut reasons: Vec<_> = reasons.collect();
    if reasons.is_empty() {
        reasons.push(match refusal.message.is_empty() {
            true => t!("error {status}", status),
            false => refusal.message,
        });
    }
    Problem::Refused(reasons.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_refusals() {
        let taken = r#"{"message":"Repository creation failed.","errors":[{"resource":"Repository","code":"custom","field":"name","message":"name already exists on this account"}]}"#;
        assert_eq!(
            explain(422, false, taken).to_string(),
            "GitHub says: name already exists on this account"
        );
        assert_eq!(explain(401, false, "{}"), Problem::Key);
        assert_eq!(explain(403, true, ""), Problem::Limit);
        let limit = r#"{"message":"You have exceeded a secondary rate limit"}"#;
        assert_eq!(explain(403, false, limit), Problem::Limit);
        let denied = r#"{"message":"Must have admin rights"}"#;
        assert_eq!(
            explain(403, false, denied),
            Problem::Refused("Must have admin rights".into())
        );
        assert_eq!(
            explain(502, false, "<html>"),
            Problem::Refused("error 502".into())
        );
    }

    #[test]
    fn keys_stay_out_of_messages() {
        let key = Key::new("very-secret");
        assert!(!format!("{key:?}").contains("secret"));
    }
}
