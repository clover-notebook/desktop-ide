//! The stops of the tour. They show where things are, not how to code.

use clover_settings::commands::Command;
use clover_words::{msg, t};

/// A part of the window that a stop can light up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    FilesButton,
    SidePanel,
    NewFiles,
    Menus,
    Run,
    Checks,
    Debug,
    LowerPanel,
    TerminalButton,
    Libraries,
    Git,
    GitHub,
    History,
    Search,
    Themes,
    Settings,
}

impl Spot {
    /// Large parts touch others, so they are lit without room around them.
    pub fn is_large(self) -> bool {
        matches!(self, Self::SidePanel | Self::LowerPanel)
    }
}

/// What a stop needs open, where the window has room for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Files,
    Terminal,
}

pub struct Step {
    pub title: &'static str,
    /// `{keys}` stands for the shortcut of `keys`.
    pub text: &'static str,
    /// What the text says when nobody gave this command a shortcut.
    pub without_keys: &'static str,
    pub keys: Option<Command>,
    /// Of each list, the first that is in the window: a page can be
    /// scrolled, and small windows have no room for a panel.
    pub show: &'static [&'static [Spot]],
    /// The card stands beside it, not below or above.
    pub beside: bool,
    pub opens: Option<Opens>,
}

/// What most stops have in common.
const STEP: Step = Step {
    title: "",
    text: "",
    without_keys: "",
    keys: None,
    show: &[],
    beside: false,
    opens: None,
};

pub const STEPS: &[Step] = &[
    Step {
        title: msg("Your files"),
        text: msg(
            "This panel shows the folder you work in. Click a file to open it. You can also drop files and folders from your computer anywhere in this window.",
        ),
        show: &[&[Spot::FilesButton], &[Spot::SidePanel]],
        beside: true,
        opens: Some(Opens::Files),
        ..STEP
    },
    Step {
        title: msg("Start something new"),
        text: msg(
            "Create a program in C or C++, or a notebook, which keeps code, notes and results together. The File menu has the same.",
        ),
        show: &[&[Spot::NewFiles, Spot::Menus]],
        ..STEP
    },
    Step {
        title: msg("Run your code"),
        text: msg(
            "This button or {keys} builds and runs the open file, together with the other source files that it needs.",
        ),
        without_keys: msg(
            "This button builds and runs the open file, together with the other source files that it needs.",
        ),
        keys: Some(Command::Run),
        show: &[&[Spot::Run]],
        ..STEP
    },
    Step {
        title: msg("Find a mistake"),
        text: msg(
            "The shield runs your program with checks for its memory. The bug starts the debugger, which stops where you want and shows every value.",
        ),
        show: &[&[Spot::Checks], &[Spot::Debug]],
        ..STEP
    },
    Step {
        title: msg("See what happens"),
        text: msg(
            "The terminal shows what your program prints, and you type its input there. Problems lists errors and warnings.",
        ),
        show: &[&[Spot::LowerPanel, Spot::TerminalButton]],
        opens: Some(Opens::Terminal),
        ..STEP
    },
    Step {
        title: msg("Add libraries"),
        text: msg(
            "Games, windows, charts, sound, databases and more: one button adds a library to your project. Each one comes with an example.",
        ),
        show: &[&[Spot::Libraries]],
        beside: true,
        ..STEP
    },
    Step {
        title: msg("Work with Git and GitHub"),
        text: msg(
            "Git keeps your commits and shows what you changed. GitHub opens your repositories, pull requests and issues. Both are optional.",
        ),
        show: &[&[Spot::Git], &[Spot::GitHub]],
        beside: true,
        ..STEP
    },
    Step {
        title: msg("Go back in time"),
        text: msg(
            "Saving a file keeps its older versions here. Text that you didn’t save is still there when you open the app again.",
        ),
        show: &[&[Spot::History]],
        beside: true,
        ..STEP
    },
    Step {
        title: msg("Find anything"),
        text: msg("Search for any file or command here, or press {keys}."),
        without_keys: msg("Search for any file or command here."),
        keys: Some(Command::Palette),
        show: &[&[Spot::Search]],
        ..STEP
    },
    Step {
        title: msg("Make it yours"),
        text: msg(
            "Choose a theme with the palette. Settings has your own colors, fonts, shortcuts, Vim keys and the versions of C and C++.",
        ),
        show: &[&[Spot::Themes], &[Spot::Settings]],
        beside: true,
        ..STEP
    },
    Step {
        title: msg("You’re ready"),
        text: msg(
            "Start with your own code, or open a small example to run and change. This tour stays in the Help menu and on the start page.",
        ),
        ..STEP
    },
];

impl Step {
    pub fn words(&self, keys: Option<String>) -> String {
        match keys {
            // Keys stay together on one line.
            Some(keys) => t(self.text).replace("{keys}", &keys.replace(' ', "\u{a0}")),
            None if self.keys.is_some() => t(self.without_keys).to_owned(),
            None => t(self.text).to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::STEPS;

    #[test]
    fn every_stop_reads_well_with_and_without_shortcuts() {
        for step in STEPS {
            assert_eq!(step.text.contains("{keys}"), step.keys.is_some());
            assert_eq!(step.without_keys.is_empty(), step.keys.is_none());
            for words in [step.words(None), step.words(Some("F8".into()))] {
                assert!(words.ends_with('.') && !words.contains('{'), "{words}");
                assert!(words.len() < 170, "{words}");
            }
        }
    }
}
