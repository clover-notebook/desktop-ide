//! The side of the person who shares. Everyone else is only connected to this computer,
//! which passes on what they do. So it alone decides who gets in, who may change something
//! and who has to leave, and the relay has no say in it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use clover_web::Said;
use serde::Deserialize;

use crate::channel::Channel;
use crate::files::{Files, merge};
use crate::lock::{HostKeys, Wrong};
use crate::messages::{COLORS, Member, Message, Note, Place, Role, Whereabouts, clean_name};
use crate::wire::{Heard, News, Wire};
use crate::{MOST_GUESTS, random, to_base64};

/// More would only be meant to bother the host.
const MOST_WAITING: usize = 5;
/// Enough to ask to join. Nobody else may fill the memory of the host.
const LARGEST_BEFORE: usize = 4096;
/// Other people's changes are small. Whole files that they add are the largest.
const LARGEST_FROM_GUEST: usize = 24 * 1024 * 1024;
/// How long an unfinished greeting may take.
const GREETING: Duration = Duration::from_secs(15);
/// What goes to the relay at once.
const MOST_AT_ONCE: usize = 1024 * 1024;
/// Changes of a moment go together, so that not every letter is a message.
pub(crate) const PAUSE: Duration = Duration::from_millis(50);

struct Guest {
    member: Member,
    ticket: String,
    /// The number at the relay, or nothing while the connection is lost.
    connection: Option<u32>,
    place: Option<Place>,
    changes: Vec<Vec<u8>>,
}

/// Someone who has the link and waits for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub connection: u32,
    pub name: String,
    /// Both sides see the same one.
    pub code: String,
}

enum Talk {
    /// Connected, but without a key yet.
    Greeting(Instant),
    Open(Box<Channel>),
}

#[derive(Deserialize)]
struct FromRelay {
    joined: Option<u32>,
    left: Option<u32>,
}

/// What changed for the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Happened {
    /// Someone else changed files: call `receive` now.
    pub files: bool,
    /// The files are others than before: call `receive_instead` now.
    pub replaced: bool,
}

pub struct Host {
    keys: HostKeys,
    wire: Wire,
    pub files: Files,
    me: Member,
    place: Option<Place>,
    talks: BTreeMap<u32, Talk>,
    guests: Vec<Guest>,
    asking: Vec<Asking>,
    connected: bool,
    closed: bool,
    next_id: u32,
    flush: Option<Instant>,
}

impl Host {
    /// Opens a room. Everything that comes out of the receiver has to go to `hear`.
    pub fn new(relay: &str, files: Files, name: &str) -> (Self, Receiver<News>) {
        let keys = HostKeys::default();
        let (wire, news) = Wire::open(relay, &keys.invitation.room(), Some(&keys.token));
        // Everyone gets all files at first.
        files.take_updates();
        let host = Self {
            keys,
            wire,
            files,
            me: Member {
                id: 0,
                name: clean_name(name),
                color: 0,
                role: Role::Edit,
                away: false,
            },
            place: None,
            talks: BTreeMap::new(),
            guests: Vec::new(),
            asking: Vec::new(),
            connected: false,
            closed: false,
            next_id: 1,
            flush: None,
        };
        (host, news)
    }

    pub fn link(&self) -> String {
        self.keys.invitation.link()
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn asking(&self) -> &[Asking] {
        &self.asking
    }

    /// Whether nobody new can ask.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn members(&self) -> Vec<Member> {
        let guests = self.guests.iter().map(|guest| Member {
            away: guest.connection.is_none(),
            ..guest.member.clone()
        });
        std::iter::once(self.me.clone()).chain(guests).collect()
    }

    /// Where the others are.
    pub fn places(&self) -> Vec<(u32, Place)> {
        let here = self.guests.iter().filter(|it| it.connection.is_some());
        here.filter_map(|it| Some((it.member.id, it.place.clone()?)))
            .collect()
    }

    pub fn hear(&mut self, news: News) -> Happened {
        let mut happened = Happened::default();
        match self.wire.hear(news) {
            None => {}
            Some(Heard::Open) => {
                self.connected = true;
                self.wire.settled();
            }
            Some(Heard::Closed(_)) => {
                self.connected = false;
                for connection in self.talks.keys().copied().collect::<Vec<_>>() {
                    self.leave(connection);
                }
            }
            Some(Heard::Text(text)) => {
                let Ok(it) = serde_json::from_str::<FromRelay>(&text) else {
                    return happened;
                };
                if let Some(connection) = it.joined {
                    let end = Instant::now() + GREETING;
                    self.talks.insert(connection, Talk::Greeting(end));
                }
                if let Some(connection) = it.left {
                    self.leave(connection);
                }
            }
            Some(Heard::Bytes(bytes)) => {
                if let Some((connection, bytes)) = bytes.split_first_chunk() {
                    let connection = u32::from_be_bytes(*connection);
                    if self.hear_guest(connection, bytes, &mut happened).is_err() {
                        self.drop(connection);
                    }
                }
            }
        }
        happened
    }

    fn hear_guest(
        &mut self,
        connection: u32,
        bytes: &[u8],
        happened: &mut Happened,
    ) -> Result<(), Wrong> {
        match self.talks.get_mut(&connection) {
            None => Ok(()),
            // The first message has to be a public key, and there is only one.
            Some(Talk::Greeting(_)) => {
                let lock = self.keys.accept(bytes)?;
                self.send_to(&[(connection, self.keys.hello())]);
                let channel = Channel::new(lock, LARGEST_BEFORE);
                self.talks.insert(connection, Talk::Open(Box::new(channel)));
                Ok(())
            }
            Some(Talk::Open(channel)) => match channel.open(bytes.to_vec())? {
                Some(message) => self.on_message(connection, message, happened),
                None => Ok(()),
            },
        }
    }

    fn guest_at(&self, connection: u32) -> Option<usize> {
        let mut guests = self.guests.iter();
        guests.position(|guest| guest.connection == Some(connection))
    }

    fn on_message(
        &mut self,
        connection: u32,
        message: Message,
        happened: &mut Happened,
    ) -> Result<(), Wrong> {
        // Everything but the request to join needs the host's yes first.
        let Some(at) = self.guest_at(connection) else {
            let Message::Note(Note::Join { name, ticket }) = message else {
                return Err(Wrong);
            };
            if self.asking.iter().any(|it| it.connection == connection) {
                return Err(Wrong);
            }
            return self.on_join(connection, &name, ticket.as_deref());
        };
        match message {
            Message::Note(Note::Place { place }) => {
                // Only what is needed goes on to the others.
                let place = place.filter(|place| {
                    serde_json::to_string(place).is_ok_and(|text| text.len() <= 1000)
                });
                self.guests[at].place = place;
                self.tell_place(at);
                Ok(())
            }
            Message::Have(have) => {
                let missing = self.files.missing(&have)?;
                self.send(connection, &Message::Change(missing));
                Ok(())
            }
            // Decided here, whatever the guest's own app allows.
            Message::Change(change) if self.guests[at].member.role == Role::Edit => {
                let id = self.guests[at].member.id;
                if self.files.accept(&change, Some(id)).is_err() {
                    // These files may be damaged now. Everyone gets the last good ones.
                    self.repair();
                    happened.replaced = true;
                    return Err(Wrong);
                }
                happened.files = true;
                self.collect();
                Ok(())
            }
            Message::Change(_) | Message::Note(Note::Unknown) => Ok(()),
            _ => Err(Wrong),
        }
    }

    fn repair(&mut self) {
        let mut files = Files::default();
        for (id, file) in self.files.known() {
            files.put(id, file.clone());
        }
        files.set_name(&self.files.name());
        files.take_updates();
        self.files = files;
        for at in 0..self.guests.len() {
            self.send_files(at);
        }
    }

    fn on_join(&mut self, connection: u32, name: &str, ticket: Option<&str>) -> Result<(), Wrong> {
        let mut guests = self.guests.iter();
        if let Some(at) = guests.position(|guest| Some(guest.ticket.as_str()) == ticket) {
            // The old connection may not have noticed yet that it is gone.
            if let Some(old) = self.guests[at].connection {
                self.drop(old);
            }
            self.welcome(at, connection, true);
            return Ok(());
        }
        let name = clean_name(name);
        if name.is_empty() {
            return Err(Wrong);
        }
        if self.closed || self.asking.len() >= MOST_WAITING || self.guests.len() >= MOST_GUESTS {
            self.refuse(connection);
            return Ok(());
        }
        let Some(Talk::Open(channel)) = self.talks.get(&connection) else {
            return Err(Wrong);
        };
        let code = channel.code().to_owned();
        self.asking.push(Asking {
            connection,
            name,
            code,
        });
        self.send(connection, &Message::Note(Note::Wait));
        Ok(())
    }

    pub fn let_in(&mut self, connection: u32, role: Role) {
        let mut all = self.asking.iter();
        let Some(at) = all.position(|it| it.connection == connection) else {
            return;
        };
        let asking = self.asking.remove(at);
        let id = self.next_id;
        self.next_id += 1;
        let used =
            |color: &usize| *color == 0 || self.guests.iter().any(|it| it.member.color == *color);
        let color = (0..COLORS)
            .find(|color| !used(color))
            .unwrap_or(id as usize % COLORS);
        self.guests.push(Guest {
            member: Member {
                id,
                name: self.free_name(&asking.name),
                color,
                role,
                away: false,
            },
            ticket: to_base64(&random::<16>()),
            connection: None,
            place: None,
            changes: Vec::new(),
        });
        self.welcome(self.guests.len() - 1, connection, false);
    }

    /// Nobody can pass for someone who is here already.
    fn free_name(&self, name: &str) -> String {
        let taken: Vec<_> = self
            .members()
            .iter()
            .map(|member| member.name.to_lowercase())
            .collect();
        let numbered = (2..).map(|number| format!("{name} ({number})"));
        let mut names = std::iter::once(name.to_owned()).chain(numbered);
        names
            .find(|name| !taken.contains(&name.to_lowercase()))
            .expect("there is always another number")
    }

    fn welcome(&mut self, at: usize, connection: u32, again: bool) {
        if let Some(Talk::Open(channel)) = self.talks.get_mut(&connection) {
            channel.allow(LARGEST_FROM_GUEST);
        }
        let guest = &mut self.guests[at];
        guest.connection = Some(connection);
        guest.changes.clear();
        let id = guest.member.id;
        let may_edit = guest.member.role == Role::Edit;
        let note = Note::Welcome {
            id,
            name: guest.member.name.clone(),
            ticket: guest.ticket.clone(),
            again,
        };
        self.send(connection, &Message::Note(note));
        self.tell_members();
        let others = self.places().into_iter().filter(|(other, _)| *other != id);
        let mut places = vec![Whereabouts {
            id: 0,
            place: self.place.clone(),
        }];
        places.extend(others.map(|(id, place)| Whereabouts {
            id,
            place: Some(place),
        }));
        self.send(connection, &Message::Note(Note::Places { places }));
        // Each side sends what the other one missed.
        if again && may_edit {
            self.send(connection, &Message::Have(self.files.have()));
        } else {
            self.send_files(at);
        }
    }

    fn send_files(&mut self, at: usize) {
        self.collect();
        self.guests[at].changes.clear();
        if let Some(connection) = self.guests[at].connection {
            self.send(connection, &Message::Files(self.files.all()));
        }
    }

    pub fn refuse(&mut self, connection: u32) {
        self.say_and_close(connection, Note::Refused);
    }

    pub fn remove(&mut self, id: u32) {
        let mut guests = self.guests.iter();
        let Some(at) = guests.position(|guest| guest.member.id == id) else {
            return;
        };
        let guest = self.guests.remove(at);
        if let Some(connection) = guest.connection {
            self.say_and_close(connection, Note::Removed);
        }
        self.tell_members();
    }

    pub fn change_role(&mut self, id: u32, role: Role) {
        let mut guests = self.guests.iter();
        let Some(at) = guests.position(|it| it.member.id == id && it.member.role != role) else {
            return;
        };
        self.guests[at].member.role = role;
        self.tell_members();
        // What the guest wrote meanwhile was not taken. This brings back the same files
        // for both.
        self.send_files(at);
    }

    pub fn set_closed(&mut self, closed: bool) {
        self.closed = closed;
        if closed {
            for asking in self.asking.clone() {
                self.refuse(asking.connection);
            }
        }
    }

    pub fn move_to(&mut self, place: Option<Place>) {
        if self.place == place {
            return;
        }
        self.place.clone_from(&place);
        // A position in letters that the others don't have yet means nothing.
        self.flush();
        let places = vec![Whereabouts { id: 0, place }];
        self.tell_all(&Note::Places { places }, None);
    }

    /// Notes what this person changed, for the next moment.
    pub fn changed(&mut self) {
        self.collect();
    }

    fn collect(&mut self) {
        for (from, update) in self.files.take_updates() {
            for guest in &mut self.guests {
                if guest.connection.is_some() && from != Some(guest.member.id) {
                    guest.changes.push(update.clone());
                    self.flush.get_or_insert_with(|| Instant::now() + PAUSE);
                }
            }
        }
    }

    fn flush(&mut self) {
        self.collect();
        self.flush = None;
        for at in 0..self.guests.len() {
            let changes = std::mem::take(&mut self.guests[at].changes);
            if let Some(connection) = self.guests[at].connection
                && !changes.is_empty()
            {
                self.send(connection, &Message::Change(merge(changes)));
            }
        }
    }

    /// Has to be called often, such as every 50 ms.
    pub fn tick(&mut self, now: Instant) {
        self.wire.tick(now);
        let late = |talk: &Talk| matches!(talk, Talk::Greeting(end) if *end <= now);
        let silent: Vec<_> = self.talks.iter().filter(|(_, it)| late(it)).collect();
        for connection in silent.into_iter().map(|(at, _)| *at).collect::<Vec<_>>() {
            self.drop(connection);
        }
        if self.flush.is_some_and(|at| at <= now) {
            self.flush();
        }
    }

    /// Says to everyone that it is over.
    pub fn stop(&mut self) {
        self.flush();
        for connection in self.talks.keys().copied().collect::<Vec<_>>() {
            self.say_and_close(connection, Note::Ended);
        }
        self.guests.clear();
        self.connected = false;
        self.wire.stop();
    }

    fn tell_all(&mut self, note: &Note, except: Option<usize>) {
        let message = Message::Note(note.clone());
        let to: Vec<_> = self
            .guests
            .iter()
            .enumerate()
            .filter(|(at, _)| Some(*at) != except)
            .filter_map(|(_, guest)| guest.connection)
            .collect();
        for connection in to {
            self.send(connection, &message);
        }
    }

    fn tell_members(&mut self) {
        let members = self.members();
        self.tell_all(&Note::Members { members }, None);
    }

    fn tell_place(&mut self, at: usize) {
        let guest = &self.guests[at];
        let id = guest.member.id;
        let place = guest.place.clone().filter(|_| guest.connection.is_some());
        // The letters that the place is in go first.
        self.flush();
        let places = vec![Whereabouts { id, place }];
        self.tell_all(&Note::Places { places }, Some(at));
    }

    fn send(&mut self, connection: u32, message: &Message) {
        if let Some(Talk::Open(channel)) = self.talks.get_mut(&connection) {
            let sealed = channel.seal(message);
            let all: Vec<_> = sealed.into_iter().map(|it| (connection, it)).collect();
            self.send_to(&all);
        }
    }

    fn send_to(&self, all: &[(u32, Vec<u8>)]) {
        let mut batch = Vec::new();
        for (connection, bytes) in all {
            if !batch.is_empty() && batch.len() + bytes.len() > MOST_AT_ONCE {
                self.wire.say(Said::Bytes(std::mem::take(&mut batch)));
            }
            batch.extend_from_slice(&connection.to_be_bytes());
            batch.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            batch.extend_from_slice(bytes);
        }
        self.wire.say(Said::Bytes(batch));
    }

    fn close(&self, connection: u32) {
        let text = serde_json::json!({ "close": connection }).to_string();
        self.wire.say(Said::Text(text));
    }

    fn say_and_close(&mut self, connection: u32, note: Note) {
        self.send(connection, &Message::Note(note));
        self.talks.remove(&connection);
        self.asking.retain(|it| it.connection != connection);
        self.close(connection);
    }

    fn drop(&mut self, connection: u32) {
        self.leave(connection);
        self.close(connection);
    }

    fn leave(&mut self, connection: u32) {
        self.talks.remove(&connection);
        self.asking.retain(|it| it.connection != connection);
        if let Some(at) = self.guest_at(connection) {
            let guest = &mut self.guests[at];
            guest.connection = None;
            guest.changes.clear();
            self.tell_place(at);
            self.tell_members();
        }
    }
}
