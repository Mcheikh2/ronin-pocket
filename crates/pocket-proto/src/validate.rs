//! Input rules shared by the agent (which records events) and the app (which displays them).
//!
//! Names are restricted to a small ASCII set so they can never smuggle path separators, shell
//! syntax or terminal escapes. Free text (deploy messages) may be any Unicode except control
//! characters and the bidirectional overrides that can make text read differently than it is.

use crate::api::DeployInput;

pub const MAX_NAME_LEN: usize = 64;
pub const MAX_MESSAGE_LEN: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidInput(pub String);

impl std::fmt::Display for InvalidInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidInput {}

/// Project, service, log source and environment names: 1 to 64 of `A-Z a-z 0-9 . _ -`, not
/// starting with `.` or `-`.
pub fn name(field: &str, value: &str) -> Result<(), InvalidInput> {
    if value.is_empty() || value.len() > MAX_NAME_LEN {
        return Err(InvalidInput(format!("{field} must be 1 to {MAX_NAME_LEN} characters")));
    }
    if value.starts_with('.') || value.starts_with('-') {
        return Err(InvalidInput(format!("{field} must not start with '.' or '-'")));
    }
    if !value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err(InvalidInput(format!("{field} may only contain letters, digits, '.', '_' and '-'")));
    }
    Ok(())
}

/// Versions and commit ids: like names but also `+` (semver build metadata).
pub fn version(field: &str, value: &str) -> Result<(), InvalidInput> {
    if value.is_empty() || value.len() > MAX_NAME_LEN {
        return Err(InvalidInput(format!("{field} must be 1 to {MAX_NAME_LEN} characters")));
    }
    if !value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+')) {
        return Err(InvalidInput(format!("{field} may only contain letters, digits, '.', '_', '-' and '+'")));
    }
    Ok(())
}

/// True for characters that must never be stored or shown raw: C0 and C1 controls, DEL, and the
/// Unicode bidirectional embedding, override and isolate controls (U+202A..U+202E, U+2066..U+2069)
/// plus the implicit marks U+200E, U+200F and U+061C.
pub fn is_forbidden_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// Free text such as a deploy message: at most `max` characters, no forbidden characters.
pub fn text(field: &str, value: &str, max: usize) -> Result<(), InvalidInput> {
    if value.chars().count() > max {
        return Err(InvalidInput(format!("{field} must be at most {max} characters")));
    }
    if let Some(bad) = value.chars().find(|c| is_forbidden_char(*c)) {
        return Err(InvalidInput(format!(
            "{field} contains a control or bidirectional character (U+{:04X})",
            bad as u32
        )));
    }
    Ok(())
}

/// Replaces forbidden characters with visible stand-ins so untrusted text (log lines) can be shown
/// without hiding or reordering anything: controls become `\u{XXXX}`, tabs become spaces.
pub fn make_visible(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c == '\t' {
            out.push_str("    ");
        } else if is_forbidden_char(c) {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

pub fn deploy_input(input: &DeployInput) -> Result<(), InvalidInput> {
    name("project", &input.project)?;
    name("environment", &input.environment)?;
    version("version", &input.version)?;
    if let Some(commit) = &input.commit {
        version("commit", commit)?;
    }
    text("message", &input.message, MAX_MESSAGE_LEN)?;
    if let Some(actor) = &input.actor {
        text("actor", actor, MAX_NAME_LEN)?;
        if actor.is_empty() {
            return Err(InvalidInput("actor must not be empty when given".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::DeployStatus;

    fn input() -> DeployInput {
        DeployInput {
            project: "api".into(),
            environment: "production".into(),
            version: "1.4.2+build.7".into(),
            status: DeployStatus::Succeeded,
            commit: Some("a1b2c3d".into()),
            message: "Ship the new billing endpoint".into(),
            actor: Some("ci".into()),
        }
    }

    #[test]
    fn accepts_ordinary_names() {
        for ok in ["api", "web-01", "billing_worker", "v2.api", "A"] {
            assert!(name("n", ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn refuses_names_that_could_escape() {
        for bad in ["", "../etc", "a/b", "a b", "-rf", ".hidden", "x;rm", "é", "a\nb", &"x".repeat(65)] {
            assert!(name("n", bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn refuses_control_and_bidi_characters_in_text() {
        assert!(text("m", "deployed \u{1b}[31mred", 100).is_err());
        assert!(text("m", "evil\u{202E}txt.exe", 100).is_err());
        assert!(text("m", "line\nbreak", 100).is_err());
        assert!(text("m", "naïve café ✓", 100).is_ok());
        assert!(text("m", &"x".repeat(101), 100).is_err());
    }

    #[test]
    fn make_visible_shows_hidden_characters() {
        assert_eq!(make_visible("a\u{1b}[0m"), "a\\u{001B}[0m");
        assert_eq!(make_visible("x\u{202E}y"), "x\\u{202E}y");
        assert_eq!(make_visible("a\tb"), "a    b");
        assert_eq!(make_visible("plain"), "plain");
    }

    #[test]
    fn deploy_input_rules() {
        assert!(deploy_input(&input()).is_ok());
        let mut bad = input();
        bad.version = "1.0 beta".into();
        assert!(deploy_input(&bad).is_err());
        let mut bad = input();
        bad.commit = Some("$(id)".into());
        assert!(deploy_input(&bad).is_err());
        let mut bad = input();
        bad.actor = Some(String::new());
        assert!(deploy_input(&bad).is_err());
        let mut bad = input();
        bad.message = "x".repeat(MAX_MESSAGE_LEN + 1);
        assert!(deploy_input(&bad).is_err());
    }
}
