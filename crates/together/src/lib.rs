//! Several people write in the same files at the same time, in this app or in the web IDE.
//!
//! Everyone is only connected to the computer of the person who shares, through a relay
//! that passes on what it can't read. So that computer alone decides who gets in and whose
//! changes count. All of this follows `src/together` of the web IDE: change both together.

pub mod channel;
mod check;
pub mod files;
pub mod folder;
pub mod guest;
pub mod host;
pub mod link;
pub mod lock;
pub mod messages;
mod order;
pub mod wire;

/// Our relay at Cloudflare. While it doesn't let this app in, this is `None`, and
/// nobody sees anything of coding together.
pub const RELAY: Option<&str> = Some("wss://clover-together.slaker.workers.dev");
/// How this app introduces itself there. A browser says the address of its page.
pub const ORIGIN: &str = "clover-notebook://desktop";

/// How many people can join.
pub const MOST_GUESTS: usize = 15;
/// Folders with more than this aren't shared.
pub const MOST_BYTES: usize = 20 * 1024 * 1024;
pub const MOST_FILES: usize = 3000;

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD as BASE64;

fn to_base64(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    BASE64.decode(text).ok()
}

/// Bytes that nobody can guess.
fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    aws_lc_rs::rand::fill(&mut bytes).expect("the system gives random numbers");
    bytes
}
