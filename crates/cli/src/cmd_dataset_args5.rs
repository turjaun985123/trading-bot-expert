//! Argument parsing for the Step 5 `dataset verify` command.
//!
//! Pure logic only: no I/O, credentials, or orders. Tokens after
//! `dataset verify` become validated [`DatasetVerifyArgs5`] for a
//! separate layer checking a recorded candle CSV (row count,
//! spacing, optional SHA-256). Defaults match the Step 5 recorded
//! dataset: BTCUSDT 15m, Binance public archive,
//! 2025-12-01..2026-11-30, 365 x 96 = 35,040 rows at 900,000 ms.
//! Verification proves only that a file matches expectations,
//! nothing about returns; no profitability is claimed here.
use std::fmt;
/// Step 5 recorded-dataset defaults and sanity bounds.
pub const DEFAULT_DATASET_PATH5: &str = "data/btcusdt_15m_12m_recorded.csv";
pub const DEFAULT_MANIFEST_PATH5: &str = "data/MANIFEST_12M.md";
pub const DEFAULT_EXPECT_CANDLES: u64 = 35_040;
pub const DEFAULT_SPACING_MS5: u64 = 900_000;
pub const MAX_CANDLES5: u64 = 10_000_000;
pub const MAX_SPACING_MS5: u64 = 7 * 24 * 60 * 60 * 1000;
pub const MAX_PATH_LEN5: usize = 4096;
pub const SHA256_HEX_LEN: usize = 64;
/// Help text for the Step 5 `dataset verify` command.
pub const USAGE5: &str = "\
Usage: dataset verify [--path PATH] [--manifest PATH|--no-manifest]
                      [--expect-candles N] [--expect-sha256 HEX]
                      [--spacing-ms MS] [--strict] [--help]
Verify the Step 5 recorded BTCUSDT 15m CSV (2025-12-01..2026-11-30):
row count, candle spacing, and optional SHA-256. Read-only; no orders.
  -p, --path <PATH>           Dataset CSV (default: data/btcusdt_15m_12m_recorded.csv)
  -m, --manifest <PATH>       Manifest file (default: data/MANIFEST_12M.md)
      --no-manifest           Skip the manifest check
  -n, --expect-candles <N>    Expected candle rows (default: 35040)
      --expect-sha256 <HEX>   Expected SHA-256 of the CSV (64 hex chars,
                              optional sha256: prefix, any case)
      --spacing-ms <MS>       Expected open-time spacing (default: 900000)
      --strict                Fail on warnings, not only on errors
  -h, --help                  Show this help text
A bare positional argument is the dataset path; --expected-candles
and --sha256 are accepted as aliases.";
/// Validated arguments for the Step 5 `dataset verify` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetVerifyArgs5 {
    pub path: String,
    pub manifest: Option<String>,
    pub expect_candles: u64,
    pub expect_sha256: Option<String>,
    pub spacing_ms: u64,
    pub strict: bool,
    pub help: bool,
}
impl Default for DatasetVerifyArgs5 {
    fn default() -> Self {
        Self {
            path: DEFAULT_DATASET_PATH5.to_owned(),
            manifest: Some(DEFAULT_MANIFEST_PATH5.to_owned()),
            expect_candles: DEFAULT_EXPECT_CANDLES,
            expect_sha256: None,
            spacing_ms: DEFAULT_SPACING_MS5,
            strict: false,
            help: false,
        }
    }
}
impl DatasetVerifyArgs5 {
    /// Parses tokens after `dataset verify`: empty input yields the
    /// Step 5 defaults, malformed input an error, never a panic.
    /// Each option once, as `--flag value`, `--flag=value`, or
    /// `-nvalue`; `--` ends flag parsing (next token is the path).
    pub fn parse<I: IntoIterator<Item = S>, S: AsRef<str>>(
        args: I,
    ) -> Result<Self, DatasetVerifyArgs5Error> {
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
                    return Err(DatasetVerifyArgs5Error::UnexpectedPositional(token));
                }
                parsed.path = validate_path5(&token)?;
                seen.push("path");
                continue;
            }
            let (flag, inline) = split_flag_token5(&token);
            let Some(name) = canonical_flag5(&flag) else {
                return Err(DatasetVerifyArgs5Error::UnknownFlag(flag));
            };
            if seen.contains(&name) {
                return Err(DatasetVerifyArgs5Error::DuplicateFlag(flag));
            }
            seen.push(name);
            if matches!(name, "help" | "strict" | "no-manifest") {
                if inline.is_some() {
                    return Err(DatasetVerifyArgs5Error::UnexpectedValue(flag));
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
                    None => return Err(DatasetVerifyArgs5Error::MissingValue(flag)),
                },
            };
            match name {
                "path" => parsed.path = validate_path5(&value)?,
                "manifest" => parsed.manifest = Some(validate_path5(&value)?),
                "expect-candles" => {
                    parsed.expect_candles = parse_bounded5(&value, name, MAX_CANDLES5)?;
                }
                "expect-sha256" => parsed.expect_sha256 = Some(normalize_sha2565(&value)?),
                "spacing-ms" => {
                    parsed.spacing_ms = parse_bounded5(&value, name, MAX_SPACING_MS5)?;
                }
                _ => return Err(DatasetVerifyArgs5Error::UnknownFlag(flag)),
            }
        }
        if seen.contains(&"manifest") && seen.contains(&"no-manifest") {
            let what = "--manifest with --no-manifest".to_owned();
            return Err(DatasetVerifyArgs5Error::ConflictingFlags(what));
        }
        Ok(parsed)
    }
    /// Parses arguments from a slice of string tokens.
    pub fn parse_slice(args: &[&str]) -> Result<Self, DatasetVerifyArgs5Error> {
        Self::parse(args.iter().copied())
    }
    /// Whether an observed candle row count meets the expectation.
    pub fn candles_match(&self, actual_candles: u64) -> bool {
        actual_candles == self.expect_candles
    }
    /// Whether an observed SHA-256 (any case, optional `sha256:`
    /// prefix) matches; unset expectation matches anything.
    pub fn sha256_matches(&self, actual_sha256: &str) -> bool {
        self.expect_sha256.as_ref().is_none_or(|expected| {
            normalize_sha2565(actual_sha256).is_ok_and(|actual| actual == *expected)
        })
    }
    /// Span from first to last candle open (ms); saturates.
    pub fn expected_span_ms(&self) -> u64 {
        self.expect_candles
            .saturating_sub(1)
            .saturating_mul(self.spacing_ms)
    }
    /// Canonical CLI flags, for logging and exact round-tripping
    /// through [`DatasetVerifyArgs5::parse`] (defaults spelled out).
    pub fn to_args(&self) -> Vec<String> {
        let mut args = vec!["--path".to_owned(), self.path.clone()];
        args.extend([
            "--expect-candles".to_owned(),
            self.expect_candles.to_string(),
        ]);
        args.extend(["--spacing-ms".to_owned(), self.spacing_ms.to_string()]);
        match &self.manifest {
            Some(manifest) => args.extend(["--manifest".to_owned(), manifest.clone()]),
            None => args.push("--no-manifest".to_owned()),
        }
        if let Some(sha256) = &self.expect_sha256 {
            args.extend(["--expect-sha256".to_owned(), sha256.clone()]);
        }
        if self.strict {
            args.push("--strict".to_owned());
        }
        if self.help {
            args.push("--help".to_owned());
        }
        args
    }
}
impl fmt::Display for DatasetVerifyArgs5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let manifest = self.manifest.as_deref().unwrap_or("none");
        let sha256 = self.expect_sha256.as_deref().unwrap_or("none");
        write!(f, "path={} manifest={manifest} ", self.path)?;
        write!(
            f,
            "expect_candles={} expect_sha256={sha256} ",
            self.expect_candles
        )?;
        write!(f, "spacing_ms={} strict={}", self.spacing_ms, self.strict)
    }
}
/// Errors from parsing Step 5 dataset verify arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatasetVerifyArgs5Error {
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
impl fmt::Display for DatasetVerifyArgs5Error {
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
            Self::InvalidSha256(v) => {
                write!(
                    f,
                    "invalid sha256 '{v}'; expected {SHA256_HEX_LEN} hex chars"
                )
            }
        }
    }
}
impl std::error::Error for DatasetVerifyArgs5Error {}
/// Maps a flag to its canonical option name, or `None` if unknown.
/// Step 4 spellings `--expected-candles`/`--sha256` are aliases.
pub fn canonical_flag5(flag: &str) -> Option<&'static str> {
    match flag {
        "--path" | "--dataset" | "--file" | "-p" => Some("path"),
        "--manifest" | "-m" => Some("manifest"),
        "--no-manifest" => Some("no-manifest"),
        "--expect-candles" | "--expected-candles" | "--rows" | "-n" => Some("expect-candles"),
        "--expect-sha256" | "--expected-sha256" | "--sha256" => Some("expect-sha256"),
        "--spacing-ms" | "--spacing" => Some("spacing-ms"),
        "--strict" => Some("strict"),
        "--help" | "-h" => Some("help"),
        _ => None,
    }
}
/// Splits `--name=value`, `-nvalue`, and `-n=value` into flag and value.
pub fn split_flag_token5(token: &str) -> (String, Option<String>) {
    if let Some(rest) = token.strip_prefix("--") {
        return match rest.split_once('=') {
            Some((name, value)) => (format!("--{name}"), Some(value.to_owned())),
            None => (token.to_owned(), None),
        };
    }
    if token.len() > 2 && token.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) {
        // '-' plus an ASCII letter means byte index 2 is a char boundary.
        let (name, value) = token.split_at(2);
        let value = value.strip_prefix('=').unwrap_or(value);
        return (name.to_owned(), Some(value.to_owned()));
    }
    (token.to_owned(), None)
}
/// Validates a file path and returns it trimmed; no filesystem access.
pub fn validate_path5(raw: &str) -> Result<String, DatasetVerifyArgs5Error> {
    let trimmed = raw.trim();
    let valid = !trimmed.is_empty()
        && trimmed != "-"
        && trimmed.len() <= MAX_PATH_LEN5
        && !trimmed.ends_with('/')
        && !trimmed.ends_with('\\')
        && !trimmed.chars().any(char::is_control);
    valid
        .then(|| trimmed.to_owned())
        .ok_or_else(|| DatasetVerifyArgs5Error::InvalidPath(trimmed.to_owned()))
}
/// Parses a plain decimal integer within `1..=max` for `name`.
/// Underscores allowed (`35_040`); signs/fractions/commas are not.
pub fn parse_bounded5(
    raw: &str,
    name: &'static str,
    max: u64,
) -> Result<u64, DatasetVerifyArgs5Error> {
    let trimmed = raw.trim();
    let invalid = || DatasetVerifyArgs5Error::InvalidNumber {
        name,
        value: trimmed.to_owned(),
    };
    let digits: String = trimmed.chars().filter(|ch| *ch != '_').collect();
    let separators_ok =
        !trimmed.starts_with('_') && !trimmed.ends_with('_') && !trimmed.contains("__");
    if !separators_ok || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let value: u64 = digits.parse().map_err(|_| invalid())?;
    (1..=max)
        .contains(&value)
        .then_some(value)
        .ok_or(DatasetVerifyArgs5Error::OutOfRange { name, value, max })
}
/// Normalises a SHA-256 to lowercase hex ([`SHA256_HEX_LEN`] chars),
/// stripping an optional `sha256:` prefix of any case.
pub fn normalize_sha2565(raw: &str) -> Result<String, DatasetVerifyArgs5Error> {
    let trimmed = raw.trim();
    let hex = match trimmed.split_once(':') {
        Some((prefix, rest)) if prefix.eq_ignore_ascii_case("sha256") => rest,
        _ => trimmed,
    };
    (hex.len() == SHA256_HEX_LEN && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
        .ok_or_else(|| DatasetVerifyArgs5Error::InvalidSha256(trimmed.to_owned()))
}
#[cfg(test)]
mod tests {
    use super::*;
    use DatasetVerifyArgs5Error as E;
    #[test]
    fn empty_args_use_step5_recorded_dataset_defaults() {
        let args = DatasetVerifyArgs5::parse_slice(&[]).expect("empty args parse");
        assert_eq!(args, DatasetVerifyArgs5::default());
        assert_eq!(args.path, "data/btcusdt_15m_12m_recorded.csv");
        assert_eq!(args.manifest.as_deref(), Some("data/MANIFEST_12M.md"));
        assert_eq!((args.expect_candles, args.spacing_ms), (365 * 96, 900_000));
        assert_eq!(args.expect_sha256, None);
        assert!(!args.strict && !args.help);
        // First open 2025-12-01T00:00Z to last open 2026-11-30T23:45Z.
        assert_eq!(args.expected_span_ms(), 35_039 * 900_000);
        let help = DatasetVerifyArgs5::parse_slice(&["--help"]).expect("help parses");
        assert!(help.help && USAGE5.contains("--expect-candles"));
        assert!(USAGE5.contains("--expect-sha256"));
    }
    #[test]
    fn full_long_flags_parse_and_normalise_sha256() {
        let digest = "SHA256:D0DD4A9C2D6AEA780F46FA0901F757AEB9678FAA7C20485BA0C973D5C339A6FF";
        let args = DatasetVerifyArgs5::parse_slice(&[
            "--path",
            "data/custom.csv",
            "--manifest=data/custom.md",
            "--expect-candles",
            "35_040",
            "--expect-sha256",
            digest,
            "--spacing-ms=900000",
            "--strict",
        ])
        .expect("long flags parse");
        assert_eq!(args.path, "data/custom.csv");
        assert_eq!(args.expect_candles, 35_040);
        let lower = "d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff";
        assert_eq!(args.expect_sha256.as_deref(), Some(lower));
        assert!(args.strict && args.to_string().contains("expect_candles=35040"));
        assert!(args.candles_match(35_040) && !args.candles_match(8_736));
    }
    #[test]
    fn equals_short_alias_positional_and_terminator_forms_parse() {
        let args = DatasetVerifyArgs5::parse_slice(&[
            "data/other.csv",
            "--expected-candles=8736",
            "--sha256",
            &"a".repeat(64),
            "--no-manifest",
        ])
        .expect("positional and Step 4 alias forms parse");
        assert_eq!(
            (args.path.as_str(), args.expect_candles),
            ("data/other.csv", 8_736)
        );
        assert_eq!(args.manifest, None);
        let short = DatasetVerifyArgs5::parse_slice(&["-pdata/x.csv", "-n=7", "-m", "M.md"])
            .expect("short forms parse");
        assert_eq!(
            (short.path.as_str(), short.expect_candles),
            ("data/x.csv", 7)
        );
        assert_eq!(short.manifest.as_deref(), Some("M.md"));
        let after = DatasetVerifyArgs5::parse_slice(&["--", "-odd.csv"]).expect("terminator");
        assert_eq!(after.path, "-odd.csv");
    }
    #[test]
    fn unknown_missing_duplicate_conflicting_and_extra_args_error() {
        let err = |a: &[&str]| DatasetVerifyArgs5::parse_slice(a).unwrap_err();
        assert_eq!(err(&["--bogus"]), E::UnknownFlag("--bogus".to_owned()));
        assert_eq!(
            err(&["--expect-candles"]),
            E::MissingValue("--expect-candles".to_owned())
        );
        assert_eq!(
            err(&["--expect-sha256", "--strict"]),
            E::MissingValue("--expect-sha256".to_owned())
        );
        // An alias of an already-given option is still a duplicate.
        assert_eq!(
            err(&["-n", "5", "--expect-candles", "6"]),
            E::DuplicateFlag("--expect-candles".to_owned())
        );
        assert!(matches!(
            err(&["--manifest", "M.md", "--no-manifest"]),
            E::ConflictingFlags(_)
        ));
        assert_eq!(
            err(&["a.csv", "b.csv"]),
            E::UnexpectedPositional("b.csv".to_owned())
        );
        assert_eq!(
            err(&["--strict=true"]),
            E::UnexpectedValue("--strict".to_owned())
        );
        assert!(err(&["--bogus"]).to_string().contains("--help"));
    }
    #[test]
    fn numeric_validation_bounds_and_formats() {
        assert_eq!(parse_bounded5("1", "expect-candles", 10).expect("min"), 1);
        let parsed = parse_bounded5(" 35_040 ", "expect-candles", MAX_CANDLES5);
        assert_eq!(parsed.expect("separators"), 35_040);
        for value in [0_u64, 11] {
            assert!(matches!(
                parse_bounded5(&value.to_string(), "expect-candles", 10),
                Err(E::OutOfRange { value: got, max: 10, .. }) if got == value
            ));
        }
        for bad in [
            "", "-5", "+5", "5.5", "1,000", "many", "_5", "5_", "5__0", "1e4",
        ] {
            let got = parse_bounded5(bad, "expect-candles", 10);
            assert!(matches!(got, Err(E::InvalidNumber { .. })), "value {bad:?}");
        }
        assert!(DatasetVerifyArgs5::parse_slice(&["--expect-candles", "0"]).is_err());
        assert!(DatasetVerifyArgs5::parse_slice(&["--spacing-ms", "999999999"]).is_err());
    }
    #[test]
    fn sha256_validation_and_matching() {
        let lower = "b".repeat(64);
        assert_eq!(normalize_sha2565(&lower).expect("lower"), lower);
        let prefixed = format!("sha256:{}", "B".repeat(64));
        assert_eq!(normalize_sha2565(&prefixed).expect("prefixed"), lower);
        for bad in [
            "abc".to_owned(),
            "g".repeat(64),
            "a".repeat(63),
            "a".repeat(65),
        ] {
            assert!(
                matches!(normalize_sha2565(&bad), Err(E::InvalidSha256(_))),
                "{bad:?}"
            );
        }
        assert!(normalize_sha2565(&format!("md5:{}", "a".repeat(64))).is_err());
        assert!(DatasetVerifyArgs5::default().sha256_matches("anything"));
        let set =
            DatasetVerifyArgs5::parse_slice(&["--expect-sha256", &lower]).expect("digest parses");
        assert!(set.sha256_matches(&"B".repeat(64)));
        assert!(!set.sha256_matches(&"c".repeat(64)));
        assert!(!set.sha256_matches("not-a-digest"));
    }
    #[test]
    fn helpers_path_validation_and_round_trip() {
        assert_eq!(canonical_flag5("--expect-candles"), Some("expect-candles"));
        assert_eq!(
            canonical_flag5("--expected-candles"),
            Some("expect-candles")
        );
        assert_eq!(canonical_flag5("--expect-sha256"), Some("expect-sha256"));
        assert_eq!(canonical_flag5("--bogus"), None);
        let pair = ("--expect-candles".to_owned(), Some("9".to_owned()));
        assert_eq!(split_flag_token5("--expect-candles=9"), pair);
        assert_eq!(
            split_flag_token5("-n9"),
            ("-n".to_owned(), Some("9".to_owned()))
        );
        assert_eq!(split_flag_token5("--strict"), ("--strict".to_owned(), None));
        assert_eq!(validate_path5(" data/x.csv ").expect("path"), "data/x.csv");
        for bad in ["", "-", "data/", "a\nb.csv"] {
            assert!(matches!(validate_path5(bad), Err(E::InvalidPath(_))));
        }
        let original = DatasetVerifyArgs5::parse_slice(&[
            "--path=data/x.csv",
            "--no-manifest",
            "--expect-candles=123",
            "--expect-sha256",
            &"d".repeat(64),
            "--strict",
        ])
        .expect("original parses");
        let round = DatasetVerifyArgs5::parse(original.to_args()).expect("round trip parses");
        assert_eq!(round, original);
        let defaults = DatasetVerifyArgs5::default();
        let again = DatasetVerifyArgs5::parse(defaults.to_args()).expect("defaults round trip");
        assert_eq!(again, defaults);
    }
}
