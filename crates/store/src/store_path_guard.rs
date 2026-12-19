//! Safe data-path joining for the store crate.
//!
//! Pure lexical logic only: this module performs no file or network I/O.
//! It joins a caller-supplied relative path onto a trusted base directory
//! while rejecting anything that could escape that base:
//!
//! - parent-directory traversal (`..` segments, either separator),
//! - absolute paths (`/etc/passwd`, `\windows`, `C:\data`, UNC shares),
//! - drive-relative paths (`C:secret`),
//! - home-directory expansion (`~`, `~/...`),
//! - NUL bytes and other control characters,
//! - Windows-hostile segments (reserved device names, `:` alternate data
//!   streams, trailing dots or spaces, `<>"|?*`).
//!
//! Both `/` and `\` are treated as separators on every platform, so a path
//! crafted for Windows cannot slip past a guard running on Unix (or the
//! reverse). Accepted paths are normalized to `/` separators with `.`
//! segments and duplicate separators removed. Because the check is purely
//! lexical, it does not resolve symlinks; callers that need that guarantee
//! must canonicalize on disk as a second step.

use std::fmt;

/// Why a path was rejected by the guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorePathError {
    /// The base directory string was empty.
    EmptyBase,
    /// The relative path was empty or normalized to nothing (e.g. `.`).
    EmptyRelative,
    /// A path that had to name something was empty.
    EmptyPath,
    /// The relative path was absolute, so it would escape the base.
    AbsolutePath,
    /// A `..` segment would climb above the base.
    ParentTraversal,
    /// The path started with `~`, which shells expand to a home directory.
    HomeExpansion,
    /// The path contained a NUL byte or another control character.
    ControlCharacter,
    /// A single path segment contained illegal characters or endings.
    InvalidSegment,
    /// A segment used a reserved Windows device name such as `CON`.
    ReservedName,
    /// The path form itself is unsupported (UNC share, drive-relative).
    InvalidPath,
    /// A candidate path was not lexically inside the base directory.
    EscapesBase,
}

impl fmt::Display for StorePathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::EmptyBase => "base directory path is empty",
            Self::EmptyRelative => "relative path is empty",
            Self::EmptyPath => "path is empty",
            Self::AbsolutePath => "relative path must not be absolute",
            Self::ParentTraversal => "path contains parent-directory traversal",
            Self::HomeExpansion => "path must not use home-directory expansion",
            Self::ControlCharacter => "path contains a control character",
            Self::InvalidSegment => "path contains an invalid segment",
            Self::ReservedName => "path contains a reserved device name",
            Self::InvalidPath => "path form is not supported",
            Self::EscapesBase => "path escapes the base directory",
        };
        f.write_str(message)
    }
}

impl std::error::Error for StorePathError {}

/// A validated join of a base directory and a safe relative path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SafeDataPath {
    /// Normalized base directory.
    pub base: String,
    /// Normalized relative path, using `/` separators.
    pub relative: String,
    /// `base` and `relative` joined with a single `/`.
    pub joined: String,
}

impl SafeDataPath {
    /// Validates `base` and `relative`, then joins them safely.
    pub fn new(base: &str, relative: &str) -> Result<Self, StorePathError> {
        let base = validate_base_path(base)?;
        let relative = normalize_relative_path(relative)?;
        let joined = join_normalized(&base, &relative);
        Ok(Self {
            base,
            relative,
            joined,
        })
    }

    /// The normalized base directory.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The normalized relative path.
    pub fn relative(&self) -> &str {
        &self.relative
    }

    /// The full joined path.
    pub fn joined(&self) -> &str {
        &self.joined
    }

    /// The full joined path, for handing to filesystem APIs.
    pub fn as_str(&self) -> &str {
        &self.joined
    }

    /// Consumes the value and returns the full joined path.
    pub fn into_joined(self) -> String {
        self.joined
    }
}

/// A reusable guard bound to one validated base directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StorePathGuard {
    /// Normalized base directory every join stays inside.
    pub base: String,
}

impl StorePathGuard {
    /// Creates a guard for `base`, rejecting empty or traversing bases.
    pub fn new(base: &str) -> Result<Self, StorePathError> {
        Ok(Self {
            base: validate_base_path(base)?,
        })
    }

    /// The normalized base directory.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Joins `relative` onto the base, rejecting any escape attempt.
    pub fn join(&self, relative: &str) -> Result<SafeDataPath, StorePathError> {
        SafeDataPath::new(&self.base, relative)
    }

    /// Like [`StorePathGuard::join`], returning only the joined string.
    pub fn join_str(&self, relative: &str) -> Result<String, StorePathError> {
        Ok(self.join(relative)?.into_joined())
    }

    /// Checks that an already-formed `candidate` path stays inside the base.
    pub fn ensure_within(&self, candidate: &str) -> Result<String, StorePathError> {
        ensure_within_base(&self.base, candidate)
    }
}

/// Returns `true` when `ch` separates path segments on some platform.
pub fn is_separator(ch: char) -> bool {
    ch == '/' || ch == '\\'
}

/// Returns `true` when `path` begins with a separator.
pub fn starts_with_separator(path: &str) -> bool {
    path.chars().next().is_some_and(is_separator)
}

/// Returns `true` when `path` begins with a Windows drive prefix (`C:`).
pub fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Returns `true` when `path` is absolute on Unix or Windows.
///
/// Drive-relative forms such as `C:secret` are not absolute, but the guard
/// rejects them anyway; use [`is_safe_relative_path`] for the full check.
pub fn is_absolute_path(path: &str) -> bool {
    if starts_with_separator(path) {
        return true;
    }
    has_windows_drive_prefix(path)
        && path
            .as_bytes()
            .get(2)
            .is_some_and(|byte| *byte == b'/' || *byte == b'\\')
}

/// Returns `true` when any segment of `path` is exactly `..`.
pub fn contains_parent_traversal(path: &str) -> bool {
    path.split(is_separator).any(|segment| segment == "..")
}

/// Returns `true` when `segment` is a reserved Windows device name.
///
/// Matching is case-insensitive and ignores any extension, so `con`,
/// `CON.txt`, and `lpt1.log` are all reserved.
pub fn is_reserved_windows_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let bytes = upper.as_bytes();
    bytes.len() == 4
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && bytes[3].is_ascii_digit()
}

/// Validates one already-split path segment (never `.` or `..`).
pub fn validate_segment(segment: &str) -> Result<(), StorePathError> {
    if segment.is_empty() {
        return Err(StorePathError::InvalidSegment);
    }
    if segment.chars().any(|ch| ch.is_control()) {
        return Err(StorePathError::ControlCharacter);
    }
    if segment
        .chars()
        .any(|ch| matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err(StorePathError::InvalidSegment);
    }
    if segment.ends_with('.') || segment.ends_with(' ') {
        return Err(StorePathError::InvalidSegment);
    }
    if is_reserved_windows_name(segment) {
        return Err(StorePathError::ReservedName);
    }
    Ok(())
}

/// Normalizes `path` lexically, optionally allowing an absolute form.
///
/// Separators become `/`, `.` segments and duplicate separators are
/// dropped, and a Windows drive letter is uppercased. Parent traversal,
/// home expansion, control characters, UNC shares, and drive-relative
/// forms are always rejected.
pub fn normalize_lexical_path(path: &str, allow_absolute: bool) -> Result<String, StorePathError> {
    if path.is_empty() {
        return Err(StorePathError::EmptyPath);
    }
    if path.chars().any(|ch| ch.is_control()) {
        return Err(StorePathError::ControlCharacter);
    }
    if path.starts_with('~') {
        return Err(StorePathError::HomeExpansion);
    }

    let mut prefix = String::new();
    let mut rest = path;
    if has_windows_drive_prefix(path) {
        if !is_absolute_path(path) {
            return Err(StorePathError::InvalidPath);
        }
        if !allow_absolute {
            return Err(StorePathError::AbsolutePath);
        }
        let drive = (path.as_bytes()[0] as char).to_ascii_uppercase();
        prefix = format!("{drive}:/");
        rest = &path[3..];
    } else if starts_with_separator(path) {
        let second_is_separator = path.chars().nth(1).is_some_and(is_separator);
        if second_is_separator {
            return Err(StorePathError::InvalidPath);
        }
        if !allow_absolute {
            return Err(StorePathError::AbsolutePath);
        }
        prefix = String::from("/");
        rest = &path[1..];
    }

    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(is_separator) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(StorePathError::ParentTraversal);
        }
        validate_segment(segment)?;
        segments.push(segment);
    }

    if segments.is_empty() {
        if !prefix.is_empty() {
            return Ok(prefix);
        }
        if allow_absolute {
            return Ok(String::from("."));
        }
        return Err(StorePathError::EmptyRelative);
    }

    let joined = segments.join("/");
    if prefix.is_empty() {
        Ok(joined)
    } else {
        Ok(format!("{prefix}{joined}"))
    }
}

/// Validates and normalizes a trusted base directory.
///
/// The base may be absolute or relative, but it must be non-empty and must
/// not itself contain parent traversal or home expansion.
pub fn validate_base_path(base: &str) -> Result<String, StorePathError> {
    if base.is_empty() {
        return Err(StorePathError::EmptyBase);
    }
    normalize_lexical_path(base, true)
}

/// Validates and normalizes a relative path that must stay under a base.
pub fn normalize_relative_path(relative: &str) -> Result<String, StorePathError> {
    if relative.is_empty() {
        return Err(StorePathError::EmptyRelative);
    }
    normalize_lexical_path(relative, false)
}

/// Returns `true` when `relative` is safe to join onto any base.
pub fn is_safe_relative_path(relative: &str) -> bool {
    normalize_relative_path(relative).is_ok()
}

/// Joins two already-normalized paths with exactly one separator.
pub fn join_normalized(base: &str, relative: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{relative}")
    } else {
        format!("{base}/{relative}")
    }
}

/// Safely joins `relative` onto `base`, rejecting every escape form.
pub fn join_data_path(base: &str, relative: &str) -> Result<String, StorePathError> {
    Ok(SafeDataPath::new(base, relative)?.into_joined())
}

/// Checks that `candidate` is lexically inside `base`.
///
/// The candidate may equal the base or name something beneath it. Sibling
/// directories that merely share a string prefix (`/data2` versus `/data`)
/// are rejected, as is any parent traversal.
pub fn ensure_within_base(base: &str, candidate: &str) -> Result<String, StorePathError> {
    let base = validate_base_path(base)?;
    if candidate.is_empty() {
        return Err(StorePathError::EmptyPath);
    }
    let candidate = normalize_lexical_path(candidate, true)?;

    if base == "." {
        if is_absolute_path(&candidate) {
            return Err(StorePathError::EscapesBase);
        }
        return Ok(candidate);
    }
    if candidate == base {
        return Ok(candidate);
    }
    let inside = if base.ends_with('/') {
        candidate.starts_with(&base)
    } else {
        candidate.starts_with(&format!("{base}/"))
    };
    if inside {
        Ok(candidate)
    } else {
        Err(StorePathError::EscapesBase)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_simple_relative_path() {
        assert_eq!(
            join_data_path("/var/lib/bot", "candles/btcusdt-15m.json"),
            Ok(String::from("/var/lib/bot/candles/btcusdt-15m.json"))
        );
        assert_eq!(
            join_data_path("data", "state.json"),
            Ok(String::from("data/state.json"))
        );
    }

    #[test]
    fn rejects_parent_traversal_in_all_positions() {
        for hostile in [
            "..",
            "../secret",
            "..\\secret",
            "candles/../../secret",
            "candles/..",
            "a/b/../../../etc/passwd",
        ] {
            assert_eq!(
                join_data_path("/var/lib/bot", hostile),
                Err(StorePathError::ParentTraversal),
                "expected traversal rejection for {hostile}"
            );
            assert!(contains_parent_traversal(hostile));
            assert!(!is_safe_relative_path(hostile));
        }
    }

    #[test]
    fn rejects_absolute_and_drive_escapes() {
        for hostile in [
            "/etc/passwd",
            "\\windows\\system32",
            "C:\\data\\x",
            "c:/data/x",
        ] {
            assert_eq!(
                join_data_path("/var/lib/bot", hostile),
                Err(StorePathError::AbsolutePath),
                "expected absolute rejection for {hostile}"
            );
            assert!(is_absolute_path(hostile));
        }
        assert_eq!(
            join_data_path("/var/lib/bot", "C:secret"),
            Err(StorePathError::InvalidPath)
        );
        assert_eq!(
            join_data_path("/var/lib/bot", "\\\\server\\share\\x"),
            Err(StorePathError::InvalidPath)
        );
        assert_eq!(
            join_data_path("/var/lib/bot", "~/secret"),
            Err(StorePathError::HomeExpansion)
        );
    }

    #[test]
    fn normalizes_separators_and_dot_segments() {
        assert_eq!(
            join_data_path("/var/lib/bot/", "candles//./btcusdt\\15m.json"),
            Ok(String::from("/var/lib/bot/candles/btcusdt/15m.json"))
        );
        assert_eq!(normalize_relative_path("./a/./b/"), Ok(String::from("a/b")));
        assert_eq!(join_data_path("/", "x.txt"), Ok(String::from("/x.txt")));
        assert_eq!(
            join_data_path("C:\\bot\\data\\", "x.txt"),
            Ok(String::from("C:/bot/data/x.txt"))
        );
        assert_eq!(join_data_path(".", "x.txt"), Ok(String::from("./x.txt")));
    }

    #[test]
    fn rejects_empty_control_and_hostile_segments() {
        assert_eq!(join_data_path("", "x.txt"), Err(StorePathError::EmptyBase));
        assert_eq!(
            join_data_path("data", ""),
            Err(StorePathError::EmptyRelative)
        );
        assert_eq!(
            join_data_path("data", "."),
            Err(StorePathError::EmptyRelative)
        );
        assert_eq!(
            join_data_path("data", "x\0y"),
            Err(StorePathError::ControlCharacter)
        );
        assert_eq!(
            join_data_path("data", "file.txt:stream"),
            Err(StorePathError::InvalidSegment)
        );
        assert_eq!(
            join_data_path("data", "name."),
            Err(StorePathError::InvalidSegment)
        );
        assert_eq!(
            join_data_path("data", "CON.txt"),
            Err(StorePathError::ReservedName)
        );
        assert!(is_reserved_windows_name("lpt1.log"));
        assert!(!is_reserved_windows_name("console.log"));
    }

    #[test]
    fn rejects_traversing_base() {
        assert_eq!(
            join_data_path("../outside", "x.txt"),
            Err(StorePathError::ParentTraversal)
        );
        assert_eq!(
            StorePathGuard::new("data/../../outside"),
            Err(StorePathError::ParentTraversal)
        );
    }

    #[test]
    fn ensure_within_base_checks_containment() {
        assert_eq!(
            ensure_within_base("/var/lib/bot", "/var/lib/bot/candles/x.json"),
            Ok(String::from("/var/lib/bot/candles/x.json"))
        );
        assert_eq!(
            ensure_within_base("/var/lib/bot", "/var/lib/bot"),
            Ok(String::from("/var/lib/bot"))
        );
        assert_eq!(
            ensure_within_base("/var/lib/bot", "/var/lib/bot2/x.json"),
            Err(StorePathError::EscapesBase)
        );
        assert_eq!(
            ensure_within_base("/var/lib/bot", "/var/lib/bot/../secret"),
            Err(StorePathError::ParentTraversal)
        );
        assert_eq!(
            ensure_within_base(".", "candles/x.json"),
            Ok(String::from("candles/x.json"))
        );
        assert_eq!(
            ensure_within_base(".", "/etc/passwd"),
            Err(StorePathError::EscapesBase)
        );
    }

    #[test]
    fn guard_reuse_and_safe_path_accessors() {
        let guard = StorePathGuard::new("data/").expect("valid base");
        assert_eq!(guard.base(), "data");
        let joined = guard.join("candles/x.json").expect("safe relative");
        assert_eq!(joined.base(), "data");
        assert_eq!(joined.relative(), "candles/x.json");
        assert_eq!(joined.as_str(), "data/candles/x.json");
        assert_eq!(joined.into_joined(), "data/candles/x.json");
        assert_eq!(
            guard.join_str("state.json"),
            Ok(String::from("data/state.json"))
        );
        assert!(guard.join("../escape").is_err());
        assert!(is_safe_relative_path("candles/btcusdt-15m.json"));
    }
}
