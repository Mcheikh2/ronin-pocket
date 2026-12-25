//! A deliberately small, strict subset of HTTP/1.1 for the agent API.
//!
//! One request per connection (`Connection: close`), bodies framed only by `Content-Length`, no
//! chunked encoding, no header folding, hard limits on every size. Both ends of the agent API use
//! this module, so the subset is the whole protocol: anything outside it is an error, never a guess.

use tokio::io::{AsyncRead, AsyncReadExt};

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_head: usize,
    pub max_body: usize,
    pub max_headers: usize,
}

impl Limits {
    /// What the agent accepts from a client.
    pub const REQUEST: Limits = Limits { max_head: 8 * 1024, max_body: 16 * 1024, max_headers: 32 };
    /// What the app accepts from an agent.
    pub const RESPONSE: Limits = Limits { max_head: 8 * 1024, max_body: 4 * 1024 * 1024, max_headers: 32 };
}

#[derive(Debug)]
pub enum HttpError {
    Io(std::io::Error),
    /// The peer closed the connection before a complete message arrived.
    Incomplete,
    TooLarge(&'static str),
    Malformed(String),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::Io(e) => write!(f, "i/o error: {e}"),
            HttpError::Incomplete => f.write_str("connection closed before the message was complete"),
            HttpError::TooLarge(what) => write!(f, "{what} is larger than allowed"),
            HttpError::Malformed(why) => write!(f, "malformed HTTP message: {why}"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<std::io::Error> for HttpError {
    fn from(e: std::io::Error) -> Self {
        HttpError::Io(e)
    }
}

fn malformed(why: impl Into<String>) -> HttpError {
    HttpError::Malformed(why.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }

    pub fn query_param(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }
}

/// Reads until the blank line that ends the head. Returns the head and any bytes already read past it.
async fn read_head<R: AsyncRead + Unpin>(reader: &mut R, limits: Limits) -> Result<(String, Vec<u8>), HttpError> {
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = find_subsequence(&buf, b"\r\n\r\n") {
            if end > limits.max_head {
                return Err(HttpError::TooLarge("message head"));
            }
            let rest = buf.split_off(end + 4);
            buf.truncate(end);
            let head = String::from_utf8(buf).map_err(|_| malformed("head is not UTF-8"))?;
            return Ok((head, rest));
        }
        if buf.len() > limits.max_head {
            return Err(HttpError::TooLarge("message head"));
        }
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            return Err(HttpError::Incomplete);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)
}

fn parse_headers<'a>(lines: impl Iterator<Item = &'a str>, limits: Limits) -> Result<Vec<(String, String)>, HttpError> {
    let mut headers = Vec::new();
    for line in lines {
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(malformed("folded header lines are not accepted"));
        }
        let (name, value) = line.split_once(':').ok_or_else(|| malformed("header line without ':'"))?;
        if name.is_empty() || !name.chars().all(is_token_char) {
            return Err(malformed("invalid header name"));
        }
        let value = value.trim_matches(|c| c == ' ' || c == '\t');
        if value.chars().any(|c| c.is_control()) {
            return Err(malformed("control character in a header value"));
        }
        headers.push((name.to_string(), value.to_string()));
        if headers.len() > limits.max_headers {
            return Err(HttpError::TooLarge("header count"));
        }
    }
    if headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("transfer-encoding")) {
        return Err(malformed("Transfer-Encoding is not supported; use Content-Length"));
    }
    if headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).count() > 1 {
        return Err(malformed("more than one Content-Length"));
    }
    Ok(headers)
}

fn content_length(headers: &[(String, String)], limits: Limits) -> Result<usize, HttpError> {
    match find_header(headers, "content-length") {
        None => Ok(0),
        Some(v) => {
            if v.is_empty() || v.len() > 12 || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(malformed("invalid Content-Length"));
            }
            let n: usize = v.parse().map_err(|_| malformed("invalid Content-Length"))?;
            if n > limits.max_body {
                return Err(HttpError::TooLarge("body"));
            }
            Ok(n)
        }
    }
}

async fn read_body<R: AsyncRead + Unpin>(reader: &mut R, mut body: Vec<u8>, len: usize) -> Result<Vec<u8>, HttpError> {
    if body.len() > len {
        return Err(malformed("more bytes than Content-Length"));
    }
    let start = body.len();
    body.resize(len, 0);
    let mut filled = start;
    while filled < len {
        let n = reader.read(&mut body[filled..]).await?;
        if n == 0 {
            return Err(HttpError::Incomplete);
        }
        filled += n;
    }
    Ok(body)
}

fn percent_decode(text: &str) -> Result<String, HttpError> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = text.get(i + 1..i + 3).ok_or_else(|| malformed("truncated percent escape"))?;
                let v = u8::from_str_radix(hex, 16).map_err(|_| malformed("invalid percent escape"))?;
                out.push(v);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| malformed("query is not UTF-8"))
}

/// Server side: reads one request.
pub async fn read_request<R: AsyncRead + Unpin>(reader: &mut R, limits: Limits) -> Result<Request, HttpError> {
    let (head, rest) = read_head(reader, limits).await?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or_else(|| malformed("empty request"))?;
    let mut parts = request_line.split(' ');
    let (method, target, version) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(t), Some(v), None) => (m, t, v),
        _ => return Err(malformed("request line must be 'METHOD target HTTP/1.1'")),
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(malformed("unsupported HTTP version"));
    }
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(malformed("invalid method"));
    }
    if !target.starts_with('/') || target.len() > 2048 {
        return Err(malformed("request target must be an absolute path"));
    }
    let headers = parse_headers(lines, limits)?;
    let len = content_length(&headers, limits)?;
    let body = read_body(reader, rest, len).await?;
    let (raw_path, raw_query) = target.split_once('?').unwrap_or((target, ""));
    let path = percent_decode(raw_path)?;
    if path.contains("..") || path.contains('\\') || path.chars().any(|c| c.is_control()) {
        return Err(malformed("path contains '..', a backslash or a control character"));
    }
    let mut query = Vec::new();
    if !raw_query.is_empty() {
        for pair in raw_query.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            query.push((percent_decode(k)?, percent_decode(v)?));
        }
    }
    Ok(Request { method: method.to_string(), path, query, headers, body })
}

/// Client side: reads one response.
pub async fn read_response<R: AsyncRead + Unpin>(reader: &mut R, limits: Limits) -> Result<Response, HttpError> {
    let (head, rest) = read_head(reader, limits).await?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or_else(|| malformed("empty response"))?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(malformed("unsupported HTTP version in status line"));
    }
    let code = parts.next().unwrap_or_default();
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(malformed("invalid status code"));
    }
    let status: u16 = code.parse().map_err(|_| malformed("invalid status code"))?;
    let headers = parse_headers(lines, limits)?;
    if find_header(&headers, "content-length").is_none() {
        return Err(malformed("response without Content-Length"));
    }
    let len = content_length(&headers, limits)?;
    let body = read_body(reader, rest, len).await?;
    Ok(Response { status, headers, body })
}

/// Encodes a request. `target` must already be percent-encoded where needed.
pub fn encode_request(method: &str, target: &str, token: &str, body: Option<&[u8]>) -> Vec<u8> {
    let body = body.unwrap_or_default();
    let mut out = format!(
        "{method} {target} HTTP/1.1\r\nHost: pocket-agent\r\nAuthorization: Bearer {token}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if !body.is_empty() {
        out.push_str("Content-Type: application/json\r\n");
    }
    out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

pub fn encode_response(status: u16, body: &[u8]) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// Percent-encodes a query value (unreserved characters pass through).
pub fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    fn req(raw: &[u8]) -> Result<Request, HttpError> {
        rt().block_on(async { read_request(&mut &raw[..], Limits::REQUEST).await })
    }

    fn resp(raw: &[u8]) -> Result<Response, HttpError> {
        rt().block_on(async { read_response(&mut &raw[..], Limits::RESPONSE).await })
    }

    #[test]
    fn round_trips_a_request() {
        let raw = encode_request("POST", "/v1/deploys?x=1&cursor=12%3A34", "tok", Some(b"{\"a\":1}"));
        let r = req(&raw).unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.path, "/v1/deploys");
        assert_eq!(r.query_param("cursor"), Some("12:34"));
        assert_eq!(r.header("authorization"), Some("Bearer tok"));
        assert_eq!(r.body, b"{\"a\":1}");
    }

    #[test]
    fn round_trips_a_response() {
        let raw = encode_response(200, b"{\"ok\":true}");
        let r = resp(&raw).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"{\"ok\":true}");
    }

    #[test]
    fn refuses_chunked_and_duplicate_lengths() {
        assert!(req(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n").is_err());
        assert!(req(b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab").is_err());
        assert!(req(b"POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n").is_err());
        assert!(req(b"POST / HTTP/1.1\r\nContent-Length: 1e3\r\n\r\n").is_err());
    }

    #[test]
    fn refuses_oversized_messages() {
        let big_head = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(9000));
        assert!(matches!(req(big_head.as_bytes()), Err(HttpError::TooLarge(_))));
        let big_body = b"POST / HTTP/1.1\r\nContent-Length: 999999\r\n\r\n";
        assert!(matches!(req(big_body), Err(HttpError::TooLarge(_))));
        let many: String = (0..40).map(|i| format!("H{i}: v\r\n")).collect();
        assert!(req(format!("GET / HTTP/1.1\r\n{many}\r\n").as_bytes()).is_err());
    }

    #[test]
    fn refuses_bad_request_lines_and_paths() {
        assert!(req(b"GET /a b HTTP/1.1\r\n\r\n").is_err());
        assert!(req(b"get / HTTP/1.1\r\n\r\n").is_err());
        assert!(req(b"GET http://x/ HTTP/1.1\r\n\r\n").is_err());
        assert!(req(b"GET /v1/logs/..%2Fetc HTTP/1.1\r\n\r\n").is_err());
        assert!(req(b"GET /v1/%0a HTTP/1.1\r\n\r\n").is_err());
        assert!(req(b"GET / HTTP/2\r\n\r\n").is_err());
        assert!(req(b"GET / HTTP/1.1\r\n folded: x\r\n\r\n").is_err());
    }

    #[test]
    fn reports_truncated_messages() {
        assert!(matches!(req(b"GET / HTTP/1.1\r\nHost: x\r\n"), Err(HttpError::Incomplete)));
        assert!(matches!(req(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc"), Err(HttpError::Incomplete)));
        assert!(matches!(resp(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nab"), Err(HttpError::Incomplete)));
    }

    #[test]
    fn response_needs_a_length_and_a_valid_status() {
        assert!(resp(b"HTTP/1.1 200 OK\r\n\r\nbody").is_err());
        assert!(resp(b"HTTP/1.1 2000 OK\r\nContent-Length: 0\r\n\r\n").is_err());
        assert!(resp(b"SSH-2.0-OpenSSH\r\n\r\n").is_err());
        assert!(resp(b"HTTP/1.1 200 OK\r\nX: a\x07b\r\nContent-Length: 0\r\n\r\n").is_err());
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode_query_value("12:34 a/b"), "12%3A34%20a%2Fb");
    }
}
