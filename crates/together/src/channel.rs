//! Encrypted messages in both directions, one after the other.

use crate::lock::{Lock, Wrong};
use crate::messages::{Joiner, Message, pieces};

pub struct Channel {
    lock: Lock,
    joiner: Joiner,
}

impl Channel {
    pub fn new(lock: Lock, largest: usize) -> Self {
        Self {
            lock,
            joiner: Joiner::new(largest),
        }
    }

    pub fn code(&self) -> &str {
        &self.lock.code
    }

    /// From now on, messages can have this many bytes.
    pub fn allow(&mut self, largest: usize) {
        self.joiner.largest = largest;
    }

    /// What to send for a message.
    pub fn seal(&mut self, message: &Message) -> Vec<Vec<u8>> {
        pieces(&message.encode())
            .map(|piece| self.lock.seal(piece))
            .collect()
    }

    /// A message, once all of it is here. After a failure nothing else counts.
    pub fn open(&mut self, bytes: Vec<u8>) -> Result<Option<Message>, Wrong> {
        let whole = self.joiner.add(&self.lock.open(bytes)?)?;
        whole.map(|whole| Message::decode(&whole)).transpose()
    }
}
