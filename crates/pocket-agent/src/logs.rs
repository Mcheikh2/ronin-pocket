//! Reading the end of configured log files, and what came after a cursor.
//!
//! A cursor is `<offset>.<head length>.<head hash>`: where reading stopped, and a hash of the
//! file's first bytes when it was issued. A file now shorter than the offset, or with different
//! first bytes, was rotated or replaced, and reading starts again from its end. Only complete lines
//! are returned; a line still being written is returned once its newline arrives.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use pocket_proto::{LogChunk, LogLine, logtext};

const HEAD_LEN: u64 = 256;
const MAX_BACKWARD: u64 = 1024 * 1024;
const MAX_PENDING: u64 = 512 * 1024;
const MAX_LINE_CHARS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cursor {
    offset: u64,
    head_len: u64,
    head_hash: u64,
}

impl Cursor {
    fn encode(&self) -> String {
        format!("{}.{}.{:016x}", self.offset, self.head_len, self.head_hash)
    }

    fn decode(text: &str) -> Option<Cursor> {
        let mut parts = text.split('.');
        let c = Cursor {
            offset: parts.next()?.parse().ok()?,
            head_len: parts.next()?.parse().ok()?,
            head_hash: u64::from_str_radix(parts.next()?, 16).ok()?,
        };
        (parts.next().is_none() && c.head_len <= HEAD_LEN).then_some(c)
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

fn head(file: &mut File, len: u64) -> std::io::Result<(u64, u64)> {
    let mut buf = vec![0u8; len as usize];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut buf)?;
    Ok((len, fnv1a(&buf)))
}

fn to_lines(bytes: &[u8]) -> Vec<LogLine> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|l| {
            let mut text: String = l.trim_end_matches('\r').chars().take(MAX_LINE_CHARS).collect();
            if l.chars().count() > MAX_LINE_CHARS {
                text.push('…');
            }
            LogLine { level: logtext::classify(&text), text }
        })
        .collect()
}

#[derive(Debug)]
pub enum LogError {
    BadCursor,
    Io(std::io::Error),
}

/// The last `lines` complete lines, reading backwards at most 1 MiB. Returns where the returned
/// bytes start in the file, and the bytes (complete lines only).
fn read_last(file: &mut File, size: u64, lines: usize) -> std::io::Result<(u64, Vec<u8>)> {
    const BLOCK: u64 = 64 * 1024;
    let mut start = size;
    let mut buf: Vec<u8> = Vec::new();
    while start > 0 && size - start < MAX_BACKWARD {
        let step = BLOCK.min(start);
        start -= step;
        let mut block = vec![0u8; step as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut block)?;
        block.extend_from_slice(&buf);
        buf = block;
        let complete = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        if buf[..complete].iter().filter(|b| **b == b'\n').count() > lines {
            break;
        }
    }
    // A line still being written (no newline yet) is left for the next read.
    let complete = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    buf.truncate(complete);
    let mut seen = 0usize;
    let mut cut = None;
    for (i, b) in buf.iter().enumerate().rev() {
        if *b == b'\n' {
            seen += 1;
            if seen == lines + 1 {
                cut = Some(i + 1);
                break;
            }
        }
    }
    let cut = match cut {
        Some(c) => c,
        // Stopped at the backward limit in the middle of a line: drop that partial first line.
        None if start > 0 => buf.iter().position(|b| *b == b'\n').map_or(buf.len(), |i| i + 1),
        None => 0,
    };
    Ok((start + cut as u64, buf.split_off(cut)))
}

/// Reads a log: the last `lines` lines when `cursor` is None, otherwise what came after it.
pub fn read(name: &str, path: &Path, lines: u32, cursor: Option<&str>) -> Result<LogChunk, LogError> {
    let lines = lines.clamp(1, 2000) as usize;
    let parsed = match cursor {
        None => None,
        Some(c) => Some(Cursor::decode(c).ok_or(LogError::BadCursor)?),
    };
    let mut file = File::open(path).map_err(LogError::Io)?;
    let size = file.metadata().map_err(LogError::Io)?.len();
    let head_len = size.min(HEAD_LEN);
    let mut rotated = false;
    let mut skipped_bytes = 0u64;
    let (start, bytes) = match parsed {
        Some(c) => {
            let same_file = size >= c.offset
                && size >= c.head_len
                && (c.head_len == 0 || head(&mut file, c.head_len).map_err(LogError::Io)?.1 == c.head_hash);
            if !same_file {
                rotated = true;
                read_last(&mut file, size, lines).map_err(LogError::Io)?
            } else if size - c.offset > MAX_PENDING {
                let (start, bytes) = read_last(&mut file, size, lines).map_err(LogError::Io)?;
                skipped_bytes = start.saturating_sub(c.offset);
                (start, bytes)
            } else {
                let mut buf = vec![0u8; (size - c.offset) as usize];
                file.seek(SeekFrom::Start(c.offset)).map_err(LogError::Io)?;
                file.read_exact(&mut buf).map_err(LogError::Io)?;
                let complete = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
                buf.truncate(complete);
                (c.offset, buf)
            }
        }
        None => read_last(&mut file, size, lines).map_err(LogError::Io)?,
    };
    // At most 2,000 lines per chunk: older lines in this chunk count as skipped.
    let (start, bytes) = {
        let mut seen = 0usize;
        let cut = bytes.iter().enumerate().rev().find_map(|(i, b)| {
            if *b == b'\n' {
                seen += 1;
                (seen == 2001).then_some(i + 1)
            } else {
                None
            }
        });
        match cut {
            Some(c) => {
                skipped_bytes += c as u64;
                (start + c as u64, bytes[c..].to_vec())
            }
            None => (start, bytes),
        }
    };
    let out = to_lines(&bytes);
    let (head_len, head_hash) = if head_len == 0 { (0, fnv1a(&[])) } else { head(&mut file, head_len).map_err(LogError::Io)? };
    let cursor = Cursor { offset: start + bytes.len() as u64, head_len, head_hash };
    Ok(LogChunk { source: name.to_string(), lines: out, cursor: cursor.encode(), rotated, skipped_bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A log file in a fresh folder under the repository's `.scratch/test-tmp`, removed with the
    /// returned value.
    fn file(name: &str, content: &str) -> pocket_proto::testdir::TestFile {
        let p = pocket_proto::testdir::TestDir::file("agent-logs", name);
        std::fs::write(&p, content).unwrap();
        p
    }

    fn append(p: &Path, s: &str) {
        std::fs::OpenOptions::new().append(true).open(p).unwrap().write_all(s.as_bytes()).unwrap();
    }

    fn texts(c: &LogChunk) -> Vec<&str> {
        c.lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn last_lines_then_only_new_complete_lines() {
        let p = file("a.log", "one\ntwo\nthree\nfour\n");
        let c = read("a", &p, 2, None).unwrap();
        assert_eq!(texts(&c), ["three", "four"]);
        append(&p, "five\nsix (still being writ");
        let c2 = read("a", &p, 100, Some(&c.cursor)).unwrap();
        assert_eq!(texts(&c2), ["five"]);
        append(&p, "ten)\n");
        let c3 = read("a", &p, 100, Some(&c2.cursor)).unwrap();
        assert_eq!(texts(&c3), ["six (still being written)"]);
        let c4 = read("a", &p, 100, Some(&c3.cursor)).unwrap();
        assert!(c4.lines.is_empty());
        assert!(!c4.rotated);
    }

    #[test]
    fn detects_truncation_and_replacement() {
        let p = file("b.log", "alpha\nbeta\ngamma\n");
        let c = read("b", &p, 10, None).unwrap();
        std::fs::write(&p, "new\n").unwrap();
        let r = read("b", &p, 10, Some(&c.cursor)).unwrap();
        assert!(r.rotated);
        assert_eq!(texts(&r), ["new"]);
        // Replaced by a longer file with other first bytes.
        let c = read("b", &p, 10, None).unwrap();
        std::fs::write(&p, "different start\nand more lines\nthan before\n").unwrap();
        let r = read("b", &p, 10, Some(&c.cursor)).unwrap();
        assert!(r.rotated);
    }

    #[test]
    fn skips_ahead_when_far_behind() {
        let p = file("c.log", "start\n");
        let c = read("c", &p, 10, None).unwrap();
        // 60,000 lines of 12 bytes: more than MAX_PENDING behind, so the reader jumps to the end.
        let big: String = (0..60_000).map(|i| format!("line {i:06}\n")).collect();
        append(&p, &big);
        let r = read("c", &p, 3, Some(&c.cursor)).unwrap();
        assert_eq!(texts(&r), ["line 059997", "line 059998", "line 059999"]);
        assert_eq!(r.skipped_bytes, 59_997 * 12);
        // Within MAX_PENDING but more than 2,000 new lines: the oldest are skipped and counted.
        let c = read("c", &p, 1, None).unwrap();
        let more: String = (0..3_000).map(|i| format!("next {i:06}\n")).collect();
        append(&p, &more);
        let r = read("c", &p, 10, Some(&c.cursor)).unwrap();
        assert_eq!(r.lines.len(), 2000);
        assert_eq!(r.lines[0].text, "next 001000");
        assert_eq!(r.skipped_bytes, 1000 * 12);
    }

    #[test]
    fn empty_files_partial_lines_and_bad_cursors() {
        let p = file("d.log", "");
        let c = read("d", &p, 10, None).unwrap();
        assert!(c.lines.is_empty());
        append(&p, "first\n");
        let r = read("d", &p, 10, Some(&c.cursor)).unwrap();
        assert_eq!(texts(&r), ["first"]);
        assert!(!r.rotated, "an empty file growing is not a rotation");
        let q = file("e.log", "no newline yet");
        assert!(read("e", &q, 10, None).unwrap().lines.is_empty());
        assert!(matches!(read("e", &q, 10, Some("garbage")), Err(LogError::BadCursor)));
        assert!(matches!(read("e", &q, 10, Some("1.999.00")), Err(LogError::BadCursor)));
    }

    #[test]
    fn long_lines_are_clipped_and_levels_classified() {
        let p = file("f.log", &format!("{}\n2026-12-25 ERROR boom\n", "x".repeat(10_000)));
        let c = read("f", &p, 10, None).unwrap();
        assert_eq!(c.lines[0].text.chars().count(), MAX_LINE_CHARS + 1);
        assert_eq!(c.lines[1].level, Some(pocket_proto::LogLevel::Error));
    }
}
