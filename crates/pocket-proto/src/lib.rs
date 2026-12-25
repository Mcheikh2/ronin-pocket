//! Shared wire types, input rules and HTTP framing for Ronin Pocket and pocket-agent.

pub mod api;
pub mod fsutil;
pub mod http;
pub mod logtext;
#[cfg(any(test, feature = "test-support"))]
pub mod testdir;
pub mod validate;

pub use api::*;

/// Default loopback port of pocket-agent on a server. The app reaches it through SSH direct-tcpip,
/// so it never needs to be open to the network.
pub const DEFAULT_AGENT_PORT: u16 = 47261;

/// Unix time in milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
