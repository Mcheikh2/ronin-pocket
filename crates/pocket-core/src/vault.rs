//! The encrypted vault: one file that holds every secret and every trust decision of the app.
//!
//! Format (version 1), all integers little-endian:
//!
//! ```text
//! offset size  field
//!      0    8  magic "RPVAULT\0"
//!      8    2  format version (1)
//!     10    1  KDF id (1 = Argon2id v1.3)
//!     11    1  reserved (0)
//!     12    4  Argon2 memory cost, KiB
//!     16    4  Argon2 time cost (iterations)
//!     20    4  Argon2 parallelism
//!     24   16  salt
//!     40   24  XChaCha20-Poly1305 nonce (fresh for every write)
//!     64    4  ciphertext length
//!     68    n  ciphertext + 16-byte Poly1305 tag
//! ```
//!
//! The 68 header bytes are the AEAD's associated data, so changing any of them (for example to
//! weaker KDF parameters) makes decryption fail. The plaintext is the JSON of
//! [`crate::store::VaultData`]. Writes go to a temporary file in the same folder, are flushed to
//! disk and then renamed over the old file, so an interrupted write leaves the old vault intact.

use std::fs;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::store::{SCHEMA_VERSION, VaultData};

pub const MAGIC: &[u8; 8] = b"RPVAULT\0";
pub const FORMAT_VERSION: u16 = 1;
const KDF_ARGON2ID: u8 = 1;
pub const HEADER_LEN: usize = 68;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
/// Plaintext larger than this is refused (a vault holds keys and settings, not files).
const MAX_PLAINTEXT: usize = 8 * 1024 * 1024;

pub const MIN_PIN_LEN: usize = 6;
pub const MAX_PIN_LEN: usize = 64;

/// Argon2id cost. [`KdfParams::STANDARD`] is what new vaults use; files that ask for less than
/// [`KdfParams::FLOOR`] or more than [`KdfParams::CEILING`] are refused before any work is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes, 1 lane.
    pub const STANDARD: KdfParams = KdfParams { m_cost_kib: 64 * 1024, t_cost: 3, p_cost: 1 };
    /// OWASP's minimum for Argon2id (19 MiB, 2 passes).
    pub const FLOOR: KdfParams = KdfParams { m_cost_kib: 19 * 1024, t_cost: 2, p_cost: 1 };
    /// Protects against a crafted file that would make unlocking eat memory and time: 256 MiB, 8 passes,
    /// 4 lanes, four times the standard memory and over twice its passes. Until 0.1.0 it was 1 GiB,
    /// 16 passes, 8 lanes, which let one unlock try take 1 GiB, too much for a phone.
    pub const CEILING: KdfParams = KdfParams { m_cost_kib: 256 * 1024, t_cost: 8, p_cost: 4 };

    fn check(&self, allow_weak: bool) -> Result<(), VaultError> {
        let floor_ok = self.m_cost_kib >= Self::FLOOR.m_cost_kib && self.t_cost >= Self::FLOOR.t_cost;
        let ceiling_ok = self.m_cost_kib <= Self::CEILING.m_cost_kib
            && self.t_cost <= Self::CEILING.t_cost
            && (1..=Self::CEILING.p_cost).contains(&self.p_cost);
        if !ceiling_ok || (!floor_ok && !allow_weak) || self.m_cost_kib < 8 * self.p_cost.max(1) || self.t_cost == 0 {
            return Err(VaultError::UnsupportedKdf(*self));
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("no vault exists yet")]
    Missing,
    #[error("a vault already exists")]
    AlreadyExists,
    #[error("this file is not a Ronin Pocket vault")]
    NotAVault,
    #[error("the vault was written by a newer version of Ronin Pocket (format {0}); update the app")]
    NewerVersion(u32),
    #[error("the vault file is damaged: {0}")]
    Damaged(String),
    #[error(
        "the vault asks for key-derivation settings outside the allowed range ({} KiB of memory, {} passes, {} lanes)",
        .0.m_cost_kib,
        .0.t_cost,
        .0.p_cost
    )]
    UnsupportedKdf(KdfParams),
    #[error("wrong PIN, or the vault file was changed")]
    WrongPinOrTampered,
    #[error("the PIN must be {MIN_PIN_LEN} to {MAX_PIN_LEN} characters without spaces at either end")]
    WeakPin,
    #[error("could not read or write the vault: {0}")]
    Io(#[from] std::io::Error),
}

/// A vault that has been unlocked: the decrypted data and the key to write it back.
pub struct UnlockedVault {
    path: PathBuf,
    key: Zeroizing<[u8; 32]>,
    salt: [u8; SALT_LEN],
    params: KdfParams,
    pub data: VaultData,
}

impl std::fmt::Debug for UnlockedVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnlockedVault").field("path", &self.path).field("params", &self.params).finish_non_exhaustive()
    }
}

pub fn check_pin(pin: &str) -> Result<(), VaultError> {
    let len = pin.chars().count();
    if !(MIN_PIN_LEN..=MAX_PIN_LEN).contains(&len) || pin.trim() != pin || pin.chars().any(char::is_control) {
        return Err(VaultError::WeakPin);
    }
    Ok(())
}

fn derive_key(pin: &str, salt: &[u8], params: KdfParams) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let p = Params::new(params.m_cost_kib, params.t_cost, params.p_cost, Some(32)).map_err(|_| VaultError::UnsupportedKdf(params))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, p);
    let mut key = Zeroizing::new([0u8; 32]);
    argon.hash_password_into(pin.as_bytes(), salt, key.as_mut()).map_err(|_| VaultError::UnsupportedKdf(params))?;
    Ok(key)
}

fn new_cipher(key: &[u8; 32]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.into())
}

fn header(params: KdfParams, salt: &[u8; SALT_LEN], nonce: &[u8; NONCE_LEN], ct_len: u32) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[0..8].copy_from_slice(MAGIC);
    h[8..10].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    h[10] = KDF_ARGON2ID;
    h[11] = 0;
    h[12..16].copy_from_slice(&params.m_cost_kib.to_le_bytes());
    h[16..20].copy_from_slice(&params.t_cost.to_le_bytes());
    h[20..24].copy_from_slice(&params.p_cost.to_le_bytes());
    h[24..40].copy_from_slice(salt);
    h[40..64].copy_from_slice(nonce);
    h[64..68].copy_from_slice(&ct_len.to_le_bytes());
    h
}

struct Parsed<'a> {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
    aad: &'a [u8],
    ciphertext: &'a [u8],
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn parse(bytes: &[u8], allow_weak: bool) -> Result<Parsed<'_>, VaultError> {
    if bytes.len() < MAGIC.len() || &bytes[..8] != MAGIC {
        return Err(VaultError::NotAVault);
    }
    if bytes.len() < 10 {
        return Err(VaultError::Damaged("the header is cut short".into()));
    }
    let version = u16::from_le_bytes([bytes[8], bytes[9]]);
    if version > FORMAT_VERSION {
        return Err(VaultError::NewerVersion(version as u32));
    }
    if version == 0 {
        return Err(VaultError::Damaged("format version 0".into()));
    }
    if bytes.len() < HEADER_LEN {
        return Err(VaultError::Damaged("the header is cut short".into()));
    }
    if bytes[10] != KDF_ARGON2ID || bytes[11] != 0 {
        return Err(VaultError::Damaged("unknown key-derivation id".into()));
    }
    let params = KdfParams { m_cost_kib: u32_at(bytes, 12), t_cost: u32_at(bytes, 16), p_cost: u32_at(bytes, 20) };
    params.check(allow_weak)?;
    let ct_len = u32_at(bytes, 64) as usize;
    if !(16..=MAX_PLAINTEXT + 16).contains(&ct_len) {
        return Err(VaultError::Damaged("impossible ciphertext length".into()));
    }
    if bytes.len() != HEADER_LEN + ct_len {
        return Err(VaultError::Damaged(format!(
            "expected {} bytes, found {} (the file was cut short or has extra bytes)",
            HEADER_LEN + ct_len,
            bytes.len()
        )));
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&bytes[24..40]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&bytes[40..64]);
    Ok(Parsed { params, salt, nonce, aad: &bytes[..HEADER_LEN], ciphertext: &bytes[HEADER_LEN..] })
}

pub use pocket_proto::fsutil::write_atomic;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl UnlockedVault {
    /// Creates a new vault at `path` with the standard KDF cost. Fails if a file is already there.
    pub fn create(path: &Path, pin: &str, data: VaultData) -> Result<Self, VaultError> {
        Self::create_with_params(path, pin, data, KdfParams::STANDARD)
    }

    /// Same as [`UnlockedVault::create`] with explicit KDF cost (tests use a cheap one).
    pub fn create_with_params(path: &Path, pin: &str, data: VaultData, params: KdfParams) -> Result<Self, VaultError> {
        check_pin(pin)?;
        params.check(true)?;
        if path.exists() {
            return Err(VaultError::AlreadyExists);
        }
        let mut salt = [0u8; SALT_LEN];
        rand::fill(&mut salt);
        let key = derive_key(pin, &salt, params)?;
        let vault = UnlockedVault { path: path.to_path_buf(), key, salt, params, data };
        vault.save()?;
        Ok(vault)
    }

    /// Opens and decrypts the vault. KDF settings below the floor are refused.
    pub fn open(path: &Path, pin: &str) -> Result<Self, VaultError> {
        Self::open_inner(path, pin, false)
    }

    /// Opens a vault created with test-only cheap KDF settings. Never used by the app.
    pub fn open_allowing_weak_kdf(path: &Path, pin: &str) -> Result<Self, VaultError> {
        Self::open_inner(path, pin, true)
    }

    fn open_inner(path: &Path, pin: &str, allow_weak: bool) -> Result<Self, VaultError> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(VaultError::Missing),
            Err(e) => return Err(e.into()),
        };
        let parsed = parse(&bytes, allow_weak)?;
        let key = derive_key(pin, &parsed.salt, parsed.params)?;
        let cipher = new_cipher(&key);
        let nonce = XNonce::from(parsed.nonce);
        let plaintext = Zeroizing::new(
            cipher.decrypt(&nonce, Payload { msg: parsed.ciphertext, aad: parsed.aad }).map_err(|_| VaultError::WrongPinOrTampered)?,
        );
        let data: VaultData =
            serde_json::from_slice(&plaintext).map_err(|e| VaultError::Damaged(format!("the decrypted contents are not valid: {e}")))?;
        if data.schema > SCHEMA_VERSION {
            return Err(VaultError::NewerVersion(data.schema));
        }
        Ok(UnlockedVault { path: path.to_path_buf(), key, salt: parsed.salt, params: parsed.params, data })
    }

    /// Encrypts the current data with a fresh nonce and replaces the file atomically.
    pub fn save(&self) -> Result<(), VaultError> {
        let plaintext = Zeroizing::new(serde_json::to_vec(&self.data).map_err(|e| VaultError::Damaged(e.to_string()))?);
        if plaintext.len() > MAX_PLAINTEXT {
            return Err(VaultError::Damaged("the vault contents are larger than 8 MiB".into()));
        }
        let mut nonce = [0u8; NONCE_LEN];
        rand::fill(&mut nonce);
        let ct_len = (plaintext.len() + 16) as u32;
        let head = header(self.params, &self.salt, &nonce, ct_len);
        let cipher = new_cipher(&self.key);
        let ciphertext = cipher
            .encrypt(&XNonce::from(nonce), Payload { msg: plaintext.as_slice(), aad: &head })
            .map_err(|_| VaultError::Damaged("encryption failed".into()))?;
        let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
        out.extend_from_slice(&head);
        out.extend_from_slice(&ciphertext);
        write_atomic(&self.path, &out)?;
        Ok(())
    }

    /// Re-encrypts under a new PIN with a new salt and the same KDF cost.
    pub fn change_pin(&mut self, old_pin: &str, new_pin: &str) -> Result<(), VaultError> {
        check_pin(new_pin)?;
        let check = derive_key(old_pin, &self.salt, self.params)?;
        if check.as_ref() != self.key.as_ref() {
            return Err(VaultError::WrongPinOrTampered);
        }
        let mut salt = [0u8; SALT_LEN];
        rand::fill(&mut salt);
        self.key = derive_key(new_pin, &salt, self.params)?;
        self.salt = salt;
        self.save()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn kdf_params(&self) -> KdfParams {
        self.params
    }
}

/// Reads only the header: whether a vault exists and with which KDF cost (no PIN needed).
pub fn inspect(path: &Path) -> Result<KdfParams, VaultError> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(VaultError::Missing),
        Err(e) => return Err(e.into()),
    };
    Ok(parse(&bytes, true)?.params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::VaultData;
    use pocket_proto::testdir::{TestDir, TestFile};

    /// Cheap settings so the tests run fast; [`UnlockedVault::open`] refuses them on purpose.
    const TEST_KDF: KdfParams = KdfParams { m_cost_kib: 64, t_cost: 1, p_cost: 1 };

    /// `vault.bin` in a fresh folder under the repository's `.scratch/test-tmp`, removed with the
    /// returned value (also when the test fails).
    fn scratch(name: &str) -> TestFile {
        TestDir::file(&format!("vault-{name}"), "vault.bin")
    }

    fn sample() -> VaultData {
        let mut d = VaultData::new(1_700_000_000_000);
        d.settings.refresh_seconds = 42;
        d
    }

    #[test]
    fn create_then_open_round_trips() {
        let path = scratch("round");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let v = UnlockedVault::open_allowing_weak_kdf(&path, "482915").unwrap();
        assert_eq!(v.data.settings.refresh_seconds, 42);
        assert_eq!(v.kdf_params(), TEST_KDF);
    }

    #[test]
    fn wrong_pin_is_refused() {
        let path = scratch("wrong");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        assert!(matches!(UnlockedVault::open_allowing_weak_kdf(&path, "482916"), Err(VaultError::WrongPinOrTampered)));
    }

    #[test]
    fn weak_kdf_is_refused_by_the_app_path() {
        let path = scratch("weak");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        assert!(matches!(UnlockedVault::open(&path, "482915"), Err(VaultError::UnsupportedKdf(_))));
    }

    #[test]
    fn standard_kdf_round_trips() {
        let path = scratch("standard");
        UnlockedVault::create(&path, "correct horse", sample()).unwrap();
        let v = UnlockedVault::open(&path, "correct horse").unwrap();
        assert_eq!(v.kdf_params(), KdfParams::STANDARD);
    }

    #[test]
    fn pins_that_are_too_short_or_padded_are_refused() {
        for bad in ["12345", " 123456", "123456 ", "12\n3456", &"9".repeat(65)] {
            assert!(matches!(check_pin(bad), Err(VaultError::WeakPin)), "{bad:?}");
        }
        assert!(check_pin("123456").is_ok());
        assert!(check_pin("long passphrase with spaces").is_ok());
    }

    #[test]
    fn every_flipped_byte_is_detected() {
        let path = scratch("flip");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let good = fs::read(&path).unwrap();
        // Every byte from the KDF id onwards: header (as associated data) and ciphertext.
        for i in 10..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x01;
            fs::write(&path, &bad).unwrap();
            let r = UnlockedVault::open_allowing_weak_kdf(&path, "482915");
            assert!(r.is_err(), "flipping byte {i} went unnoticed");
        }
    }

    #[test]
    fn truncated_and_extended_files_are_damaged() {
        let path = scratch("trunc");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let good = fs::read(&path).unwrap();
        for cut in [9, 20, HEADER_LEN - 1, HEADER_LEN, good.len() - 1] {
            fs::write(&path, &good[..cut]).unwrap();
            let r = UnlockedVault::open_allowing_weak_kdf(&path, "482915");
            assert!(matches!(r, Err(VaultError::Damaged(_))), "cut at {cut}: {r:?}");
        }
        let mut longer = good.clone();
        longer.push(0);
        fs::write(&path, &longer).unwrap();
        assert!(matches!(UnlockedVault::open_allowing_weak_kdf(&path, "482915"), Err(VaultError::Damaged(_))));
    }

    #[test]
    fn foreign_and_newer_files_are_named() {
        let path = scratch("foreign");
        fs::write(&path, b"{\"servers\":[]}").unwrap();
        assert!(matches!(UnlockedVault::open(&path, "482915"), Err(VaultError::NotAVault)));
        let mut newer = MAGIC.to_vec();
        newer.extend_from_slice(&2u16.to_le_bytes());
        newer.resize(HEADER_LEN + 32, 0);
        fs::write(&path, &newer).unwrap();
        assert!(matches!(UnlockedVault::open(&path, "482915"), Err(VaultError::NewerVersion(2))));
        assert!(matches!(UnlockedVault::open(&scratch("none"), "482915"), Err(VaultError::Missing)));
    }

    #[test]
    fn hostile_kdf_settings_are_refused_before_any_work() {
        let path = scratch("hostile");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        bytes[12..16].copy_from_slice(&(4u32 * 1024 * 1024).to_le_bytes()); // 4 GiB
        fs::write(&path, &bytes).unwrap();
        let e = UnlockedVault::open_allowing_weak_kdf(&path, "482915").map(|_| ()).unwrap_err();
        assert!(matches!(e, VaultError::UnsupportedKdf(_)));
        // The lock screen shows this text: plain numbers, not a Rust struct.
        assert_eq!(
            e.to_string(),
            "the vault asks for key-derivation settings outside the allowed range (4194304 KiB of memory, 1 passes, 1 lanes)"
        );
    }

    #[test]
    fn settings_that_would_cost_a_phone_too_much_are_refused_before_any_work() {
        // 1 GiB, 16 passes, 8 lanes was inside the ceiling until 0.1.0: one unlock try of such a file
        // took 9.5 s and 1 GiB of memory on the build machine (tests/review/vault-cases.mjs).
        let path = scratch("ceiling");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        for (m, t, p) in [(1024 * 1024, 16, 8), (512 * 1024, 3, 1), (64 * 1024, 9, 1), (64 * 1024, 3, 5)] {
            bytes[12..16].copy_from_slice(&u32::to_le_bytes(m));
            bytes[16..20].copy_from_slice(&u32::to_le_bytes(t));
            bytes[20..24].copy_from_slice(&u32::to_le_bytes(p));
            fs::write(&path, &bytes).unwrap();
            assert!(matches!(inspect(&path), Err(VaultError::UnsupportedKdf(_))), "{m} KiB, {t} passes, {p} lanes was accepted");
        }
        // What the app writes stays well inside, with room for a later, costlier standard.
        assert!(KdfParams::STANDARD.check(false).is_ok());
        const {
            assert!(KdfParams::CEILING.m_cost_kib >= 4 * KdfParams::STANDARD.m_cost_kib);
            assert!(KdfParams::CEILING.t_cost >= 2 * KdfParams::STANDARD.t_cost);
        }
    }

    #[test]
    fn decrypted_contents_of_the_wrong_type_are_damaged_not_a_crash() {
        // A file encrypted correctly but holding JSON of the wrong shape (a bug or an old build).
        let path = scratch("shape");
        let v = UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let mut nonce = [0u8; NONCE_LEN];
        rand::fill(&mut nonce);
        let body = br#"{"schema":"one","servers":7}"#;
        let head = header(TEST_KDF, &v.salt, &nonce, (body.len() + 16) as u32);
        let ct = new_cipher(&v.key).encrypt(&XNonce::from(nonce), Payload { msg: body, aad: &head }).unwrap();
        let mut out = head.to_vec();
        out.extend_from_slice(&ct);
        fs::write(&path, &out).unwrap();
        assert!(matches!(UnlockedVault::open_allowing_weak_kdf(&path, "482915"), Err(VaultError::Damaged(_))));
    }

    #[test]
    fn newer_schema_inside_is_refused() {
        let path = scratch("schema");
        let mut d = sample();
        d.schema = SCHEMA_VERSION + 1;
        UnlockedVault::create_with_params(&path, "482915", d, TEST_KDF).unwrap();
        assert!(matches!(UnlockedVault::open_allowing_weak_kdf(&path, "482915"), Err(VaultError::NewerVersion(_))));
    }

    #[test]
    fn each_save_uses_a_new_nonce() {
        let path = scratch("nonce");
        let v = UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let a = fs::read(&path).unwrap();
        v.save().unwrap();
        let b = fs::read(&path).unwrap();
        assert_ne!(a[40..64], b[40..64]);
        assert_ne!(a[HEADER_LEN..], b[HEADER_LEN..]);
    }

    #[test]
    fn change_pin_needs_the_old_pin_and_takes_effect() {
        let path = scratch("change");
        let mut v = UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        assert!(matches!(v.change_pin("000000", "739104"), Err(VaultError::WrongPinOrTampered)));
        v.change_pin("482915", "739104").unwrap();
        assert!(UnlockedVault::open_allowing_weak_kdf(&path, "482915").is_err());
        assert!(UnlockedVault::open_allowing_weak_kdf(&path, "739104").is_ok());
    }

    #[test]
    fn create_refuses_to_overwrite() {
        let path = scratch("overwrite");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        assert!(matches!(UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF), Err(VaultError::AlreadyExists)));
    }

    #[test]
    fn atomic_write_leaves_no_temporary_files() {
        let path = scratch("atomic");
        let v = UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        for _ in 0..5 {
            v.save().unwrap();
        }
        let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }

    #[test]
    fn interrupted_write_keeps_the_old_vault() {
        // Simulate a crash after the temporary file was written but before the rename.
        let path = scratch("crash");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        let before = fs::read(&path).unwrap();
        let tmp = path.parent().unwrap().join(".vault.bin.deadbeef0000.tmp");
        fs::write(&tmp, b"half a vault").unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(UnlockedVault::open_allowing_weak_kdf(&path, "482915").is_ok());
    }

    #[test]
    fn inspect_reads_the_header_without_a_pin() {
        let path = scratch("inspect");
        UnlockedVault::create_with_params(&path, "482915", sample(), TEST_KDF).unwrap();
        assert_eq!(inspect(&path).unwrap(), TEST_KDF);
    }

    /// The repository's git-ignored folder for test files (this crate is `crates/pocket-core`).
    fn repository_test_folder() -> PathBuf {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest.parent().and_then(Path::parent).unwrap().join(".scratch").join("test-tmp")
    }

    #[test]
    fn test_folders_are_in_the_repository_and_removed_even_when_a_test_fails() {
        // Until wave 3 these tests left 17 folders in the user's temp directory on every run.
        let mut seen = None;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let path = scratch("probe");
            fs::write(&path, b"probe").unwrap();
            seen = Some(path.parent().unwrap().to_path_buf());
            panic!("a failing test (deliberate)");
        }));
        assert!(outcome.is_err());
        let dir = seen.unwrap();
        assert!(dir.starts_with(repository_test_folder()), "{} is outside the repository's .scratch/test-tmp", dir.display());
        assert!(!dir.exists(), "{} was left behind", dir.display());
    }
}
