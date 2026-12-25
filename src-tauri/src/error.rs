//! The one error shape every command returns to the UI: a stable `code` the screens switch on, and
//! a plain-words `message` they may show. Secrets never appear in either.

use pocket_core::agent_client::AgentError;
use pocket_core::hostkey::PinError;
use pocket_core::keys::KeyError;
use pocket_core::ssh::SshError;
use pocket_core::store::StoreError;
use pocket_core::vault::VaultError;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UiError {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempts_left: Option<u32>,
}

impl UiError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        UiError { code, message: message.into(), wait_ms: None, attempts_left: None }
    }

    pub fn locked() -> Self {
        UiError::new("locked", "The vault is locked.")
    }
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl From<VaultError> for UiError {
    fn from(e: VaultError) -> Self {
        let code = match &e {
            VaultError::Missing => "no_vault",
            VaultError::AlreadyExists => "vault_exists",
            VaultError::NotAVault | VaultError::Damaged(_) | VaultError::UnsupportedKdf(_) => "vault_damaged",
            VaultError::NewerVersion(_) => "vault_newer",
            VaultError::WrongPinOrTampered => "wrong_pin",
            VaultError::WeakPin => "weak_pin",
            VaultError::Io(_) => "io",
        };
        UiError::new(code, e.to_string())
    }
}

impl From<StoreError> for UiError {
    fn from(e: StoreError) -> Self {
        let code = match &e {
            StoreError::Invalid(_) => "invalid",
            StoreError::NoServer(_) | StoreError::NoKey(_) => "not_found",
            StoreError::KeyInUse(_) => "in_use",
            StoreError::Limit(_) => "limit",
        };
        UiError::new(code, e.to_string())
    }
}

impl From<KeyError> for UiError {
    fn from(e: KeyError) -> Self {
        let code = if matches!(e, KeyError::Invalid(_)) { "invalid" } else { "key" };
        UiError::new(code, e.to_string())
    }
}

impl From<PinError> for UiError {
    fn from(e: PinError) -> Self {
        UiError::new("pin", e.to_string())
    }
}

impl From<SshError> for UiError {
    fn from(e: SshError) -> Self {
        let code = if e.is_network() { "unreachable" } else { "ssh" };
        UiError::new(code, e.to_string())
    }
}

impl From<AgentError> for UiError {
    fn from(e: AgentError) -> Self {
        match e {
            AgentError::Ssh(inner) => inner.into(),
            AgentError::Unauthorized => UiError::new("agent_token", e.to_string()),
            other => UiError::new("agent", other.to_string()),
        }
    }
}
