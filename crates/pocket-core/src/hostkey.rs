//! Host-key pinning: trust on first use, confirmed by the user, and a hard stop on any change.
//!
//! A pin is keyed by (host, port). The first connection to an address has no pin: the app shows
//! the SHA-256 fingerprint and connects only after the user confirms it. From then on the presented
//! key must equal the pinned key exactly; anything else (another key, another algorithm, a
//! certificate) is a mismatch and the connection is refused. There is no "connect anyway": a pin
//! changes only through [`forget`], a separate action the user takes on purpose.

use russh::keys::{HashAlg, PublicKey};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPin {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    /// OpenSSH form, for example `SHA256:uX9a...` (no padding).
    pub fingerprint: String,
    pub public_openssh: String,
    pub pinned_at: i64,
}

/// The key a server presented during a connection attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentedKey {
    pub algorithm: String,
    pub fingerprint: String,
    pub public_openssh: String,
}

impl PresentedKey {
    pub fn from_public_key(key: &PublicKey) -> Self {
        let mut bare = key.clone();
        bare.set_comment("");
        PresentedKey {
            algorithm: key.algorithm().as_str().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            public_openssh: bare.to_openssh().unwrap_or_default().trim().to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Verdict {
    /// The presented key equals the pin.
    Trusted,
    /// No pin for this address yet: ask the user.
    Unknown { presented: PresentedKey },
    /// A pin exists and the presented key differs: refuse.
    Mismatch { pinned: HostPin, presented: PresentedKey },
}

pub fn normalize_host(host: &str) -> String {
    host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase()
}

pub fn find_pin<'a>(pins: &'a [HostPin], host: &str, port: u16) -> Option<&'a HostPin> {
    let host = normalize_host(host);
    pins.iter().find(|p| p.host == host && p.port == port)
}

pub fn verify(pins: &[HostPin], host: &str, port: u16, presented: &PresentedKey) -> Verdict {
    match find_pin(pins, host, port) {
        None => Verdict::Unknown { presented: presented.clone() },
        Some(pin) => {
            // Compare the full public key, not only the fingerprint text.
            if pin.algorithm == presented.algorithm && pin.public_openssh == presented.public_openssh {
                Verdict::Trusted
            } else {
                Verdict::Mismatch { pinned: pin.clone(), presented: presented.clone() }
            }
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PinError {
    #[error("this address already has a pinned key; forget it first")]
    AlreadyPinned,
    #[error("the key to pin is not the one the server presented")]
    NotPresented,
}

/// Pins `presented` for (host, port). `expected_fingerprint` is the fingerprint the user saw and
/// confirmed; it must match, so a key the user never saw cannot be pinned through this call.
pub fn pin(
    pins: &mut Vec<HostPin>,
    host: &str,
    port: u16,
    presented: &PresentedKey,
    expected_fingerprint: &str,
    now: i64,
) -> Result<HostPin, PinError> {
    if presented.fingerprint != expected_fingerprint {
        return Err(PinError::NotPresented);
    }
    if find_pin(pins, host, port).is_some() {
        return Err(PinError::AlreadyPinned);
    }
    let pin = HostPin {
        host: normalize_host(host),
        port,
        algorithm: presented.algorithm.clone(),
        fingerprint: presented.fingerprint.clone(),
        public_openssh: presented.public_openssh.clone(),
        pinned_at: now,
    };
    pins.push(pin.clone());
    Ok(pin)
}

/// Removes the pin of (host, port). Returns whether one existed.
pub fn forget(pins: &mut Vec<HostPin>, host: &str, port: u16) -> bool {
    let host = normalize_host(host);
    let before = pins.len();
    pins.retain(|p| !(p.host == host && p.port == port));
    pins.len() != before
}

/// Splits a fingerprint into groups of four for reading aloud or comparing on two screens.
pub fn grouped(fingerprint: &str) -> String {
    let body = fingerprint.strip_prefix("SHA256:").unwrap_or(fingerprint);
    let groups: Vec<String> = body.chars().collect::<Vec<_>>().chunks(4).map(|c| c.iter().collect()).collect();
    groups.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::{Algorithm, PrivateKey};

    fn presented() -> (PresentedKey, PresentedKey) {
        let a = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let b = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        (PresentedKey::from_public_key(a.public_key()), PresentedKey::from_public_key(b.public_key()))
    }

    #[test]
    fn first_contact_is_unknown_then_trusted_after_pinning() {
        let (a, _) = presented();
        let mut pins = Vec::new();
        assert!(matches!(verify(&pins, "Example.org", 22, &a), Verdict::Unknown { .. }));
        pin(&mut pins, "Example.org", 22, &a, &a.fingerprint, 1).unwrap();
        assert_eq!(verify(&pins, "example.org", 22, &a), Verdict::Trusted);
    }

    #[test]
    fn a_changed_key_is_a_mismatch() {
        let (a, b) = presented();
        let mut pins = Vec::new();
        pin(&mut pins, "h", 22, &a, &a.fingerprint, 1).unwrap();
        match verify(&pins, "h", 22, &b) {
            Verdict::Mismatch { pinned, presented } => {
                assert_eq!(pinned.fingerprint, a.fingerprint);
                assert_eq!(presented.fingerprint, b.fingerprint);
            }
            other => panic!("expected a mismatch, got {other:?}"),
        }
    }

    #[test]
    fn same_fingerprint_text_with_another_key_body_is_still_a_mismatch() {
        let (a, b) = presented();
        let mut pins = Vec::new();
        pin(&mut pins, "h", 22, &a, &a.fingerprint, 1).unwrap();
        let forged = PresentedKey { fingerprint: a.fingerprint.clone(), ..b };
        assert!(matches!(verify(&pins, "h", 22, &forged), Verdict::Mismatch { .. }));
    }

    #[test]
    fn pins_are_per_port() {
        let (a, b) = presented();
        let mut pins = Vec::new();
        pin(&mut pins, "h", 22, &a, &a.fingerprint, 1).unwrap();
        assert!(matches!(verify(&pins, "h", 2222, &b), Verdict::Unknown { .. }));
    }

    #[test]
    fn cannot_pin_a_key_the_user_did_not_see() {
        let (a, b) = presented();
        let mut pins = Vec::new();
        assert_eq!(pin(&mut pins, "h", 22, &a, &b.fingerprint, 1), Err(PinError::NotPresented));
        assert!(pins.is_empty());
    }

    #[test]
    fn cannot_pin_over_an_existing_pin_without_forgetting() {
        let (a, b) = presented();
        let mut pins = Vec::new();
        pin(&mut pins, "h", 22, &a, &a.fingerprint, 1).unwrap();
        assert_eq!(pin(&mut pins, "h", 22, &b, &b.fingerprint, 2), Err(PinError::AlreadyPinned));
        assert!(forget(&mut pins, "H", 22));
        assert!(!forget(&mut pins, "h", 22));
        pin(&mut pins, "h", 22, &b, &b.fingerprint, 3).unwrap();
        assert_eq!(verify(&pins, "h", 22, &b), Verdict::Trusted);
    }

    #[test]
    fn fingerprints_look_like_openssh() {
        let (a, _) = presented();
        assert!(a.fingerprint.starts_with("SHA256:"));
        assert_eq!(a.fingerprint.len(), 7 + 43);
        assert_eq!(a.algorithm, "ssh-ed25519");
        assert!(a.public_openssh.starts_with("ssh-ed25519 AAAA"));
        assert_eq!(grouped("SHA256:abcdefghij"), "abcd efgh ij");
    }
}
