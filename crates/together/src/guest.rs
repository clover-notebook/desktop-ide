//! The side of someone who joined. It is only connected to the host.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use clover_web::Said;

use crate::channel::Channel;
use crate::files::{Files, merge};
use crate::host::{Happened, PAUSE};
use crate::link::Invitation;
use crate::lock::{Greeting, Wrong};
use crate::messages::{COLORS, LARGEST, Member, Message, Note, Place, Role, clean_name};
use crate::wire::{Closed, Heard, News, Wire};

/// How long to try after the connection was lost. The host may only have closed the laptop
/// for a moment.
const PATIENCE: Duration = Duration::from_secs(3 * 60);
/// While someone joins, the host may only be connecting again.
const FIRST_PATIENCE: Duration = Duration::from_secs(4);

/// Why it is over, for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Refused,
    Removed,
    Ended,
    /// Nobody shares anything at this link.
    Nobody,
    Full,
    /// Something answered that is not the host.
    Unsafe,
    Lost,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Until the host answers at all.
    Joining,
    Waiting,
    In,
    Over(Ending),
}

enum Talk {
    Greeting(Box<Greeting>),
    Open(Box<Channel>),
}

pub struct Guest {
    invitation: Invitation,
    name: String,
    wire: Wire,
    talk: Option<Talk>,
    pub files: Files,
    me: Option<u32>,
    ticket: Option<String>,
    phase: Phase,
    code: Option<String>,
    connected: bool,
    members: Vec<Member>,
    places: BTreeMap<u32, Place>,
    place: Option<Place>,
    lost_at: Option<Instant>,
    changes: Vec<Vec<u8>>,
    flush: Option<Instant>,
}

impl Guest {
    /// Asks to join. Everything that comes out of the receiver has to go to `hear`.
    pub fn new(relay: &str, invitation: Invitation, name: &str) -> (Self, Receiver<News>) {
        let (wire, news) = Wire::open(relay, &invitation.room(), None);
        let guest = Self {
            invitation,
            name: clean_name(name),
            wire,
            talk: None,
            files: Files::default(),
            me: None,
            ticket: None,
            phase: Phase::Joining,
            code: None,
            connected: false,
            members: Vec::new(),
            places: BTreeMap::new(),
            place: None,
            lost_at: Some(Instant::now()),
            changes: Vec::new(),
            flush: None,
        };
        (guest, news)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The host sees the same four digits.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    pub fn me(&self) -> Option<u32> {
        self.me
    }

    pub fn can_edit(&self) -> bool {
        let mut members = self.members.iter();
        members.any(|it| Some(it.id) == self.me && it.role == Role::Edit)
    }

    /// Where the others are.
    pub fn places(&self) -> Vec<(u32, Place)> {
        let places = self.places.iter();
        places.map(|(id, place)| (*id, place.clone())).collect()
    }

    fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Over(_))
    }

    pub fn hear(&mut self, news: News) -> Happened {
        let mut happened = Happened::default();
        if self.is_over() {
            return happened;
        }
        match self.wire.hear(news) {
            None | Some(Heard::Text(_)) => {}
            Some(Heard::Open) => {
                let greeting = Greeting::new(&self.invitation);
                self.wire.say(Said::Bytes(greeting.hello()));
                self.talk = Some(Talk::Greeting(Box::new(greeting)));
            }
            Some(Heard::Closed(reason)) => self.on_closed(reason),
            Some(Heard::Bytes(bytes)) => match &mut self.talk {
                None => {}
                Some(Talk::Greeting(greeting)) => match greeting.finish(&bytes) {
                    Ok(lock) => {
                        self.code = Some(lock.code.clone());
                        self.talk = Some(Talk::Open(Box::new(Channel::new(lock, LARGEST))));
                        self.send(&Message::Note(Note::Join {
                            name: self.name.clone(),
                            ticket: self.ticket.clone(),
                        }));
                    }
                    Err(Wrong) => self.end(Ending::Unsafe),
                },
                Some(Talk::Open(channel)) => {
                    let heard = channel.open(bytes);
                    let done = heard.and_then(|message| match message {
                        Some(message) => self.on_message(message, &mut happened),
                        None => Ok(()),
                    });
                    if done.is_err() && !self.is_over() {
                        self.wire.lose();
                        self.on_closed(Closed::Lost);
                    }
                }
            },
        }
        happened
    }

    fn on_message(&mut self, message: Message, happened: &mut Happened) -> Result<(), Wrong> {
        self.wire.settled();
        match message {
            Message::Note(note) => self.on_note(note),
            Message::Files(bytes) => {
                let mut files = Files::default();
                files.accept(&bytes, None)?;
                self.changes.clear();
                files.take_updates();
                self.files.become_these(files);
                self.connect();
                happened.files = true;
            }
            Message::Have(have) => {
                self.changes.clear();
                self.files.take_updates();
                let missing = self.files.missing(&have)?;
                self.send(&Message::Change(missing));
                self.connect();
            }
            Message::Change(bytes) => {
                // What this person wrote just before has to go to the host.
                self.collect();
                if self.files.accept(&bytes, None).is_err() {
                    // These files may be damaged now, and asking again would only repeat it.
                    self.end(Ending::Lost);
                    return Err(Wrong);
                }
                self.files.take_updates();
                happened.files = true;
            }
        }
        Ok(())
    }

    fn on_note(&mut self, note: Note) {
        match note {
            Note::Wait => {
                self.phase = Phase::Waiting;
                self.lost_at = None;
            }
            Note::Welcome {
                id,
                name,
                ticket,
                again,
            } => {
                self.phase = Phase::In;
                self.me = Some(id);
                let name = clean_name(&name);
                if !name.is_empty() {
                    self.name = name;
                }
                self.ticket = Some(ticket);
                if again {
                    self.send(&Message::Have(self.files.have()));
                }
            }
            Note::Members { members } => {
                self.members = members;
                self.members.truncate(50);
                for member in &mut self.members {
                    member.name = clean_name(&member.name);
                    member.color %= COLORS;
                }
                let members = &self.members;
                self.places
                    .retain(|id, _| members.iter().any(|member| member.id == *id));
            }
            Note::Places { places } => {
                for it in places {
                    match it.place {
                        Some(place) => drop(self.places.insert(it.id, place)),
                        None => drop(self.places.remove(&it.id)),
                    }
                }
            }
            Note::Refused => self.end(Ending::Refused),
            Note::Removed => self.end(Ending::Removed),
            Note::Ended => self.end(Ending::Ended),
            Note::Join { .. } | Note::Place { .. } | Note::Unknown => {}
        }
    }

    fn connect(&mut self) {
        self.connected = true;
        self.lost_at = None;
        let place = self.place.clone();
        self.send(&Message::Note(Note::Place { place }));
    }

    fn on_closed(&mut self, reason: Closed) {
        self.connected = false;
        self.talk = None;
        self.changes.clear();
        self.flush = None;
        self.places.clear();
        if reason == Closed::Full {
            return self.end(Ending::Full);
        }
        let waited = self.lost_at.get_or_insert_with(Instant::now).elapsed();
        if self.phase != Phase::In && waited > FIRST_PATIENCE {
            self.end(if reason == Closed::NoHost {
                Ending::Nobody
            } else {
                Ending::Lost
            });
        } else if waited > PATIENCE {
            self.end(Ending::Lost);
        } else if self.phase == Phase::Waiting {
            // Someone who waits has to ask again.
            self.phase = Phase::Joining;
        }
    }

    fn end(&mut self, ending: Ending) {
        if !self.is_over() {
            self.phase = Phase::Over(ending);
            self.connected = false;
            self.talk = None;
            self.places.clear();
            self.wire.stop();
        }
    }

    pub fn move_to(&mut self, place: Option<Place>) {
        if self.place == place {
            return;
        }
        self.place.clone_from(&place);
        if self.connected {
            // A position in letters that the others don't have yet means nothing.
            self.flush();
            self.send(&Message::Note(Note::Place { place }));
        }
    }

    /// Notes what this person changed, for the next moment.
    pub fn changed(&mut self) {
        self.collect();
    }

    fn collect(&mut self) {
        let updates = self.files.take_updates();
        // Without a connection, the next greeting finds out what is missing.
        if self.connected && !updates.is_empty() {
            self.changes.extend(updates.into_iter().map(|(_, it)| it));
            self.flush.get_or_insert_with(|| Instant::now() + PAUSE);
        }
    }

    fn flush(&mut self) {
        self.collect();
        self.flush = None;
        let changes = std::mem::take(&mut self.changes);
        if !changes.is_empty() {
            self.send(&Message::Change(merge(changes)));
        }
    }

    /// Has to be called often, such as every 50 ms.
    pub fn tick(&mut self, now: Instant) {
        if self.is_over() {
            return;
        }
        self.wire.tick(now);
        if self.flush.is_some_and(|at| at <= now) {
            self.flush();
        }
    }

    pub fn stop(&mut self) {
        if self.connected {
            // The last letters still have to go.
            self.flush();
            self.send(&Message::Note(Note::Place { place: None }));
        }
        self.end(Ending::Left);
    }

    fn send(&mut self, message: &Message) {
        if let Some(Talk::Open(channel)) = &mut self.talk {
            for bytes in channel.seal(message) {
                self.wire.say(Said::Bytes(bytes));
            }
        }
    }
}
