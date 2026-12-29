//! Why the system refused to start a program that was just built, in plain
//! words. See chapter 4 of the book.

use clover_words::t;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Smart App Control, or the rules of a school or company.
    ApplicationControl,
    /// An antivirus took it for malware.
    Antivirus,
    /// Rules of an administrator.
    Policy,
    /// The file was there after the build and is gone now.
    Removed,
    /// Refused without saying by whom.
    Denied,
}

impl Reason {
    /// `code` is the error number of the system, which isn't always known.
    fn of(code: Option<i32>, program: &Path) -> Option<Self> {
        if program.is_absolute() && !program.exists() {
            return Some(Self::Removed);
        }
        match code? {
            4551 => Some(Self::ApplicationControl),
            225 | 226 => Some(Self::Antivirus),
            1260 | 786 | 787 => Some(Self::Policy),
            5 => Some(Self::Denied),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ApplicationControl => t("Windows doesn't allow this program to start"),
            Self::Antivirus => t("The antivirus stopped this program"),
            Self::Policy => t("A rule of this computer stopped the program"),
            Self::Removed => t("The program disappeared after it was built"),
            Self::Denied => t("The system refused to start this program"),
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::ApplicationControl => t(
                "Smart App Control in Windows 11 refuses programs that Microsoft doesn't know yet, and \
                 a program you just built is new to everyone. Your code isn't the problem. Exceptions \
                 in the antivirus don't help here, because this protection doesn't read them. On a \
                 computer of a school or company, its administrator can also have set this.",
            ),
            Self::Antivirus => t(
                "It took your new program for something harmful, which happens with small programs that \
                 nobody has seen before. You can look at the message of the antivirus and allow the \
                 folder of your built programs there.",
            ),
            Self::Policy => t(
                "Only an administrator of this computer can allow it, for example at a school or company.",
            ),
            Self::Removed => t(
                "This is typical for an antivirus that puts new programs into quarantine. Look at its \
                 last messages to see what it did.",
            ),
            Self::Denied => t(
                "An antivirus may still be checking the new file, so trying again in a moment can be \
                 enough. If it happens every time, the antivirus or a rule of this computer blocks it.",
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartError {
    pub blocked: Option<Reason>,
    /// What the system said.
    pub message: String,
}

impl StartError {
    /// For a program that was started without a terminal.
    pub fn of(error: &std::io::Error, program: &Path) -> Self {
        Self {
            blocked: Reason::of(error.raw_os_error(), program),
            message: error.to_string(),
        }
    }

    pub(crate) fn new(message: String, program: &Path) -> Self {
        // The terminal library only passes on the text, which ends with
        // "(os error 4551)".
        let code = message
            .rsplit_once("(os error ")
            .and_then(|(_, rest)| rest.split(')').next()?.parse().ok());
        Self {
            blocked: Reason::of(code, program),
            message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_who_blocked_it() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let reason = |message: &str| StartError::new(message.into(), file.path()).blocked;
        assert_eq!(
            reason(
                "CreateProcessW `a` failed: An Application Control policy has blocked this file. (os error 4551)"
            ),
            Some(Reason::ApplicationControl)
        );
        assert_eq!(
            reason("failed: virus (os error 225)"),
            Some(Reason::Antivirus)
        );
        assert_eq!(reason("failed (os error 193)"), None);
        assert_eq!(reason("nothing known"), None);
        let gone = file.path().with_added_extension("exe");
        for message in ["(os error 2)", "it doesn't exist on the filesystem"] {
            let error = StartError::new(message.into(), &gone);
            assert_eq!(error.blocked, Some(Reason::Removed));
        }
    }
}
