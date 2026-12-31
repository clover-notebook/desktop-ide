//! The connection to the relay, `helper/together/relay.js` of the web IDE. It comes back by
//! itself after a pause in the network. What goes through it is encrypted already.

use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use clover_web::{Event, Said, Socket};

use crate::{ORIGIN, random};

const PROTOCOL: &str = "clover-together-1";
const SLOWEST: Duration = Duration::from_secs(15);
/// Someone who has just clicked on a link wants to know soon.
const SLOWEST_AT_FIRST: Duration = Duration::from_millis(1500);
const FIRST_ATTEMPTS: u32 = 6;

/// Something that happened, and the number of the connection that it is about.
pub type News = (u32, Event);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    NoHost,
    Full,
    Lost,
}

impl Closed {
    fn of(code: Option<u16>) -> Self {
        match code {
            Some(4404) => Self::NoHost,
            Some(4429) => Self::Full,
            _ => Self::Lost,
        }
    }
}

#[derive(Debug)]
pub enum Heard {
    Open,
    Text(String),
    Bytes(Vec<u8>),
    Closed(Closed),
}

pub struct Wire {
    address: String,
    protocols: Vec<String>,
    news: Sender<News>,
    socket: Option<Socket>,
    number: u32,
    attempts: u32,
    reached: bool,
    retry: Option<Instant>,
}

impl Wire {
    /// Starts to connect. Everything that comes out of the receiver has to go to `hear`.
    pub fn open(relay: &str, room: &str, token: Option<&str>) -> (Self, Receiver<News>) {
        let (news, receiver) = async_channel::unbounded();
        let mut protocols = vec![PROTOCOL.to_owned()];
        protocols.extend(token.map(|token| format!("host.{token}")));
        let mut wire = Self {
            address: format!("{}/room/{room}", relay.trim_end_matches('/')),
            protocols,
            news,
            socket: None,
            number: 0,
            attempts: 0,
            reached: false,
            retry: None,
        };
        wire.connect();
        (wire, receiver)
    }

    fn connect(&mut self) {
        self.number += 1;
        self.retry = None;
        let (number, news) = (self.number, self.news.clone());
        self.socket = Some(Socket::open(
            &self.address,
            ORIGIN,
            self.protocols.clone(),
            "ping",
            move |event| news.try_send((number, event)).is_ok(),
        ));
    }

    pub fn hear(&mut self, (number, event): News) -> Option<Heard> {
        if number != self.number || self.socket.is_none() {
            return None;
        }
        match event {
            Event::Open => Some(Heard::Open),
            Event::Said(Said::Text(text)) if text == "pong" => None,
            Event::Said(Said::Text(text)) => Some(Heard::Text(text)),
            Event::Said(Said::Bytes(bytes)) => Some(Heard::Bytes(bytes)),
            Event::Closed(code) => {
                self.lose();
                Some(Heard::Closed(Closed::of(code)))
            }
        }
    }

    /// Drops the connection. A new one follows after a while.
    pub fn lose(&mut self) {
        self.socket = None;
        let longest = if self.reached || self.attempts >= FIRST_ATTEMPTS {
            SLOWEST
        } else {
            SLOWEST_AT_FIRST
        };
        let wait = longest.min(Duration::from_millis(500 << self.attempts.min(5)));
        self.attempts += 1;
        // Not everyone at the same moment.
        let [chance] = random::<1>();
        self.retry = Some(Instant::now() + wait.mul_f32(0.7 + f32::from(chance) / 255. * 0.6));
    }

    /// Connects again when it is time.
    pub fn tick(&mut self, now: Instant) {
        if self.retry.is_some_and(|at| at <= now) {
            self.connect();
        }
    }

    /// The other side is really there, so the next pause starts short again.
    pub fn settled(&mut self) {
        self.attempts = 0;
        self.reached = true;
    }

    pub fn say(&self, it: Said) {
        if let Some(socket) = &self.socket {
            socket.say(it);
        }
    }

    /// Ends it after everything that was said.
    pub fn stop(&mut self) {
        self.socket = None;
        self.retry = None;
    }
}
