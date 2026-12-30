//! Says when there is a newer version of the app.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::ask::{Answer, ask, failed, tell};
use crate::look::look;
use crate::preferences::settings;
use crate::updates::{Version, newest};
use crate::widgets::{Reachable, text};

/// The start has more important things to do.
const AFTER_START: Duration = Duration::from_secs(8);
const DAY: u64 = 24 * 60 * 60;

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

impl Workbench {
    pub(super) fn newer(&self) -> Option<Version> {
        self.session
            .newest
            .filter(|version| *version > Version::ours())
    }

    /// Looks once a day. Without a connection it tries again at the next start.
    pub(super) fn look_for_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A clock that was wrong must not stop this for years.
        let since = now().abs_diff(self.session.looked_for_updates);
        if since < DAY {
            return;
        }
        let timer = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            timer.timer(AFTER_START).await;
            let wanted = this.update(cx, |_, cx| settings(cx).files.look_for_updates);
            if !wanted.unwrap_or(false) {
                return;
            }
            if let Ok(newest) = timer.spawn(async { newest() }).await {
                let _ = this.update(cx, |this, cx| this.heard_of(newest, cx));
            }
        })
        .detach();
    }

    fn heard_of(&mut self, newest: Option<(Version, Option<String>)>, cx: &mut Context<Self>) {
        self.session.looked_for_updates = now();
        let (version, file) = newest.unzip();
        self.session.newest = version;
        self.session.newest_file = file.flatten();
        self.save_session(cx);
        self.update_start_page(cx);
        cx.notify();
    }

    /// The command, which always answers.
    pub(super) fn look_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = cx.background_executor().spawn(async { newest() });
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(newest) => {
                    this.heard_of(newest, cx);
                    match this.newer() {
                        Some(version) => {
                            let file = this.session.newest_file.clone();
                            offer(version, file, window, cx);
                        }
                        None => {
                            let ours = Version::ours();
                            tell(t!("Version {ours} is the newest.", ours), window, cx);
                        }
                    }
                }
                Err(error) => failed(t!("GitHub didn't answer: {error}", error), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn render_update(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let version = self.newer()?;
        let words = t!("Version {version} is out", version);
        let file = self.session.newest_file.clone();
        let button = div()
            .id("update")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(words.clone())
            .child(text(words, 12., look(cx).accent))
            .on_click(move |_, window, cx| offer(version, file.clone(), window, cx));
        Some(button.into_any_element())
    }
}

fn offer(version: Version, file: Option<String>, window: &mut Window, cx: &mut App) {
    let ours = Version::ours();
    let page = Answer::new(t("See what is new"), move |_, cx| {
        cx.open_url(&version.page())
    });
    let mut answers = vec![Answer::close(t("Later"))];
    match file {
        Some(file) => answers.extend([
            page,
            Answer::new(t("Download"), move |_, cx| cx.open_url(&file)).main(),
        ]),
        None => answers.push(page.main()),
    }
    ask(
        t!("Version {version} is out", version),
        t!(
            "You have {ours}. Your browser downloads the installer, and you open it once Clover Notebook is closed. Your settings and projects stay.",
            ours
        ),
        answers,
        window,
        cx,
    );
}
