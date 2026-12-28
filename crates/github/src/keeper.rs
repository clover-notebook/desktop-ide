//! Has the key of the person who is signed in while the app runs, and renews it in
//! time. Several threads can ask for it.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::sign_in::Keys;
use crate::web::{Key, Problem, Server};

pub struct Keeper {
    pub server: Server,
    pub client: String,
    keys: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    keys: Option<Keys>,
    /// They are other ones than those in the safe of the system.
    are_new: bool,
}

/// In seconds since 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

impl Keeper {
    pub fn new(server: Server, client: &str) -> Self {
        Self {
            server,
            client: client.to_owned(),
            keys: Mutex::default(),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn put(&self, keys: Option<Keys>) {
        *self.kept() = Kept {
            keys,
            are_new: false,
        };
    }

    /// A key that still works for a while. This may ask GitHub for a new one.
    pub fn key(&self) -> Result<Key, Problem> {
        // Others wait here, because old keys can only be exchanged once.
        let mut kept = self.kept();
        let keys = kept.keys.as_ref().ok_or(Problem::Key)?;
        if !keys.needs_renewal(now()) {
            return Ok(keys.access());
        }
        let keys = self.server.renew(&self.client, keys, now())?;
        let key = keys.access();
        *kept = Kept {
            keys: Some(keys),
            are_new: true,
        };
        Ok(key)
    }

    /// It is time for new keys.
    pub fn needs_renewal(&self) -> bool {
        let kept = self.kept();
        kept.keys
            .as_ref()
            .is_some_and(|keys| keys.needs_renewal(now()))
    }

    /// Takes the keys from the safe if they are newer. Another window of the app may have
    /// exchanged the old ones, which only works once.
    pub fn adopt(&self, keys: Keys) -> bool {
        let mut kept = self.kept();
        let is_newer = kept.keys.as_ref().is_some_and(|own| keys.is_newer(own));
        if is_newer {
            *kept = Kept {
                keys: Some(keys),
                are_new: false,
            };
        }
        is_newer
    }

    /// Keys that have to go into the safe of the system.
    pub fn new_keys(&self) -> Option<Keys> {
        let mut kept = self.kept();
        std::mem::take(&mut kept.are_new)
            .then(|| kept.keys.clone())
            .flatten()
    }
}
