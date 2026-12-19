//! Argument parsing for the `dataset verify` command.
//!
//! Pure logic only: no I/O, credentials, or orders. Tokens after
//! `dataset verify` become validated [`DatasetVerifyArgs`] for a separate
//! layer checking a recorded candle CSV (row count, spacing, optional
//! SHA-256). Defaults match the Step 4 recorded dataset: BTCUSDT 15m,
//! Sep-Nov 2026, 8736 rows at 900000 ms. Verification proves only that
//! the file matches expectations, nothing about returns.

use std::fmt;
/// Step 4 recorded-dataset defaults and sanity bounds.
pub const DEFAULT_DATASET_PATH: &str = "data/btcusdt_15m_recorded.csv";
pub const DEFAULT_MANIFEST_PATH: &str = "data/MANIFEST.md";
pub const DEFAULT_EXPECTED_CANDLES: u64 = 8736;
pub const DEFAULT_SPACING_MS: u64 = 900_000;
pub const MAX_EXPECTED_CANDLES: u64 = 10_000_000;
pub const MAX_SPACING_MS: u64 = 7 * 24 * 60 * 60 * 1000;
pub const MAX_PATH_LEN: usize = 4096;
pub const USAGE: &str = "\
Usage: dataset verify [--path PATH] [--manifest PATH|--no-manifest]
                      [--expected-candles N] [--spacing-ms MS] [--sha256 HEX]
                      [--strict] [--help]
Verify a recorded candle CSV: row count, spacing, optional SHA-256. Read-only.
  -p, --path <PATH>          Dataset CSV (default: data/btcusdt_15m_recorded.csv)
  -m, --manifest <PATH>      Manifest file (default: data/MANIFEST.md)
      --no-manifest          Skip the manifest check
  -n, --expected-candles <N> Expected candle rows (default: 8736)
      --spacing-ms <MS>      Expected open-time spacing (default: 900000)
      --sha256 <HEX>         Expected SHA-256 of the CSV (64 hex chars)
      --strict               Fail on warnings, not only on errors
  -h, --help                 Show this help text
A bare positional argument is the dataset path.";
/// Validated arguments for the `dataset verify` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetVerifyArgs {
    pub path: String,
    pub manifest: Option<String>,
    pub expected_candles: u64,
    pub spacing_ms: u64,
    pub sha256: Option<String>,
    pub strict: bool,
    pub help: bool,
}
impl Default for DatasetVerifyArgs {
    fn default() -> Self {
        Self {
            path: DEFAULT_DATASET_PATH.to_owned(),
            manifest: Some(DEFAULT_MANIFEST_PATH.to_owned()),
            expected_candles: DEFAULT_EXPECTED_CANDLES,
            spacing_ms: DEFAULT_SPACING_MS,
            sha256: None,
            strict: false,
            help: false,
        }
    }
}
impl DatasetVerifyArgs {
    /// Parses tokens after `dataset verify`. Empty input yields defaults;
    /// malformed input yields [`DatasetVerifyArgsError`], never a panic.
    pub fn parse<I: IntoIterator<Item = S>, S: AsRef<str>>(
        args: I,
    ) -> Result<Self, DatasetVerifyArgsError> {
        let tokens: Vec<String> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let mut parsed = Self::default();
        let mut seen: Vec<&'static str> = Vec::new();
        let mut end_of_flags = false;
        let mut iter = tokens.into_iter().peekable();
        while let Some(token) = iter.next() {
            if !end_of_flags && token == "--" {
                end_of_flags = true;
                continue;
            }
            if end_of_flags || !token.starts_with('-') || token.len() == 1 {
                if seen.contains(&"path") {
                    return Err(DatasetVerifyArgsError::UnexpectedPositional(token));
                }
                parsed.path = validate_path(&token)?;
                seen.push("path");
                continue;
            }
            let (flag, inline) = split_flag_token(token);
            let Some(name) = canonical_flag(&flag) else {
                return Err(DatasetVerifyArgsError::UnknownFlag(flag));
            };
            if seen.contains(&name) {
                return Err(DatasetVerifyArgsError::DuplicateFlag(flag));
            }
            seen.push(name);
            if matches!(name, "help" | "strict" | "no-manifest") {
                if inline.is_some() {
                    return Err(DatasetVerifyArgsError::UnexpectedValue(flag));
                }
                match name {
                    "help" => parsed.help = true,
                    "strict" => parsed.strict = true,
                    _ => parsed.manifest = None,
                }
                continue;
            }
            let value = match inline {
                Some(value) => value,
                None => match iter.next_if(|n| !n.starts_with('-') || n.len() == 1) {
                    Some(value) => value,
                    None => return Err(DatasetVerifyArgsError::MissingValue(flag)),
                },
            };
            match name {
                "path" => parsed.path = validate_path(&value)?,
                "manifest" => parsed.manifest = Some(validate_path(&value)?),
                "expected-candles" => {
                    parsed.expected_candles = parse_bounded(&value, name, MAX_EXPECTED_CANDLES)?;
                }
                "spacing-ms" => parsed.spacing_ms = parse_bounded(&value, name, MAX_SPACING_MS)?,
                "sha256" => parsed.sha256 = Some(normalize_sha256(&value)?),
                _ => return Err(DatasetVerifyArgsError::UnknownFlag(flag)),
            }
        }
        if seen.contains(&"manifest") && seen.contains(&"no-manifest") {
            let what = "--manifest with --no-manifest".to_owned();
            return Err(DatasetVerifyArgsError::ConflictingFlags(what));
        }
        Ok(parsed)
    }
    /// Parses arguments from a slice of string tokens.
    pub fn parse_slice(args: &[&str]) -> Result<Self, DatasetVerifyArgsError> {
        Self::parse(args.iter().copied())
    }
}
impl fmt::Display for DatasetVerifyArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let manifest = self.manifest.as_deref().unwrap_or("none");
        let sha256 = self.sha256.as_deref().unwrap_or("none");
        write!(f, "path={} manifest={manifest} ", self.path)?;
        write!(f, "expected_candles={} ", self.expected_candles)?;
        write!(
            f,
            "spacing_ms={} sha256={sha256} strict={}",
            self.spacing_ms, self.strict
        )
    }
}
/// Errors from parsing dataset verify arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatasetVerifyArgsError {
    UnknownFlag(String),
    MissingValue(String),
    UnexpectedValue(String),
    DuplicateFlag(String),
    ConflictingFlags(String),
    UnexpectedPositional(String),
    InvalidPath(String),
    InvalidNumber {
        name: &'static str,
        value: String,
    },
    OutOfRange {
        name: &'static str,
        value: u64,
        max: u64,
    },
    InvalidSha256(String),
}
impl fmt::Display for DatasetVerifyArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFlag(flag) => write!(f, "unknown flag: {flag} (see --help)"),
            Self::MissingValue(flag) => write!(f, "missing value for {flag}"),
            Self::UnexpectedValue(flag) => write!(f, "flag {flag} does not take a value"),
            Self::DuplicateFlag(flag) => write!(f, "duplicate flag: {flag}"),
            Self::ConflictingFlags(what) => write!(f, "conflicting flags: {what}"),
            Self::UnexpectedPositional(v) => write!(f, "unexpected positional argument: {v}"),
            Self::InvalidPath(v) => write!(f, "invalid path '{v}'; expected a file path"),
            Self::InvalidNumber { name, value } => write!(f, "invalid {name} '{value}'"),
            Self::OutOfRange { name, value, max } => {
                write!(f, "{name} {value} out of range 1..={max}")
            }
            Self::InvalidSha256(v) => write!(f, "invalid sha256 '{v}'; expected 64 hex chars"),
        }
    }
}
impl std::error::Error for DatasetVerifyArgsError {}
/// Maps a flag token to its canonical option name, or `None` if unknown.
pub fn canonical_flag(flag: &str) -> Option<&'static str> {
    match flag {
        "--path" | "--dataset" | "--file" | "-p" => Some("path"),
        "--manifest" | "-m" => Some("manifest"),
        "--no-manifest" => Some("no-manifest"),
        "--expected-candles" | "--candles" | "--rows" | "-n" => Some("expected-candles"),
        "--spacing-ms" | "--spacing" => Some("spacing-ms"),
        "--sha256" | "--checksum" => Some("sha256"),
        "--strict" => Some("strict"),
        "--help" | "-h" => Some("help"),
        _ => None,
    }
}
/// Splits `--name=value`, `-nvalue`, and `-n=value` into flag and value.
pub fn split_flag_token(token: String) -> (String, Option<String>) {
    if token.starts_with("--") {
        match token.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (token, None),
        }
    } else if token.len() > 2
        && token
            .as_bytes()
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic())
    {
        // '-' plus an ASCII letter means byte index 2 is a char boundary.
        let (name, value) = token.split_at(2);
        (
            name.to_owned(),
            Some(value.strip_prefix('=').unwrap_or(value).to_owned()),
        )
    } else {
        (token, None)
    }
}
/// Validates a file path and returns it trimmed; no filesystem access.
pub fn validate_path(raw: &str) -> Result<String, DatasetVerifyArgsError> {
    let trimmed = raw.trim();
    let valid = !trimmed.is_empty()
        && trimmed != "-"
        && trimmed.len() <= MAX_PATH_LEN
        && !trimmed.ends_with('/')
        && !trimmed.ends_with('\\')
        && !trimmed.chars().any(|ch| ch.is_control());
    valid
        .then(|| trimmed.to_owned())
        .ok_or_else(|| DatasetVerifyArgsError::InvalidPath(trimmed.to_owned()))
}
/// Parses a plain decimal integer within `1..=max` for option `name`.
pub fn parse_bounded(
    raw: &str,
    name: &'static str,
    max: u64,
) -> Result<u64, DatasetVerifyArgsError> {
    let trimmed = raw.trim();
    let invalid = || DatasetVerifyArgsError::InvalidNumber {
        name,
        value: trimmed.to_owned(),
    };
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let value: u64 = trimmed.parse().map_err(|_| invalid())?;
    (1..=max)
        .contains(&value)
        .then_some(value)
        .ok_or(DatasetVerifyArgsError::OutOfRange { name, value, max })
}
/// Normalises a SHA-256 digest to lowercase, requiring 64 hex characters.
pub fn normalize_sha256(raw: &str) -> Result<String, DatasetVerifyArgsError> {
    let trimmed = raw.trim();
    (trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| trimmed.to_ascii_lowercase())
        .ok_or_else(|| DatasetVerifyArgsError::InvalidSha256(trimmed.to_owned()))
}
#[cfg(test)]
mod tests {
    use super::*;
    use DatasetVerifyArgsError as E;
    #[test]
    fn empty_args_use_recorded_dataset_defaults() {
        let args = DatasetVerifyArgs::parse_slice(&[]).expect("empty args parse");
        assert_eq!(args, DatasetVerifyArgs::default());
        assert_eq!(args.path, "data/btcusdt_15m_recorded.csv");
        assert_eq!(args.manifest.as_deref(), Some("data/MANIFEST.md"));
        assert_eq!((args.expected_candles, args.spacing_ms), (8736, 900_000));
        assert_eq!(args.sha256, None);
        assert!(!args.strict && !args.help);
        assert_eq!(
            (args.expected_candles - 1) * args.spacing_ms,
            8735 * 900_000
        );
        let help = DatasetVerifyArgs::parse_slice(&["--help"]).expect("help parses");
        assert!(help.help && USAGE.contains("--expected-candles"));
        assert_eq!(
            DatasetVerifyArgs::parse_slice(&["--strict=true"]).unwrap_err(),
            E::UnexpectedValue("--strict".to_owned())
        );
    }
    #[test]
    fn full_long_flags_parse_and_lowercase_sha256() {
        let digest = "D0DD4A9C2D6AEA780F46FA0901F757AEB9678FAA7C20485BA0C973D5C339A6FF";
        let args = DatasetVerifyArgs::parse_slice(&[
            "--path",
            "data/custom.csv",
            "--manifest",
            "data/custom.md",
            "--expected-candles",
            "100",
            "--spacing-ms",
            "60000",
            "--sha256",
            digest,
            "--strict",
        ])
        .expect("long flags parse");
        assert_eq!(args.path, "data/custom.csv");
        assert_eq!((args.expected_candles, args.spacing_ms), (100, 60_000));
        assert_eq!(
            args.sha256.as_deref(),
            Some("d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff")
        );
        assert!(args.strict && args.to_string().contains("expected_candles=100"));
    }
    #[test]
    fn equals_short_alias_positional_and_terminator_forms_parse() {
        let args = DatasetVerifyArgs::parse_slice(&[
            "data/other.csv",
            "--rows=42",
            "--spacing=300000",
            "--no-manifest",
        ])
        .expect("positional and alias forms parse");
        assert_eq!(
            (args.path.as_str(), args.expected_candles),
            ("data/other.csv", 42)
        );
        assert_eq!(args.manifest, None);
        let short = DatasetVerifyArgs::parse_slice(&["-pdata/x.csv", "-n=7", "-m", "M.md"])
            .expect("short forms parse");
        assert_eq!(
            (short.path.as_str(), short.expected_candles),
            ("data/x.csv", 7)
        );
        assert_eq!(short.manifest.as_deref(), Some("M.md"));
        let after = DatasetVerifyArgs::parse_slice(&["--", "-odd.csv"]).expect("terminator");
        assert_eq!(after.path, "-odd.csv");
    }
    #[test]
    fn unknown_missing_duplicate_conflicting_and_extra_args_error() {
        assert_eq!(
            DatasetVerifyArgs::parse_slice(&["--bogus"]).unwrap_err(),
            E::UnknownFlag("--bogus".to_owned())
        );
        assert_eq!(
            DatasetVerifyArgs::parse_slice(&["--path"]).unwrap_err(),
            E::MissingValue("--path".to_owned())
        );
        assert_eq!(
            DatasetVerifyArgs::parse_slice(&["-n", "5", "--rows", "6"]).unwrap_err(),
            E::DuplicateFlag("--rows".to_owned())
        );
        assert!(matches!(
            DatasetVerifyArgs::parse_slice(&["--manifest", "M.md", "--no-manifest"]),
            Err(E::ConflictingFlags(_))
        ));
        assert_eq!(
            DatasetVerifyArgs::parse_slice(&["a.csv", "b.csv"]).unwrap_err(),
            E::UnexpectedPositional("b.csv".to_owned())
        );
        let msg = E::UnknownFlag("--bogus".to_owned()).to_string();
        assert!(msg.contains("--bogus") && msg.contains("--help"));
    }
    #[test]
    fn numeric_path_and_sha256_validation() {
        assert_eq!(parse_bounded("1", "rows", 10).expect("min"), 1);
        assert_eq!(parse_bounded(" 010 ", "rows", 10).expect("zeros"), 10);
        for value in [0_u64, 11] {
            assert!(matches!(
                parse_bounded(&value.to_string(), "rows", 10),
                Err(E::OutOfRange { value: v, .. }) if v == value
            ));
        }
        for bad in ["", "-5", "+5", "5.5", "1,000", "many"] {
            assert!(
                matches!(parse_bounded(bad, "rows", 10), Err(E::InvalidNumber { .. })),
                "value {bad:?} must be rejected"
            );
        }
    }
    #[test]
    fn helpers_and_value_validation() {
        assert_eq!(canonical_flag("--rows"), Some("expected-candles"));
        assert_eq!(canonical_flag("--bogus"), None);
        let pair = ("--rows".to_owned(), Some("9".to_owned()));
        assert_eq!(split_flag_token("--rows=9".to_owned()), pair);
        let pair = ("-n".to_owned(), Some("9".to_owned()));
        assert_eq!(split_flag_token("-n9".to_owned()), pair);
        assert_eq!(validate_path(" data/x.csv ").expect("path"), "data/x.csv");
        for bad in ["", "-", "data/", "a\nb.csv"] {
            assert!(matches!(validate_path(bad), Err(E::InvalidPath(_))));
        }
        assert!(normalize_sha256(&"a".repeat(64)).is_ok());
        for bad in ["abc".to_owned(), "g".repeat(64), "a".repeat(63)] {
            let err = normalize_sha256(&bad).unwrap_err();
            assert!(matches!(err, E::InvalidSha256(_)));
        }
    }
}
