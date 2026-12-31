//! The encryption between the host and one guest. The relay, and whoever runs or watches
//! it, only sees what this makes.
//!
//! The host has a key pair for one session and each guest one for one connection (ECDH,
//! P-256). What both work out from them, together with the secret of the invitation, gives
//! a key for each direction (HKDF, SHA-256):
//!
//! - The link holds a hash of the host's public key, so the relay can't pose as the host.
//! - Without the secret, nobody gets a key that the host can use.
//! - Private keys are only in memory, so a link that leaks later opens no recorded session.
//!
//! Messages are encrypted with AES-GCM and numbered in order. One that is changed, repeated,
//! left out or moved ends the connection. `lock.ts` of the web IDE does exactly the same.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, UnparsedPublicKey, agree};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};

use crate::link::Invitation;
use crate::{random, to_base64};

const VERSION: u8 = 1;
const LABEL: &str = "clover-together 1 ";
/// A public key and a byte before it.
pub const HELLO: usize = 66;

/// Something isn't what the other side would have sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong;

fn hash(bytes: &[u8]) -> [u8; 32] {
    let hash = digest(&SHA256, bytes);
    hash.as_ref().try_into().expect("it has 32 bytes")
}

struct Pair {
    private: PrivateKey,
    public: Vec<u8>,
}

impl Pair {
    fn new() -> Self {
        let private = PrivateKey::generate(&ECDH_P256).expect("the system gives random numbers");
        let public = private.compute_public_key().expect("the key is new");
        Self {
            private,
            public: public.as_ref().to_vec(),
        }
    }

    /// The first message of both sides: a public key, which is no secret.
    fn hello(&self) -> Vec<u8> {
        [&[VERSION], self.public.as_slice()].concat()
    }
}

fn read_hello(bytes: &[u8]) -> Result<&[u8], Wrong> {
    match bytes {
        [VERSION, key @ ..] if bytes.len() == HELLO => Ok(key),
        _ => Err(Wrong),
    }
}

/// What the person who shares has for one session.
pub struct HostKeys {
    pair: Pair,
    /// Proves to the relay that the room is ours.
    pub(crate) token: String,
    pub invitation: Invitation,
}

impl Default for HostKeys {
    fn default() -> Self {
        let pair = Pair::new();
        let token = to_base64(&random::<32>());
        // The relay works it out in the same way, so it need not remember tokens.
        let room = hash(format!("clover-together room {token}").as_bytes());
        let start = |hash: [u8; 32]| hash[..16].try_into().expect("it has 32 bytes");
        Self {
            invitation: Invitation {
                room: start(room),
                host: start(hash(&pair.public)),
                secret: random(),
            },
            pair,
            token,
        }
    }
}

impl HostKeys {
    pub fn hello(&self) -> Vec<u8> {
        self.pair.hello()
    }

    /// The host's side of a new connection, from the guest's first message.
    pub fn accept(&self, hello: &[u8]) -> Result<Lock, Wrong> {
        let guest = read_hello(hello)?;
        let all = derive(
            &self.pair,
            guest,
            &self.invitation,
            &self.pair.public,
            guest,
        )?;
        Ok(Lock::new(&all.to_guest, &all.to_host, all.code))
    }
}

/// The guest's side of one connection, until the host has answered.
pub struct Greeting {
    pair: Pair,
    invitation: Invitation,
}

impl Greeting {
    pub fn new(invitation: &Invitation) -> Self {
        Self {
            pair: Pair::new(),
            invitation: invitation.clone(),
        }
    }

    pub fn hello(&self) -> Vec<u8> {
        self.pair.hello()
    }

    /// Takes the host's first message. Fails if someone else answered in the host's place.
    pub fn finish(&self, answer: &[u8]) -> Result<Lock, Wrong> {
        let host = read_hello(answer)?;
        if hash(host)[..16] != self.invitation.host {
            return Err(Wrong);
        }
        let all = derive(&self.pair, host, &self.invitation, host, &self.pair.public)?;
        Ok(Lock::new(&all.to_host, &all.to_guest, all.code))
    }
}

struct Derived {
    to_guest: [u8; 32],
    to_host: [u8; 32],
    code: String,
}

struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(
    own: &Pair,
    other: &[u8],
    invitation: &Invitation,
    host: &[u8],
    guest: &[u8],
) -> Result<Derived, Wrong> {
    // This refuses a point that isn't on the curve.
    let input = agree(
        &own.private,
        UnparsedPublicKey::new(&ECDH_P256, other),
        Wrong,
        |shared| Ok([shared, &invitation.secret].concat()),
    )?;
    // Ties the keys to this room and to these two public keys.
    let place = format!("{LABEL}{}", invitation.room());
    let transcript = hash(&[place.as_bytes(), host, guest].concat());
    let base = Salt::new(HKDF_SHA256, &transcript).extract(&input);
    let fill = |purpose: &str, to: &mut [u8]| {
        let info = [LABEL.as_bytes(), purpose.as_bytes()];
        let made = base.expand(&info, Length(to.len()));
        made.and_then(|made| made.fill(to)).map_err(|_| Wrong)
    };
    let (mut to_guest, mut to_host, mut code) = ([0; 32], [0; 32], [0; 4]);
    fill("to guest", &mut to_guest)?;
    fill("to host", &mut to_host)?;
    fill("code", &mut code)?;
    Ok(Derived {
        to_guest,
        to_host,
        code: format!("{:04}", u32::from_be_bytes(code) % 10_000),
    })
}

/// Encrypts and decrypts the messages of one connection, in their order.
pub struct Lock {
    outgoing: LessSafeKey,
    incoming: LessSafeKey,
    sent: u64,
    received: u64,
    /// The same four digits on both sides, for people to compare.
    pub code: String,
}

/// Each key encrypts in one direction only, so a number is never used twice.
fn numbered(count: &mut u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&count.to_be_bytes());
    *count += 1;
    Nonce::assume_unique_for_key(bytes)
}

impl Lock {
    fn new(outgoing: &[u8; 32], incoming: &[u8; 32], code: String) -> Self {
        let key = |bytes: &[u8]| {
            LessSafeKey::new(UnboundKey::new(&AES_256_GCM, bytes).expect("it has 32 bytes"))
        };
        Self {
            outgoing: key(outgoing),
            incoming: key(incoming),
            sent: 0,
            received: 0,
            code,
        }
    }

    pub fn seal(&mut self, mut bytes: Vec<u8>) -> Vec<u8> {
        let number = numbered(&mut self.sent);
        self.outgoing
            .seal_in_place_append_tag(number, Aad::empty(), &mut bytes)
            .expect("messages are short");
        bytes
    }

    /// Fails if this isn't exactly the next message of the other side.
    pub fn open(&mut self, mut bytes: Vec<u8>) -> Result<Vec<u8>, Wrong> {
        let number = numbered(&mut self.received);
        let length = self
            .incoming
            .open_in_place(number, Aad::empty(), &mut bytes)
            .map_err(|_| Wrong)?
            .len();
        bytes.truncate(length);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Lock, Lock) {
        let keys = HostKeys::default();
        let guest = Greeting::new(&keys.invitation);
        let host = keys.accept(&guest.hello()).unwrap();
        (host, guest.finish(&keys.hello()).unwrap())
    }

    #[test]
    fn both_sides_have_the_same_keys_and_code() {
        let (mut host, mut guest) = pair();
        assert_eq!(host.code, guest.code);
        assert_eq!(host.code.len(), 4);
        for text in ["one", "two"] {
            let sealed = host.seal(text.into());
            assert_eq!(guest.open(sealed).unwrap(), text.as_bytes());
            let sealed = guest.seal(text.into());
            assert_eq!(host.open(sealed).unwrap(), text.as_bytes());
        }
        // The keys differ for each direction, so nothing can be sent back.
        let sealed = host.seal("one".into());
        assert_eq!(host.open(sealed), Err(Wrong));
    }

    #[test]
    fn changed_repeated_and_dropped_messages_are_noticed() {
        let (mut host, mut guest) = pair();
        let mut sealed = host.seal("text".into());
        sealed[0] ^= 1;
        assert_eq!(guest.open(sealed), Err(Wrong));

        let (mut host, mut guest) = pair();
        let sealed = host.seal("text".into());
        assert!(guest.open(sealed.clone()).is_ok());
        assert_eq!(guest.open(sealed), Err(Wrong));

        let (mut host, mut guest) = pair();
        host.seal("text".into());
        let second = host.seal("text".into());
        assert_eq!(guest.open(second), Err(Wrong));
    }

    #[test]
    fn keys_need_the_right_host_secret_room_and_a_real_point() {
        let keys = HostKeys::default();
        let guest = Greeting::new(&keys.invitation);
        assert!(guest.finish(&HostKeys::default().hello()).is_err());

        for change in [
            |it: &mut Invitation| it.secret[0] ^= 1,
            |it: &mut Invitation| it.room[0] ^= 1,
        ] {
            let mut other = keys.invitation.clone();
            change(&mut other);
            let guest = Greeting::new(&other);
            let mut host = keys.accept(&guest.hello()).unwrap();
            let mut guest = guest.finish(&keys.hello()).unwrap();
            assert_eq!(host.open(guest.seal("text".into())), Err(Wrong));
        }

        let mut hello = guest.hello();
        hello[40] ^= 1;
        assert!(keys.accept(&hello).is_err());
        let mut newer = guest.hello();
        newer[0] = 2;
        assert!(keys.accept(&newer).is_err());
        assert!(keys.accept(&[]).is_err());
        assert!(keys.accept(&guest.hello()[..65]).is_err());
    }
}
