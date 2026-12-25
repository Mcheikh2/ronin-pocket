//! Log text helpers shared by the agent and the app.

use crate::api::LogLevel;

/// Guesses a level from common log formats (`ERROR`, `level=warn`, `[E]`, JSON `"level":"info"`).
/// Looks only at the first 96 characters, where formats put the level.
pub fn classify(line: &str) -> Option<LogLevel> {
    let head: String = format!(" {} ", line.chars().take(96).collect::<String>()).to_ascii_uppercase();
    let has = |words: &[&str]| words.iter().any(|w| head.contains(w));
    if has(&[" ERROR ", "[ERROR]", "LEVEL=ERROR", " ERR ", "[E]", " FATAL ", "[FATAL]", " CRIT", "\"LEVEL\":\"ERROR\"", " PANIC"]) {
        Some(LogLevel::Error)
    } else if has(&[" WARN ", "[WARN]", " WARNING ", "[WARNING]", "LEVEL=WARN", "[W]", "\"LEVEL\":\"WARN"]) {
        Some(LogLevel::Warn)
    } else if has(&[" INFO ", "[INFO]", "LEVEL=INFO", "[I]", "\"LEVEL\":\"INFO\""]) {
        Some(LogLevel::Info)
    } else if has(&[" DEBUG ", "[DEBUG]", "LEVEL=DEBUG", " TRACE ", "[D]"]) {
        Some(LogLevel::Debug)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_log_levels() {
        assert_eq!(classify("2026-12-25T10:00:00Z ERROR db timeout"), Some(LogLevel::Error));
        assert_eq!(classify("level=warn msg=slow"), Some(LogLevel::Warn));
        assert_eq!(classify("{\"level\":\"info\",\"msg\":\"ok\"}"), Some(LogLevel::Info));
        assert_eq!(classify("[DEBUG] cache miss"), Some(LogLevel::Debug));
        assert_eq!(classify("GET /health 200"), None);
        assert_eq!(classify(&format!("{} ERROR late", "x".repeat(200))), None, "only the head is read");
    }
}
