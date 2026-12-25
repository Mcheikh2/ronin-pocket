//! Ronin Pocket core: everything the app does that is not drawing.
//!
//! * [`vault`] and [`store`]: the encrypted file with keys, servers, host-key pins and tokens.
//! * [`hostkey`]: trust on first use with confirmation; a changed key blocks.
//! * [`keys`]: ed25519 keys generated on the device.
//! * [`ssh`]: the russh client with that policy, exec, streaming and loopback tunnels.
//! * [`agentless`]: health, services and logs from standard Linux commands.
//! * [`agent_client`]: the pocket-agent API through a tunnel.
//! * [`monitor`]: one refresh of a server, and following a log.
//! * [`throttle`]: delays after wrong PINs.

// SshError carries the presented and pinned host keys so the app can show them; it is returned
// at most once per connection attempt, so its size does not matter and boxing would only add noise.
#![allow(clippy::result_large_err)]

pub mod agent_client;
pub mod agentless;
pub mod hostkey;
pub mod keys;
pub mod monitor;
pub mod ssh;
pub mod store;
pub mod throttle;
pub mod vault;

pub use pocket_proto as proto;
