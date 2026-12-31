//! The window about coding together: sharing the open folder, joining someone with their
//! link, and who is here.

use std::path::PathBuf;
use std::rc::Rc;

use clover_together::guest::{Ending, Phase};
use clover_together::host::Asking;
use clover_together::link::Invitation;
use clover_together::messages::{Member, Role as May};
use clover_words::{plural, t};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::ask::tell;
use crate::look::{c, look, u, zoom};
use crate::movement::fade_in;
use crate::repository_form::part;
use crate::sides::Sides;
use crate::spoken::announced;
use crate::together::{Together, face, role_words};
use crate::widgets::{
    Titled, column, heading, hint, icon, icon_button, main_button, menu_item, paragraph,
    quiet_button, row, text,
};

pub enum Choice {
    /// Share the open folder under this name.
    Share(String),
    Join(String, Invitation),
    /// Where this person is.
    GoTo(u32),
    Leave,
}

type Choose = dyn Fn(Choice, &mut Window, &mut App);

struct TogetherForm {
    together: Entity<Together>,
    /// The one that can be shared.
    folder: Option<PathBuf>,
    /// Someone opened a link, so this is only about joining.
    is_invited: bool,
    name: Entity<InputState>,
    link: Entity<InputState>,
    problem: Option<&'static str>,
    choose: Rc<Choose>,
}

pub fn open(
    together: Entity<Together>,
    folder: Option<PathBuf>,
    link: Option<String>,
    name: String,
    choose: impl Fn(Choice, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    together.update(cx, |together, _| {
        if !together.is_on() {
            (together.problem, together.refusal) = (None, None);
        }
    });
    let is_invited = link.is_some();
    let form = cx.new(|cx| {
        cx.observe(&together, |_, _, cx| cx.notify()).detach();
        TogetherForm {
            together,
            folder,
            is_invited,
            name: cx.new(|cx| InputState::new(window, cx).default_value(name)),
            link: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(link.unwrap_or_default())
                    .placeholder(t("Paste the link that you got"))
            }),
            problem: None,
            choose: Rc::new(choose),
        }
    });
    let first = form.read(cx).name.clone();
    let is_on = form.read(cx).together.read(cx).is_on();
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .w(px(560. * zoom(cx)))
            .titled(t("Code together"))
            .child(form.clone())
    });
    if !is_on {
        window.defer(cx, move |window, cx| {
            first.update(cx, |field, cx| field.focus(window, cx));
        });
    }
}

/// Why it is over, for whoever joined.
pub fn ending_words(ending: Ending) -> &'static str {
    match ending {
        Ending::Refused => t("The person who shares did not let you in."),
        Ending::Removed => t("The person who shares ended your visit."),
        Ending::Ended => t("The person who shares stopped sharing."),
        Ending::Nobody => t(
            "Nobody is sharing at this link now. Ask for a new link, or try again once the other person is back.",
        ),
        Ending::Full => t("Too many people are here already. Try again later."),
        Ending::Unsafe => t(
            "The connection was not safe, so it was closed and nothing was shared. Ask for a new link.",
        ),
        Ending::Lost => t("The connection was lost. Check yours, then use the link again."),
        Ending::Left => t("You left."),
    }
}

/// The three answers to someone who asks to join.
pub fn answers(asking: &Asking, together: &Entity<Together>, cx: &App) -> Div {
    let id = asking.connection;
    let answer = |button: Stateful<Div>, role: Option<May>| {
        let together = together.clone();
        button.on_click(move |_, _, cx| {
            together.update(cx, |together, cx| {
                // A click that was meant for something else.
                if together.is_settled(id) {
                    together.decide(
                        |host| match role {
                            Some(role) => host.let_in(id, role),
                            None => host.refuse(id),
                        },
                        cx,
                    );
                }
            });
        })
    };
    let refuse = quiet_button(("refuse", id), "", t("Refuse"), cx);
    let look = quiet_button(("let-look", id), "", t("Let in to look"), cx);
    let edit = main_button(("let-edit", id), "", t("Let in to edit"), cx);
    row()
        .flex_none()
        .gap(u(8.))
        .child(answer(refuse, None))
        .child(answer(look, Some(May::View)))
        .child(answer(edit, Some(May::Edit)))
}

pub fn asking_words(asking: &Asking) -> String {
    t!(
        "{name} wants to join. Their screen should show the code {code}.",
        name = asking.name,
        code = asking.code
    )
}

impl TogetherForm {
    fn choose(&self, choice: Choice, window: &mut Window, cx: &mut App) {
        let choose = self.choose.clone();
        window.defer(cx, move |window, cx| choose(choice, window, cx));
    }

    fn name(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let name = self.name.read(cx).value().trim().to_owned();
        self.problem = name
            .is_empty()
            .then_some(t("Write the name that the others should see."));
        cx.notify();
        self.problem.is_none().then_some(name)
    }

    fn share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.name(cx) {
            self.choose(Choice::Share(name), window, cx);
        }
    }

    fn join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.name(cx) else { return };
        match Invitation::read(&self.link.read(cx).value()) {
            Some(invitation) => self.choose(Choice::Join(name, invitation), window, cx),
            None => {
                let words = t(
                    "This is no link for coding together, or a part of it is missing. Copy it again as a whole.",
                );
                self.problem = Some(words);
            }
        }
    }

    fn render_start(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let together = self.together.read(cx);
        let folder = self.folder.as_ref().filter(|_| !self.is_invited);
        let problem = together.problem.clone();
        let problem = problem.or(self.problem.map(str::to_owned));
        let words = t("Your name, for the others");
        let name = part(words, Input::new(&self.name).aria_label(words), cx);
        let share = folder.map(|folder| {
            let folder = folder.file_name().unwrap_or(folder.as_os_str());
            let title = t!("Share {name}", name = folder.to_string_lossy());
            let button = main_button("share", "users", t("Start and get the link"), cx);
            section(&title, cx)
                .child(paragraph(
                    t(
                        "Others write in this project with you at the same time, here or in Clover Notebook in the browser. They only need the link, and no account.",
                    ),
                    13.,
                    look.soft,
                ))
                .child(point_of(
                    "shield-check",
                    t("Nobody gets in before you say yes, and you can remove anyone."),
                    cx,
                ))
                .child(point_of(
                    "eye",
                    t(
                        "Whoever you let in can read the files of this project and keep a copy. Files that Git ignores and those with keys stay here.",
                    ),
                    cx,
                ))
                .child(point_of(
                    "lock",
                    t(
                        "Everything is encrypted from computer to computer. It passes through our relay, which can’t read it and stores nothing.",
                    ),
                    cx,
                ))
                .child(row().at_end().child(
                    button.on_click(cx.listener(|this, _, window, cx| this.share(window, cx))),
                ))
        });
        let ask = |button: Stateful<Div>, cx: &mut Context<Self>| {
            button.on_click(cx.listener(|this, _, window, cx| this.join(window, cx)))
        };
        let button = match folder.is_none() {
            true => main_button("join", "", t("Ask to join"), cx),
            false => quiet_button("join", "", t("Ask to join"), cx),
        };
        let button = ask(button, cx);
        let link = Input::new(&self.link).aria_label(t("Paste the link that you got"));
        let link = div().flex_1().min_w_0().child(link);
        let join = section(t("Join someone with their link"), cx)
            .child(paragraph(
                t(
                    "Their files open in a folder of their own. They see your name, your cursor and what you change in their files, and nothing of your own work.",
                ),
                13.,
                look.soft,
            ))
            .child(row().gap(u(8.)).child(link).child(button));
        column()
            .gap(u(18.))
            .child(name)
            .children(problem.map(|problem| paragraph(problem, 12.5, look.bad)))
            .children(share)
            .child(join)
            .into_any_element()
    }

    fn render_host(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let together = self.together.read(cx);
        let seen = together.seen();
        let left_out = together.left_out.clone();
        let link = seen.link.clone().unwrap_or_default();
        let copied = link.clone();
        let copy = main_button("copy", "copy", t("Copy link"), cx);
        let copy = copy.on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            let words = t("Copied the link. Send it to the people you want to join.");
            tell(words, window, cx);
        });
        let shown = text(link, 12.5, look.soft).font(look.code_font.clone());
        let address = row()
            .gap(u(8.))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .h(u(30.))
                    .px(u(10.))
                    .rounded(u(8.))
                    .bg(c(look.field))
                    .border_1()
                    .border_color(c(look.edge))
                    .overflow_hidden()
                    .child(shown.truncate()),
            )
            .child(copy);
        let asking = seen.asking.iter().map(|asking| {
            let words = asking_words(asking);
            let card = column()
                .gap(u(10.))
                .p(u(12.))
                .rounded(u(10.))
                .border_1()
                .border_color(c(look.accent))
                .child(paragraph(words, 13., look.fg))
                .child(row().at_end().child(answers(asking, &self.together, cx)));
            fade_in(card, ("asks", asking.connection), cx)
        });
        let asking: Vec<_> = asking.collect();
        let is_alone = seen.members.len() < 2 && asking.is_empty();
        let alone = is_alone.then(|| {
            let words = t("Nobody else is here yet. You will be asked when someone comes.");
            paragraph(words, 12.5, look.muted)
        });
        let lost = (!seen.is_connected).then(|| {
            let words = t(
                "The relay can’t be reached, so nobody can join now. Clover Notebook keeps trying.",
            );
            paragraph(words, 12.5, look.warn)
        });
        let is_closed = seen.is_closed;
        let closed = row()
            .gap(u(12.))
            .child(text(t("Let nobody else ask to join"), 13., look.fg).flex_1())
            .child(
                Switch::new("closed")
                    .accessibility_label(t("Let nobody else ask to join"))
                    .checked(is_closed)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.together.update(cx, |together, cx| {
                            together.decide(|host| host.set_closed(on), cx);
                        });
                    })),
            );
        let not_shared = (!left_out.is_empty()).then(|| {
            let words = plural(
                left_out.len(),
                "{count} file or folder stays only here",
                "{count} files or folders stay only here",
                &[],
            );
            let mut names: Vec<_> = left_out.iter().take(12).cloned().collect();
            if left_out.len() > names.len() {
                names.push("…".into());
            }
            row()
                .id("left-out")
                .gap(u(8.))
                .child(icon("info", 14., look.muted))
                .child(text(words, 12.5, look.muted).flex_none())
                .child(
                    text(names.join(", "), 12., look.muted)
                        .font(look.code_font.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .tooltip(hint(names.join("\n")))
        });
        let people = seen.members.clone();
        let stop = quiet_button("stop", "", t("Stop for everyone"), cx);
        column()
            .gap(u(16.))
            .child(
                column()
                    .gap(u(8.))
                    .child(address)
                    .child(paragraph(
                        t(
                            "Send this link privately. Everyone who has it can ask to join, and you decide.",
                        ),
                        12.5,
                        look.muted,
                    ))
                    .children(lost),
            )
            .children(asking)
            .child(self.render_people(people, 0, true, cx).children(alone))
            .child(closed)
            .children(not_shared)
            .child(
                row()
                    .gap(u(12.))
                    .child(
                        paragraph(
                            t(
                                "Files, folders and cursors are shared. Outputs, breakpoints and settings stay with each person.",
                            ),
                            12.5,
                            look.muted,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(stop.on_click(cx.listener(|this, _, window, cx| {
                        this.choose(Choice::Leave, window, cx);
                    }))),
            )
            .into_any_element()
    }

    fn render_people(
        &self,
        people: Vec<Member>,
        me: u32,
        is_host: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let lines = people.into_iter();
        let lines = lines.map(|member| self.render_person(member, me, is_host, cx));
        let lines: Vec<_> = lines.collect();
        column()
            .gap(u(4.))
            .child(heading(t("People"), cx).pb(u(4.)))
            .child(
                column()
                    .id("people")
                    .max_h(u(280.))
                    .overflow_y_scroll()
                    .gap(u(2.))
                    .children(lines),
            )
    }

    fn render_person(
        &self,
        member: Member,
        me: u32,
        is_host: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let id = member.id;
        let is_me = id == me;
        let at = self.together.read(cx).seen().at.get(&id).cloned();
        let name = match is_me {
            true => t!("{name} (you)", name = member.name),
            false => member.name.clone(),
        };
        let detail = match (member.away, id) {
            (true, _) => t("Not here right now").to_owned(),
            (_, 0) => match &at {
                Some(file) if !is_me => file.clone(),
                _ => t("Shares this project").to_owned(),
            },
            _ => at.clone().unwrap_or_else(|| role_words(member.role).into()),
        };
        let go = (!is_me && at.is_some()).then(|| {
            let words = t!("Go to where {name} is", name = member.name);
            icon_button(("go", id), "navigation", &words, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    window.close_dialog(cx);
                    this.choose(Choice::GoTo(id), window, cx);
                },
            ))
        });
        let decides = is_host && !is_me;
        let role = decides.then(|| {
            let (together, now) = (self.together.clone(), member.role);
            Button::new(("role", id))
                .ghost()
                .small()
                .label(role_words(member.role))
                .dropdown_caret(true)
                .text_size(u(12.5))
                .text_color(c(look.soft))
                .dropdown_menu(move |menu, _, _| {
                    [May::Edit, May::View].into_iter().fold(menu, |menu, role| {
                        let together = together.clone();
                        let line = menu_item(role_words(role)).checked(role == now);
                        menu.item(line.on_click(move |_, _, cx| {
                            together.update(cx, |together, cx| {
                                together.decide(|host| host.change_role(id, role), cx);
                            });
                        }))
                    })
                })
        });
        let remove = decides.then(|| {
            let words = t!("Remove {name}", name = member.name);
            icon_button(("remove", id), "user-x", &words, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.together.update(cx, |together, cx| {
                        together.decide(|host| host.remove(id), cx);
                    });
                },
            ))
        });
        let line = row()
            .gap(u(10.))
            .py(u(5.))
            .child(face(&member, 28., cx))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(text(name, 13.5, look.fg).truncate())
                    .child(text(detail, 12., look.muted).truncate()),
            )
            .children(go)
            .children(role)
            .children(remove);
        fade_in(line, ("person", id), cx).into_any_element()
    }

    fn render_waiting(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let code = self.together.read(cx).seen().code.clone();
        let words = match &code {
            Some(_) => waiting_words(),
            None => t("Connecting…"),
        };
        let shown = code.map(|code| {
            text(code, 26., look.fg)
                .font(look.code_font.clone())
                .py(u(6.))
        });
        let cancel = quiet_button("cancel", "", t("Cancel"), cx);
        column()
            .gap(u(12.))
            .child(paragraph(words, 13.5, look.fg))
            .children(shown)
            .child(
                row()
                    .at_end()
                    .child(cancel.on_click(cx.listener(|this, _, window, cx| {
                        this.choose(Choice::Leave, window, cx);
                    }))),
            )
            .into_any_element()
    }

    fn render_guest(&self, cx: &mut Context<Self>) -> AnyElement {
        let seen = self.together.read(cx).seen();
        let (people, me) = (seen.members.clone(), seen.me);
        let leave = quiet_button("leave", "log-out", t("Leave"), cx);
        column()
            .gap(u(16.))
            .child(self.render_people(people, me, false, cx))
            .child(
                row()
                    .at_end()
                    .child(leave.on_click(cx.listener(|this, _, window, cx| {
                        window.close_dialog(cx);
                        this.choose(Choice::Leave, window, cx);
                    }))),
            )
            .into_any_element()
    }

    fn render_refusal(&self, ending: Ending, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let again = main_button("again", "", t("Try again"), cx);
        let close = quiet_button("close", "", t("Close"), cx);
        column()
            .gap(u(14.))
            .child(paragraph(ending_words(ending), 13.5, look.fg))
            .child(
                row()
                    .at_end()
                    .gap(u(8.))
                    .child(close.on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(again.on_click(cx.listener(|this, _, window, cx| {
                        let last = this.together.read(cx).invitation.clone();
                        if let (Some(last), Some(name)) = (last, this.name(cx)) {
                            this.choose(Choice::Join(name, last), window, cx);
                        }
                    }))),
            )
            .into_any_element()
    }
}

fn waiting_words() -> &'static str {
    t("Waiting for the other person to let you in. They should see the same code:")
}

fn section(title: &str, cx: &App) -> Div {
    let title = text(title.to_owned(), 14., look(cx).fg)
        .font_weight(crate::widgets::medium())
        .truncate();
    column()
        .gap(u(10.))
        .p(u(14.))
        .rounded(u(10.))
        .border_1()
        .border_color(c(look(cx).line))
        .child(title)
}

/// Something to know before sharing.
fn point_of(name: &str, words: &'static str, cx: &App) -> Div {
    let look = look(cx);
    row()
        .items_start()
        .gap(u(9.))
        .child(icon(name, 15., look.accent).mt(u(2.)))
        .child(paragraph(words, 12.5, look.soft).flex_1().min_w_0())
}

impl Render for TogetherForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let together = self.together.read(cx);
        let refusal = together.refusal;
        let (state, content) = match together.seen().phase {
            _ if together.is_starting => {
                let words = text(t("Starting…"), 13.5, look(cx).soft);
                (0, words.into_any_element())
            }
            _ if together.is_host() => (1, self.render_host(cx)),
            Some(Phase::In) => (2, self.render_guest(cx)),
            Some(_) => (3, self.render_waiting(cx)),
            None => match refusal {
                Some(ending) => (4, self.render_refusal(ending, cx)),
                None => (5, self.render_start(cx)),
            },
        };
        // These come without a key of the person.
        let seen = self.together.read(cx).seen();
        let said = match (&seen.code, refusal) {
            (Some(code), _) if state == 3 => format!("{} {code}", waiting_words()),
            (_, Some(ending)) if state == 4 => ending_words(ending).to_owned(),
            _ => String::new(),
        };
        div()
            .children(announced("together-state", said))
            .child(fade_in(div().child(content), ("state", state as usize), cx))
    }
}
