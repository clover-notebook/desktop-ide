//! An invitation to code together. It is only in the part of a link after the `#`, which
//! browsers never send to a server:
//!
//! ```text
//! #together=<room><host><secret>   16 bytes each, as base64url
//! ```
//!
//! `room` is where to meet at the relay. `host` is the start of the hash of the host's
//! public key, so that nobody else can answer in the host's place. `secret` proves to the
//! host that someone has the link, which the relay hasn't.

use crate::{from_base64, to_base64};

/// The page that opens it for people without this app.
const PAGE: &str = "https://ide.clover-notebook.net/";
const MARK: &str = "together=";

#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    pub(crate) room: [u8; 16],
    pub(crate) host: [u8; 16],
    pub(crate) secret: [u8; 16],
}

// Nothing may write the secret into a log by accident.
impl std::fmt::Debug for Invitation {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to.debug_struct("Invitation").finish_non_exhaustive()
    }
}

/// The part of a text that says it is an invitation.
fn marked(text: &str) -> Option<&str> {
    let (before, code) = text.trim().split_once(MARK)?;
    let is_start = before.is_empty() || before.ends_with(['#', '&', '?', '/']);
    is_start.then(|| code.split(['&', '#']).next().unwrap_or(code))
}

/// Whether someone meant to give an invitation, also when it lacks a part.
pub fn is_invitation(text: &str) -> bool {
    marked(text).is_some()
}

impl Invitation {
    /// `None` when letters are missing or this is something else.
    pub fn read(text: &str) -> Option<Self> {
        let bytes: [u8; 48] = from_base64(marked(text)?)?.try_into().ok()?;
        let part = |at: usize| bytes[at..at + 16].try_into().expect("it has 48 bytes");
        Some(Self {
            room: part(0),
            host: part(16),
            secret: part(32),
        })
    }

    /// The link to send to people. In a browser it opens the web IDE.
    pub fn link(&self) -> String {
        let bytes = [self.room, self.host, self.secret].concat();
        format!("{PAGE}#{MARK}{}", to_base64(&bytes))
    }

    pub(crate) fn room(&self) -> String {
        to_base64(&self.room)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invitation_survives_its_link() {
        let invitation = Invitation {
            room: [1; 16],
            host: [250; 16],
            secret: [3; 16],
        };
        let link = invitation.link();
        let code = link.split_once('#').unwrap().1;
        for text in [
            link.as_str(),
            code,
            &format!("  {link}\n"),
            &format!("clover-notebook:{code}").replace("book:", "book:#"),
            &format!("{link}&lang=fr"),
        ] {
            assert_eq!(Invitation::read(text).as_ref(), Some(&invitation), "{text}");
        }
        for damaged in [&link[..link.len() - 1], &format!("{link}A"), "together=%"] {
            assert!(is_invitation(damaged));
            assert_eq!(Invitation::read(damaged), None);
        }
        for other in ["", "https://github.com/a/b", "gettogether=now"] {
            assert!(!is_invitation(other));
        }
        assert!(!format!("{invitation:?}").contains('3'));
    }
}
