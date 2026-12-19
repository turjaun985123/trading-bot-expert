//! Pure HTTP/1.1 response parsing.
//!
//! This module parses a complete in-memory HTTP response: the status line,
//! the header block, and the message body. Bodies framed with
//! `Content-Length`, bodies framed with `Transfer-Encoding: chunked`, and
//! close-delimited bodies (neither header present) are all supported.
//!
//! The parser is deliberately defensive because its input ultimately comes
//! from a network peer: it never panics on empty, short, or malformed
//! input, it bounds the header block, the header count, and the decoded
//! body size, and it uses checked arithmetic for every length taken from
//! the wire. It performs no I/O of any kind; callers own the socket and
//! hand over the bytes they read.
//!
//! Framing rules applied, in order:
//!
//! 1. Informational (`1xx`), `204`, and `304` responses have no body.
//! 2. `Transfer-Encoding: chunked` (as the final encoding) wins over any
//!    `Content-Length` header, per RFC 9112.
//! 3. A single agreed `Content-Length` frames the body; extra bytes after
//!    it (for example a pipelined response) are ignored.
//! 4. With neither header, the body is everything after the header block.

use std::fmt;

/// Default maximum size of the status line plus header block, in bytes.
pub const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Default maximum number of header fields accepted.
pub const MAX_HEADERS: usize = 200;
/// Default maximum decoded body size, in bytes.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum accepted length of one chunk-size line, in bytes.
pub const MAX_CHUNK_LINE_BYTES: usize = 8 * 1024;

/// Size limits applied while parsing a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum size of the status line plus header block, in bytes.
    pub max_header_bytes: usize,
    /// Maximum number of header fields.
    pub max_headers: usize,
    /// Maximum decoded body size, in bytes.
    pub max_body_bytes: usize,
}

impl ParseLimits {
    /// The default limits, matching the `MAX_*` constants.
    pub const DEFAULT: Self = Self {
        max_header_bytes: MAX_HEADER_BYTES,
        max_headers: MAX_HEADERS,
        max_body_bytes: MAX_BODY_BYTES,
    };

    /// Builds custom limits.
    pub fn new(max_header_bytes: usize, max_headers: usize, max_body_bytes: usize) -> Self {
        Self {
            max_header_bytes,
            max_headers,
            max_body_bytes,
        }
    }
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// HTTP protocol version from the status line, for example `1.1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HttpVersion {
    /// Major version number.
    pub major: u8,
    /// Minor version number.
    pub minor: u8,
}

impl HttpVersion {
    /// HTTP/1.0.
    pub const HTTP_10: Self = Self { major: 1, minor: 0 };
    /// HTTP/1.1.
    pub const HTTP_11: Self = Self { major: 1, minor: 1 };

    /// Builds a version from its two numbers.
    pub fn new(major: u8, minor: u8) -> Self {
        Self { major, minor }
    }

    /// Returns true for HTTP/1.0.
    pub fn is_http10(&self) -> bool {
        *self == Self::HTTP_10
    }

    /// Returns true for HTTP/1.1.
    pub fn is_http11(&self) -> bool {
        *self == Self::HTTP_11
    }
}

impl fmt::Display for HttpVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HTTP/{}.{}", self.major, self.minor)
    }
}

/// One header field. The name keeps the sender's casing; lookups are
/// case-insensitive, as HTTP field names require.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpHeader {
    /// Field name as sent, for example `Content-Length`.
    pub name: String,
    /// Field value with surrounding optional whitespace removed.
    pub value: String,
}

impl HttpHeader {
    /// Builds a header from a name and a value.
    pub fn new(name: &str, value: &str) -> Self {
        Self {
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    /// Returns true when this field's name matches `name`, ignoring case.
    pub fn name_is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

/// Coarse class of a status code, from its first digit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusClass {
    /// `1xx` informational.
    Informational,
    /// `2xx` success.
    Success,
    /// `3xx` redirection.
    Redirection,
    /// `4xx` client error.
    ClientError,
    /// `5xx` server error.
    ServerError,
    /// Anything outside `100..=599`.
    Unknown,
}

impl StatusClass {
    /// Classifies a status code.
    pub fn from_code(code: u16) -> Self {
        match code {
            100..=199 => Self::Informational,
            200..=299 => Self::Success,
            300..=399 => Self::Redirection,
            400..=499 => Self::ClientError,
            500..=599 => Self::ServerError,
            _ => Self::Unknown,
        }
    }

    /// Short lowercase label for the class.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Informational => "informational",
            Self::Success => "success",
            Self::Redirection => "redirection",
            Self::ClientError => "client_error",
            Self::ServerError => "server_error",
            Self::Unknown => "unknown",
        }
    }
}

/// Classifies a status code; free-function form of
/// [`StatusClass::from_code`].
pub fn status_class_for(code: u16) -> StatusClass {
    StatusClass::from_code(code)
}

/// Returns the conventional reason phrase for common status codes.
pub fn canonical_reason(code: u16) -> Option<&'static str> {
    let reason = match code {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        418 => "I'm a teapot",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => return None,
    };
    Some(reason)
}

/// A fully parsed HTTP response with its decoded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// Protocol version from the status line.
    pub version: HttpVersion,
    /// Three-digit status code.
    pub status_code: u16,
    /// Reason phrase as sent; may be empty.
    pub reason: String,
    /// Header fields in wire order, duplicates preserved.
    pub headers: Vec<HttpHeader>,
    /// Decoded message body.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Returns the value of the first header with this name, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| header.name_is(name))
            .map(|header| header.value.as_str())
    }

    /// Iterates over the values of every header with this name.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |header| header.name_is(name))
            .map(|header| header.value.as_str())
    }

    /// Returns true when at least one header with this name is present.
    pub fn has_header(&self, name: &str) -> bool {
        self.header(name).is_some()
    }

    /// Parses the first `Content-Length` header, when present and valid.
    pub fn content_length(&self) -> Option<usize> {
        self.header("content-length")
            .and_then(|value| parse_content_length_value(value).ok())
    }

    /// Returns true when `Transfer-Encoding` includes `chunked`.
    pub fn is_chunked(&self) -> bool {
        transfer_encoding_tokens(&self.headers)
            .iter()
            .any(|token| token == "chunked")
    }

    /// Coarse class of the status code.
    pub fn status_class(&self) -> StatusClass {
        StatusClass::from_code(self.status_code)
    }

    /// Returns true for `1xx` status codes.
    pub fn is_informational(&self) -> bool {
        self.status_class() == StatusClass::Informational
    }

    /// Returns true for `2xx` status codes.
    pub fn is_success(&self) -> bool {
        self.status_class() == StatusClass::Success
    }

    /// Returns true for `3xx` status codes.
    pub fn is_redirection(&self) -> bool {
        self.status_class() == StatusClass::Redirection
    }

    /// Returns true for `4xx` status codes.
    pub fn is_client_error(&self) -> bool {
        self.status_class() == StatusClass::ClientError
    }

    /// Returns true for `5xx` status codes.
    pub fn is_server_error(&self) -> bool {
        self.status_class() == StatusClass::ServerError
    }

    /// Reason phrase as sent, or the conventional phrase when the sender
    /// left it empty and the code is a well-known one.
    pub fn reason_or_default(&self) -> &str {
        if self.reason.is_empty() {
            canonical_reason(self.status_code).unwrap_or("")
        } else {
            &self.reason
        }
    }

    /// Length of the decoded body, in bytes.
    pub fn body_len(&self) -> usize {
        self.body.len()
    }

    /// Returns true when the decoded body is empty.
    pub fn is_body_empty(&self) -> bool {
        self.body.is_empty()
    }

    /// Interprets the body as UTF-8 text.
    pub fn body_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.body)
    }
}

/// Everything that can go wrong while parsing a response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpParseError {
    /// The input was empty.
    EmptyInput,
    /// The status line did not have the `HTTP/x.y CODE reason` shape.
    InvalidStatusLine,
    /// The HTTP version is not 1.0 or 1.1.
    UnsupportedVersion {
        /// Major version that was sent.
        major: u8,
        /// Minor version that was sent.
        minor: u8,
    },
    /// The status code was not three digits in `100..=999`.
    InvalidStatusCode,
    /// No blank line terminated the header block.
    MissingHeaderTerminator,
    /// The status line plus header block exceeded the configured limit.
    HeaderTooLarge {
        /// Configured limit, in bytes.
        limit: usize,
        /// Observed size, in bytes.
        actual: usize,
    },
    /// More header fields than the configured limit.
    TooManyHeaders {
        /// Configured limit.
        limit: usize,
    },
    /// The header block was not valid UTF-8.
    InvalidHeaderEncoding,
    /// A header line had no colon, or a folded line came first.
    InvalidHeaderLine,
    /// A header name contained characters outside the token set.
    InvalidHeaderName,
    /// A `Content-Length` value was not a plain non-negative integer.
    InvalidContentLength,
    /// Repeated `Content-Length` values disagreed with each other.
    ConflictingContentLength {
        /// First value seen.
        first: usize,
        /// Later value that disagreed.
        other: usize,
    },
    /// Fewer body bytes arrived than `Content-Length` promised.
    BodyTooShort {
        /// Promised body length, in bytes.
        expected: usize,
        /// Body bytes actually present.
        actual: usize,
    },
    /// The decoded body would exceed the configured limit.
    BodyTooLarge {
        /// Configured limit, in bytes.
        limit: usize,
        /// Observed or promised size, in bytes.
        actual: usize,
    },
    /// A transfer encoding other than `chunked`/`identity` was used, or
    /// `chunked` was not the final encoding.
    UnsupportedTransferEncoding(String),
    /// A chunk-size line was not valid hexadecimal.
    InvalidChunkSize,
    /// The input ended in the middle of a chunk.
    TruncatedChunk,
    /// Chunk data was not followed by a line terminator.
    InvalidChunkTerminator,
}

impl fmt::Display for HttpParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "empty input"),
            Self::InvalidStatusLine => write!(f, "invalid status line"),
            Self::UnsupportedVersion { major, minor } => {
                write!(f, "unsupported HTTP version {major}.{minor}")
            }
            Self::InvalidStatusCode => write!(f, "invalid status code"),
            Self::MissingHeaderTerminator => write!(f, "missing header terminator"),
            Self::HeaderTooLarge { limit, actual } => {
                write!(f, "header block of {actual} bytes exceeds limit {limit}")
            }
            Self::TooManyHeaders { limit } => write!(f, "more than {limit} header fields"),
            Self::InvalidHeaderEncoding => write!(f, "header block is not valid UTF-8"),
            Self::InvalidHeaderLine => write!(f, "invalid header line"),
            Self::InvalidHeaderName => write!(f, "invalid header name"),
            Self::InvalidContentLength => write!(f, "invalid content-length value"),
            Self::ConflictingContentLength { first, other } => {
                write!(f, "conflicting content-length values {first} and {other}")
            }
            Self::BodyTooShort { expected, actual } => {
                write!(f, "body of {actual} bytes is shorter than {expected}")
            }
            Self::BodyTooLarge { limit, actual } => {
                write!(f, "body of {actual} bytes exceeds limit {limit}")
            }
            Self::UnsupportedTransferEncoding(name) => {
                write!(f, "unsupported transfer encoding {name}")
            }
            Self::InvalidChunkSize => write!(f, "invalid chunk size"),
            Self::TruncatedChunk => write!(f, "input ended inside a chunk"),
            Self::InvalidChunkTerminator => {
                write!(f, "chunk data not followed by a line terminator")
            }
        }
    }
}

impl std::error::Error for HttpParseError {}

/// Finds the first occurrence of `needle` in `haystack`.
pub fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Returns the index just past the blank line that ends the header block,
/// accepting CRLF, LF, and mixed line endings. `None` when the header
/// block is not terminated yet.
pub fn find_header_end(input: &[u8]) -> Option<usize> {
    let candidates = [
        find_subslice(input, b"\r\n\r\n").map(|index| index.saturating_add(4)),
        find_subslice(input, b"\n\r\n").map(|index| index.saturating_add(3)),
        find_subslice(input, b"\n\n").map(|index| index.saturating_add(2)),
    ];
    candidates.into_iter().flatten().min()
}

/// Finds the line starting at `start`, returning the index where the line
/// content ends (terminator excluded) and the index of the next line.
pub fn find_line_end(input: &[u8], start: usize) -> Option<(usize, usize)> {
    if start >= input.len() {
        return None;
    }
    let offset = input[start..].iter().position(|byte| *byte == b'\n')?;
    let newline = start.saturating_add(offset);
    let content_end = if newline > start && input[newline - 1] == b'\r' {
        newline - 1
    } else {
        newline
    };
    Some((content_end, newline.saturating_add(1)))
}

/// Returns true for characters allowed in a header field name (the RFC
/// 9110 `token` set).
pub fn is_token_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// Returns true when `name` is a syntactically valid header field name.
pub fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(is_token_char)
}

/// Parses one `Content-Length` value: decimal digits only, no sign, no
/// internal whitespace, checked against overflow.
pub fn parse_content_length_value(value: &str) -> Result<usize, HttpParseError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(HttpParseError::InvalidContentLength);
    }
    let mut result: usize = 0;
    for byte in trimmed.bytes() {
        if !byte.is_ascii_digit() {
            return Err(HttpParseError::InvalidContentLength);
        }
        let digit = usize::from(byte - b'0');
        result = result
            .checked_mul(10)
            .and_then(|scaled| scaled.checked_add(digit))
            .ok_or(HttpParseError::InvalidContentLength)?;
    }
    Ok(result)
}

/// Parses a chunk-size field: hexadecimal digits only, checked against
/// overflow. Chunk extensions after `;` are handled by the caller.
pub fn parse_chunk_size(text: &str) -> Result<usize, HttpParseError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(HttpParseError::InvalidChunkSize);
    }
    let mut result: usize = 0;
    for byte in trimmed.bytes() {
        let digit = match byte {
            b'0'..=b'9' => usize::from(byte - b'0'),
            b'a'..=b'f' => usize::from(byte - b'a') + 10,
            b'A'..=b'F' => usize::from(byte - b'A') + 10,
            _ => return Err(HttpParseError::InvalidChunkSize),
        };
        result = result
            .checked_mul(16)
            .and_then(|scaled| scaled.checked_add(digit))
            .ok_or(HttpParseError::InvalidChunkSize)?;
    }
    Ok(result)
}

/// Collects the lowercased `Transfer-Encoding` tokens from all such
/// headers, in wire order.
pub fn transfer_encoding_tokens(headers: &[HttpHeader]) -> Vec<String> {
    let mut tokens = Vec::new();
    for header in headers {
        if header.name_is("transfer-encoding") {
            for part in header.value.split(',') {
                let token = part.trim().to_ascii_lowercase();
                if !token.is_empty() {
                    tokens.push(token);
                }
            }
        }
    }
    tokens
}

/// Resolves the agreed `Content-Length` across every such header,
/// including comma-joined repeats. `Ok(None)` when the header is absent.
pub fn agreed_content_length(headers: &[HttpHeader]) -> Result<Option<usize>, HttpParseError> {
    let mut agreed: Option<usize> = None;
    for header in headers {
        if header.name_is("content-length") {
            for part in header.value.split(',') {
                let value = parse_content_length_value(part)?;
                match agreed {
                    None => agreed = Some(value),
                    Some(first) if first != value => {
                        return Err(HttpParseError::ConflictingContentLength {
                            first,
                            other: value,
                        });
                    }
                    Some(_) => {}
                }
            }
        }
    }
    Ok(agreed)
}

/// Returns true for status codes that never carry a message body:
/// `1xx`, `204`, and `304`.
pub fn status_has_no_body(code: u16) -> bool {
    (100..=199).contains(&code) || code == 204 || code == 304
}

/// Parses a status line such as `HTTP/1.1 200 OK` into version, code, and
/// reason phrase. The reason phrase may be empty.
pub fn parse_status_line(line: &str) -> Result<(HttpVersion, u16, String), HttpParseError> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let (version_text, rest) = trimmed
        .split_once(' ')
        .ok_or(HttpParseError::InvalidStatusLine)?;
    let version = parse_version(version_text)?;
    let rest = rest.trim_start_matches([' ', '\t']);
    if rest.is_empty() {
        return Err(HttpParseError::InvalidStatusLine);
    }
    let (code_text, reason) = match rest.find([' ', '\t']) {
        Some(index) => (&rest[..index], rest[index..].trim()),
        None => (rest, ""),
    };
    let code = parse_status_code(code_text)?;
    Ok((version, code, reason.to_string()))
}

/// Parses the `HTTP/x.y` token of a status line. Only HTTP/1.0 and
/// HTTP/1.1 are accepted.
pub fn parse_version(text: &str) -> Result<HttpVersion, HttpParseError> {
    let numbers = text
        .strip_prefix("HTTP/")
        .ok_or(HttpParseError::InvalidStatusLine)?;
    let (major_text, minor_text) = numbers
        .split_once('.')
        .ok_or(HttpParseError::InvalidStatusLine)?;
    let major = parse_version_number(major_text)?;
    let minor = parse_version_number(minor_text)?;
    let version = HttpVersion::new(major, minor);
    if version.is_http10() || version.is_http11() {
        Ok(version)
    } else {
        Err(HttpParseError::UnsupportedVersion { major, minor })
    }
}

/// Parses one decimal version component into a `u8`.
pub fn parse_version_number(text: &str) -> Result<u8, HttpParseError> {
    if text.is_empty() || text.len() > 3 {
        return Err(HttpParseError::InvalidStatusLine);
    }
    let mut result: u8 = 0;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            return Err(HttpParseError::InvalidStatusLine);
        }
        result = result
            .checked_mul(10)
            .and_then(|scaled| scaled.checked_add(byte - b'0'))
            .ok_or(HttpParseError::InvalidStatusLine)?;
    }
    Ok(result)
}

/// Parses a three-digit status code in `100..=999`.
pub fn parse_status_code(text: &str) -> Result<u16, HttpParseError> {
    if text.len() != 3 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(HttpParseError::InvalidStatusCode);
    }
    let mut code: u16 = 0;
    for byte in text.bytes() {
        code = code
            .checked_mul(10)
            .and_then(|scaled| scaled.checked_add(u16::from(byte - b'0')))
            .ok_or(HttpParseError::InvalidStatusCode)?;
    }
    if code < 100 {
        return Err(HttpParseError::InvalidStatusCode);
    }
    Ok(code)
}

/// Parses one header line of the form `Name: value`.
pub fn parse_header_line(line: &str) -> Result<HttpHeader, HttpParseError> {
    let (name, value) = line
        .split_once(':')
        .ok_or(HttpParseError::InvalidHeaderLine)?;
    let name = name.trim_end();
    if !is_valid_header_name(name) {
        return Err(HttpParseError::InvalidHeaderName);
    }
    let value = value.trim_matches([' ', '\t']);
    Ok(HttpHeader::new(name, value))
}

/// Parses the header lines that follow the status line. Obsolete folded
/// lines (starting with a space or tab) are joined onto the previous
/// field with a single space.
pub fn parse_header_lines(
    lines: &[&str],
    max_headers: usize,
) -> Result<Vec<HttpHeader>, HttpParseError> {
    let mut headers: Vec<HttpHeader> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            let continuation = line.trim();
            match headers.last_mut() {
                Some(previous) => {
                    if !previous.value.is_empty() && !continuation.is_empty() {
                        previous.value.push(' ');
                    }
                    previous.value.push_str(continuation);
                }
                None => return Err(HttpParseError::InvalidHeaderLine),
            }
            continue;
        }
        if headers.len() >= max_headers {
            return Err(HttpParseError::TooManyHeaders { limit: max_headers });
        }
        headers.push(parse_header_line(line)?);
    }
    Ok(headers)
}

/// Decodes a chunked body with the default body-size limit, discarding
/// any trailer fields.
pub fn decode_chunked(input: &[u8]) -> Result<Vec<u8>, HttpParseError> {
    decode_chunked_limited(input, MAX_BODY_BYTES)
}

/// Decodes a chunked body, enforcing `max_body_bytes` on the result.
pub fn decode_chunked_limited(
    input: &[u8],
    max_body_bytes: usize,
) -> Result<Vec<u8>, HttpParseError> {
    decode_chunked_with_consumed(input, max_body_bytes).map(|(body, _consumed)| body)
}

/// Decodes a chunked body and also reports how many input bytes it
/// consumed, so a caller can locate whatever follows (for example a
/// pipelined response). Trailer fields after the terminal zero chunk are
/// validated for shape and then discarded. Input that ends immediately
/// after the terminal chunk line is accepted.
pub fn decode_chunked_with_consumed(
    input: &[u8],
    max_body_bytes: usize,
) -> Result<(Vec<u8>, usize), HttpParseError> {
    let mut body: Vec<u8> = Vec::new();
    let mut pos: usize = 0;
    loop {
        if pos >= input.len() {
            return Err(HttpParseError::TruncatedChunk);
        }
        let (line_end, next) = find_line_end(input, pos).ok_or(HttpParseError::TruncatedChunk)?;
        if line_end.saturating_sub(pos) > MAX_CHUNK_LINE_BYTES {
            return Err(HttpParseError::InvalidChunkSize);
        }
        let line = std::str::from_utf8(&input[pos..line_end])
            .map_err(|_| HttpParseError::InvalidChunkSize)?;
        let size_text = line.split(';').next().unwrap_or("");
        let size = parse_chunk_size(size_text)?;
        pos = next;
        if size == 0 {
            let consumed = consume_trailers(input, pos)?;
            return Ok((body, consumed));
        }
        let Some(total) = body.len().checked_add(size) else {
            return Err(HttpParseError::BodyTooLarge {
                limit: max_body_bytes,
                actual: usize::MAX,
            });
        };
        if total > max_body_bytes {
            return Err(HttpParseError::BodyTooLarge {
                limit: max_body_bytes,
                actual: total,
            });
        }
        let data_end = pos
            .checked_add(size)
            .ok_or(HttpParseError::TruncatedChunk)?;
        if data_end > input.len() {
            return Err(HttpParseError::TruncatedChunk);
        }
        body.extend_from_slice(&input[pos..data_end]);
        pos = consume_chunk_terminator(input, data_end)?;
    }
}

/// Consumes the line terminator that must follow chunk data, returning
/// the index of the next chunk-size line.
pub fn consume_chunk_terminator(input: &[u8], pos: usize) -> Result<usize, HttpParseError> {
    match input.get(pos) {
        None => Err(HttpParseError::TruncatedChunk),
        Some(b'\n') => Ok(pos.saturating_add(1)),
        Some(b'\r') => {
            if input.get(pos.saturating_add(1)) == Some(&b'\n') {
                Ok(pos.saturating_add(2))
            } else {
                Err(HttpParseError::InvalidChunkTerminator)
            }
        }
        Some(_) => Err(HttpParseError::InvalidChunkTerminator),
    }
}

/// Consumes trailer fields after the terminal zero chunk, up to and
/// including the blank line, and returns the consumed end index. Input
/// that simply ends is accepted as the end of the trailers.
pub fn consume_trailers(input: &[u8], start: usize) -> Result<usize, HttpParseError> {
    let mut pos = start;
    loop {
        if pos >= input.len() {
            return Ok(input.len());
        }
        match find_line_end(input, pos) {
            None => {
                let rest = std::str::from_utf8(&input[pos..])
                    .map_err(|_| HttpParseError::InvalidHeaderEncoding)?;
                if !rest.trim().is_empty() {
                    parse_header_line(rest.trim_end_matches('\r'))?;
                }
                return Ok(input.len());
            }
            Some((line_end, next)) => {
                if line_end == pos {
                    return Ok(next);
                }
                let line = std::str::from_utf8(&input[pos..line_end])
                    .map_err(|_| HttpParseError::InvalidHeaderEncoding)?;
                parse_header_line(line)?;
                pos = next;
            }
        }
    }
}

/// Frames and extracts the body that follows the header block, applying
/// the no-body, chunked, content-length, and close-delimited rules in
/// that order.
pub fn extract_body(
    status_code: u16,
    headers: &[HttpHeader],
    rest: &[u8],
    max_body_bytes: usize,
) -> Result<Vec<u8>, HttpParseError> {
    if status_has_no_body(status_code) {
        return Ok(Vec::new());
    }
    let tokens = transfer_encoding_tokens(headers);
    if !tokens.is_empty() {
        for (index, token) in tokens.iter().enumerate() {
            let is_last = index.saturating_add(1) == tokens.len();
            if token == "chunked" && !is_last {
                return Err(HttpParseError::UnsupportedTransferEncoding(token.clone()));
            } else if token != "chunked" && token != "identity" {
                return Err(HttpParseError::UnsupportedTransferEncoding(token.clone()));
            }
        }
        if tokens.last().is_some_and(|token| token == "chunked") {
            return decode_chunked_limited(rest, max_body_bytes);
        }
    }
    match agreed_content_length(headers)? {
        Some(length) => {
            if length > max_body_bytes {
                return Err(HttpParseError::BodyTooLarge {
                    limit: max_body_bytes,
                    actual: length,
                });
            }
            if rest.len() < length {
                return Err(HttpParseError::BodyTooShort {
                    expected: length,
                    actual: rest.len(),
                });
            }
            Ok(rest[..length].to_vec())
        }
        None => {
            if rest.len() > max_body_bytes {
                return Err(HttpParseError::BodyTooLarge {
                    limit: max_body_bytes,
                    actual: rest.len(),
                });
            }
            Ok(rest.to_vec())
        }
    }
}

/// Parses a complete HTTP response with the default limits.
pub fn parse_response(input: &[u8]) -> Result<HttpResponse, HttpParseError> {
    parse_response_with_limits(input, ParseLimits::DEFAULT)
}

/// Parses a complete HTTP response with explicit limits. Bytes beyond a
/// content-length or chunked body are ignored, which keeps pipelined
/// input harmless.
pub fn parse_response_with_limits(
    input: &[u8],
    limits: ParseLimits,
) -> Result<HttpResponse, HttpParseError> {
    if input.is_empty() {
        return Err(HttpParseError::EmptyInput);
    }
    let header_end = match find_header_end(input) {
        Some(end) => end,
        None => {
            if input.len() > limits.max_header_bytes {
                return Err(HttpParseError::HeaderTooLarge {
                    limit: limits.max_header_bytes,
                    actual: input.len(),
                });
            }
            return Err(HttpParseError::MissingHeaderTerminator);
        }
    };
    if header_end > limits.max_header_bytes {
        return Err(HttpParseError::HeaderTooLarge {
            limit: limits.max_header_bytes,
            actual: header_end,
        });
    }
    let head = std::str::from_utf8(&input[..header_end])
        .map_err(|_| HttpParseError::InvalidHeaderEncoding)?;
    let mut lines: Vec<&str> = head
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    let (status_line, header_lines) = match lines.split_first() {
        Some(pair) => pair,
        None => return Err(HttpParseError::InvalidStatusLine),
    };
    let (version, status_code, reason) = parse_status_line(status_line)?;
    let headers = parse_header_lines(header_lines, limits.max_headers)?;
    let body = extract_body(
        status_code,
        &headers,
        &input[header_end..],
        limits.max_body_bytes,
    )?;
    Ok(HttpResponse {
        version,
        status_code,
        reason,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_length_response() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                    Content-Length: 7\r\n\r\n{\"a\":1}";
        let response = parse_response(raw).expect("valid response");
        assert_eq!(response.version, HttpVersion::HTTP_11);
        assert_eq!(response.status_code, 200);
        assert_eq!(response.reason, "OK");
        assert!(response.is_success());
        assert_eq!(response.header("content-type"), Some("application/json"));
        assert_eq!(response.content_length(), Some(7));
        assert_eq!(response.body_str().expect("utf8 body"), "{\"a\":1}");
        assert_eq!(response.body_len(), 7);
        assert!(!response.is_body_empty());
    }

    #[test]
    fn decodes_chunked_body_with_extensions_and_trailers() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                    5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: done\r\n\r\n";
        let response = parse_response(raw).expect("chunked response");
        assert!(response.is_chunked());
        assert_eq!(response.body, b"hello world".to_vec());
    }

    #[test]
    fn chunked_wins_over_content_length_and_reports_consumed() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\n\
                    Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\nNEXT";
        let response = parse_response(raw).expect("chunked wins");
        assert_eq!(response.body, b"abc".to_vec());
        let chunked = b"A\r\n0123456789\r\n0\r\n\r\nTAIL";
        let (body, consumed) = decode_chunked_with_consumed(chunked, 1024).expect("hex chunk");
        assert_eq!(body.len(), 10);
        assert_eq!(&chunked[consumed..], b"TAIL");
    }

    #[test]
    fn accepts_lf_only_and_close_delimited_body() {
        let raw = b"HTTP/1.0 404 Not Found\nServer: test\n\nmissing";
        let response = parse_response(raw).expect("lf response");
        assert_eq!(response.version, HttpVersion::HTTP_10);
        assert!(response.is_client_error());
        assert_eq!(response.body, b"missing".to_vec());
        assert_eq!(response.header("SERVER"), Some("test"));
    }

    #[test]
    fn header_lookup_duplicates_and_folding() {
        let raw = b"HTTP/1.1 200 OK\r\nX-Multi: one\r\nx-multi: two\r\n\
                    X-Folded: first\r\n second\r\nContent-Length: 0\r\n\r\n";
        let response = parse_response(raw).expect("headers");
        let values: Vec<&str> = response.header_values("X-MULTI").collect();
        assert_eq!(values, vec!["one", "two"]);
        assert_eq!(response.header("x-folded"), Some("first second"));
        assert!(response.has_header("content-length"));
        assert!(response.is_body_empty());
    }

    #[test]
    fn no_body_statuses_ignore_trailing_bytes() {
        let raw = b"HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\nhello";
        let response = parse_response(raw).expect("204 response");
        assert!(response.body.is_empty());
        assert!(status_has_no_body(304));
        assert!(status_has_no_body(101));
        assert!(!status_has_no_body(200));
    }

    #[test]
    fn extra_bytes_after_content_length_are_ignored() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloHTTP/1.1 500";
        let response = parse_response(raw).expect("pipelined bytes");
        assert_eq!(response.body, b"hello".to_vec());
    }

    #[test]
    fn rejects_empty_and_unterminated_input() {
        assert_eq!(parse_response(b""), Err(HttpParseError::EmptyInput));
        let err = parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n");
        assert_eq!(err, Err(HttpParseError::MissingHeaderTerminator));
        assert_eq!(find_header_end(b"HTTP/1.1 200 OK\r\n\r\nx"), Some(19));
    }

    #[test]
    fn rejects_malformed_status_lines() {
        assert_eq!(
            parse_response(b"HELLO\r\n\r\n"),
            Err(HttpParseError::InvalidStatusLine)
        );
        let err = parse_response(b"HTTP/1.1 99 Weird\r\n\r\n");
        assert_eq!(err, Err(HttpParseError::InvalidStatusCode));
        let err = parse_response(b"HTTP/2.0 200 OK\r\n\r\n");
        assert_eq!(
            err,
            Err(HttpParseError::UnsupportedVersion { major: 2, minor: 0 })
        );
        let (version, code, reason) =
            parse_status_line("HTTP/1.1 429").expect("empty reason is allowed");
        assert_eq!(version, HttpVersion::HTTP_11);
        assert_eq!(code, 429);
        assert_eq!(reason, "");
        assert_eq!(canonical_reason(429), Some("Too Many Requests"));
        assert_eq!(canonical_reason(599), None);
        assert_eq!(status_class_for(503), StatusClass::ServerError);
        assert_eq!(StatusClass::Success.as_str(), "success");
    }

    #[test]
    fn rejects_bad_headers_and_conflicting_lengths() {
        let err = parse_response(b"HTTP/1.1 200 OK\r\nNoColonHere\r\n\r\n");
        assert_eq!(err, Err(HttpParseError::InvalidHeaderLine));
        let err = parse_response(b"HTTP/1.1 200 OK\r\nBad Name: x\r\n\r\n");
        assert_eq!(err, Err(HttpParseError::InvalidHeaderName));
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\nhello!";
        let err = parse_response(raw);
        assert_eq!(
            err,
            Err(HttpParseError::ConflictingContentLength { first: 5, other: 6 })
        );
        let err = parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: -5\r\n\r\n");
        assert_eq!(err, Err(HttpParseError::InvalidContentLength));
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5, 5\r\n\r\nhello";
        let agreed = parse_response(raw).expect("agreeing repeats");
        assert_eq!(agreed.body_len(), 5);
    }

    #[test]
    fn rejects_short_bodies_and_bad_chunks() {
        let err = parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort");
        assert_eq!(
            err,
            Err(HttpParseError::BodyTooShort {
                expected: 10,
                actual: 5
            })
        );
        let err = decode_chunked(b"zz\r\nhello\r\n0\r\n\r\n");
        assert_eq!(err, Err(HttpParseError::InvalidChunkSize));
        assert_eq!(
            decode_chunked(b"5\r\nhel"),
            Err(HttpParseError::TruncatedChunk)
        );
        let err = decode_chunked(b"3\r\nabcXX0\r\n\r\n");
        assert_eq!(err, Err(HttpParseError::InvalidChunkTerminator));
        assert_eq!(
            decode_chunked(b"3\r\nabc\r\n"),
            Err(HttpParseError::TruncatedChunk)
        );
    }

    #[test]
    fn enforces_limits_and_encoding_rules() {
        let limits = ParseLimits::new(1024, 2, 4);
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
        let err = parse_response_with_limits(raw, limits);
        assert_eq!(
            err,
            Err(HttpParseError::BodyTooLarge {
                limit: 4,
                actual: 5
            })
        );
        let raw = b"HTTP/1.1 200 OK\r\nA: 1\r\nB: 2\r\nC: 3\r\n\r\n";
        let err = parse_response_with_limits(raw, limits);
        assert_eq!(err, Err(HttpParseError::TooManyHeaders { limit: 2 }));
        let err = parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\nx");
        let expected = HttpParseError::UnsupportedTransferEncoding("gzip".to_string());
        assert_eq!(err, Err(expected));
        assert_eq!(ParseLimits::default(), ParseLimits::DEFAULT);
        assert_eq!(parse_chunk_size("ff"), Ok(255));
        assert_eq!(parse_content_length_value(" 42 "), Ok(42));
        assert!(is_valid_header_name("x-custom_1"));
        assert!(!is_valid_header_name("bad name"));
        assert_eq!(format!("{}", HttpVersion::HTTP_11), "HTTP/1.1");
        assert_eq!(
            format!("{}", HttpParseError::InvalidChunkSize),
            "invalid chunk size"
        );
    }
}
