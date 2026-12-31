//! Connects to servers, the same way for every part of the app. Nothing here says
//! anything about the user.

mod download;
mod socket;

use std::sync::Arc;
use std::time::Duration;

pub use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

pub use download::{Failure, download, download_with_key};
pub use socket::{Event, Said, Socket};

/// `limit` is the time for a whole answer. A download has none, only for the first
/// words of the server.
pub fn agent(https_only: bool, limit: Option<Duration>) -> Agent {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let tls = TlsConfig::builder()
        // Schools and companies add certificates of their own to the system.
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(https_only)
        .http_status_as_error(false)
        .timeout_global(limit)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent("Clover-Notebook")
        .build()
        .new_agent()
}
