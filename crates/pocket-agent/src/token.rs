//! The agent's bearer token: 64 hex characters from the OS-seeded generator, stored in a file only
//! the agent's user can read (mode 0600 on Unix), compared in constant time.

use std::path::Path;

pub fn generate() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn valid(token: &str) -> bool {
    (32..=128).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Writes a new token file. Refuses to replace an existing one unless `replace` is set.
pub fn write_new(path: &Path, replace: bool) -> std::io::Result<String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let token = generate();
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if replace {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    let mut f = options.open(path)?;
    f.write_all(token.as_bytes())?;
    f.write_all(b"\n")?;
    f.sync_all()?;
    Ok(token)
}

pub fn load(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read the token file {}: {e}", path.display()))?;
    let token = text.trim().to_string();
    if !valid(&token) {
        return Err(format!("the token file {} does not hold a valid token (32-128 letters and digits)", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.permissions().mode() & 0o077 != 0
        {
            eprintln!("pocket-agent: warning: {} is readable by other users; run chmod 600 on it", path.display());
        }
    }
    Ok(token)
}

/// Constant-time comparison of the `Authorization: Bearer <token>` header with the expected token. The
/// scheme name is case-insensitive and is followed by one or more spaces (RFC 9110 section 11.1,
/// RFC 6750 section 2.1).
pub fn authorized(expected: &str, header: Option<&str>) -> bool {
    let Some((scheme, rest)) = header.and_then(|h| h.split_once(' ')) else { return false };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    let given = rest.trim_start_matches(' ');
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_are_valid_and_differ() {
        let a = generate();
        assert_eq!(a.len(), 64);
        assert!(valid(&a));
        assert_ne!(a, generate());
    }

    #[test]
    fn authorization_header_rules() {
        let t = "a".repeat(64);
        assert!(authorized(&t, Some(&format!("Bearer {t}"))));
        // The scheme is case-insensitive (RFC 9110 section 11.1) and may be followed by several spaces.
        assert!(authorized(&t, Some(&format!("bearer {t}"))));
        assert!(authorized(&t, Some(&format!("BEARER  {t}"))));
        assert!(!authorized(&t, Some(&format!("Bearer{t}"))));
        assert!(!authorized(&t, Some(&format!("Bearerx {t}"))));
        assert!(!authorized(&t, Some(&format!("Bearer {t} "))));
        assert!(!authorized(&t, Some(&format!("Bearer {}", "a".repeat(63)))));
        assert!(!authorized(&t, Some(&format!("Bearer {}b", "a".repeat(63)))));
        assert!(!authorized(&t, Some("Basic YWJj")));
        assert!(!authorized(&t, None));
    }

    #[test]
    fn write_refuses_to_replace_and_load_validates() {
        let dir = pocket_proto::testdir::TestDir::new("agent-token");
        let p = dir.join("token");
        let t = write_new(&p, false).unwrap();
        assert!(write_new(&p, false).is_err());
        assert_eq!(load(&p).unwrap(), t);
        std::fs::write(&p, "short\n").unwrap();
        assert!(load(&p).is_err());
        let t2 = write_new(&p, true).unwrap();
        assert_eq!(load(&p).unwrap(), t2);
    }
}
