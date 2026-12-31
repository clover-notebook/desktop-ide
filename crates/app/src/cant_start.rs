//! Tells people why no window opens. Most start the app from a menu, so nobody would read
//! what it writes to a terminal.

use std::ffi::OsStr;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};

use clover_toolchain::process;
use clover_words::{set_language, t};

use crate::preferences::language_of_system;

/// After this, a mistake of the app is no longer about its start.
static IS_OPEN: AtomicBool = AtomicBool::new(false);

/// Has to come before everything that needs a screen.
pub fn watch() {
    set_language(language_of_system());
    if cfg!(target_os = "linux") && !has_screen(|name| std::env::var_os(name)) {
        eprintln!(
            "{}",
            t(
                "There is no screen here, so Clover Notebook can't open its window. The command clover builds and runs programs without one."
            )
        );
        std::process::exit(1);
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        usual(panic);
        let is_main = std::thread::current().name() == Some("main");
        if is_main && !IS_OPEN.load(Ordering::Relaxed) {
            show(&panic.to_string());
        }
    }));
}

pub fn is_open() {
    IS_OPEN.store(true, Ordering::Relaxed);
}

/// Shows it until the person closes it, and ends the app.
pub fn give_up(details: &str) -> ! {
    eprintln!("The window can't open: {details}");
    show(details);
    std::process::exit(1);
}

/// Without a screen, the toolkit would wait forever and say nothing.
fn has_screen<T: AsRef<OsStr>>(variable: impl Fn(&str) -> Option<T>) -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .into_iter()
        .any(|name| variable(name).is_some_and(|value| !value.as_ref().is_empty()))
}

fn message(details: &str) -> String {
    let advice = if cfg!(target_os = "linux") {
        t(
            "This computer probably lacks a driver for Vulkan, which draws the window. On Ubuntu and Debian, this installs one: sudo apt install mesa-vulkan-drivers. On Fedora: sudo dnf install mesa-vulkan-drivers.",
        )
    } else {
        t(
            "The driver of the graphics card is probably missing or too old. An update of the system often brings a newer one.",
        )
    };
    let title = t("Clover Notebook can't open its window.");
    format!("{title}\n\n{advice}\n\n{details}")
}

/// The window toolkit isn't there, so a program of the system has to do it.
fn show(details: &str) {
    let message = message(details);
    for (program, arguments) in tellers(&message) {
        let mut command = process::command(Path::new(program));
        command.args(arguments).env("CLOVER_MESSAGE", &message);
        if command.status().as_ref().is_ok_and(ExitStatus::success) {
            return;
        }
    }
}

const TITLE: &str = "Clover Notebook";

#[cfg(target_os = "windows")]
fn tellers(_: &str) -> Vec<(&'static str, Vec<String>)> {
    // The text goes in through the environment, so that nothing in it is a command.
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         [void][System.Windows.Forms.MessageBox]::Show($env:CLOVER_MESSAGE, '{TITLE}', 'OK', 'Error')"
    );
    let arguments = ["-NoProfile", "-Command", &script].map(str::to_owned);
    vec![("powershell", arguments.to_vec())]
}

#[cfg(target_os = "macos")]
fn tellers(message: &str) -> Vec<(&'static str, Vec<String>)> {
    let dialog = format!(
        "display dialog (item 1 of argv) with title \"{TITLE}\" buttons {{\"OK\"}} default button 1 with icon stop"
    );
    let arguments = ["-e", "on run argv", "-e", &dialog, "-e", "end run", message];
    let arguments = arguments.map(str::to_owned);
    vec![("/usr/bin/osascript", arguments.to_vec())]
}

/// The first one that is there. Each desktop has another.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn tellers(message: &str) -> Vec<(&'static str, Vec<String>)> {
    let own = |arguments: &[&str]| arguments.iter().map(|it| (*it).to_owned()).collect();
    vec![
        (
            "zenity",
            own(&[
                "--error",
                "--no-markup",
                "--title",
                TITLE,
                "--text",
                message,
            ]),
        ),
        ("kdialog", own(&["--title", TITLE, "--error", message])),
        ("xmessage", own(&["-center", "-title", TITLE, message])),
        ("notify-send", own(&["-u", "critical", TITLE, message])),
    ]
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn knows_whether_there_is_a_screen() {
        assert!(has_screen(|name| (name == "DISPLAY").then_some(":0")));
        assert!(has_screen(
            |name| (name == "WAYLAND_DISPLAY").then_some("wayland-0")
        ));
        assert!(!has_screen(|_| Some("")));
        assert!(!has_screen(|_| None::<&str>));
    }

    #[test]
    fn says_what_to_do_and_what_happened() {
        let message = message("no backend");
        assert!(message.contains("driver"));
        assert!(message.ends_with("no backend"));
        assert!(!tellers(&message).is_empty());
    }
}
