//! Argument parsing for the `fetch` command.
//!
//! This module is pure logic: it performs no network or file I/O, holds no
//! credentials, and knows nothing about any exchange endpoint. It only turns
//! command-line tokens into a validated [`FetchArgs`] value that a caller can
//! hand to a separate testnet data-fetching layer.
//!
//! Defaults follow the Step 3 owner gate: symbol `BTCUSDT`, interval `15m`.
//! The default limit is 500 candles and the maximum accepted limit is 1000,
//! matching the usual klines page-size ceiling; larger histories are expected
//! to be paged by the caller rather than requested in one fetch.
//!
//! Accepted forms:
//!
//! ```text
//! fetch
//! fetch BTCUSDT
//! fetch --symbol BTCUSDT --interval 15m --limit 500 --out candles.json
//! fetch --symbol=BTCUSDT --interval=15m --limit=500 --out=candles.json
//! fetch -s BTCUSDT -i 15m -l 500 -o candles.json
//! fetch -sBTCUSDT -i15m -l500 -ocandles.json
//! ```
//!
//! Aliases: `--timeframe` for `--interval`, `--count` / `-n` for `--limit`,
//! and `--output` for `--out`. A `--` terminator makes the next token a
//! positional symbol even if it would otherwise look like a flag. Duplicate
//! flags, unknown flags, missing values, and out-of-range values are errors
//! rather than being silently ignored.

use std::fmt;

/// Default trading symbol when `--symbol` is not supplied.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Default candle interval when `--interval` is not supplied.
pub const DEFAULT_INTERVAL: &str = "15m";

/// Default number of candles requested when `--limit` is not supplied.
pub const DEFAULT_LIMIT: u32 = 500;

/// Smallest accepted candle limit.
pub const MIN_LIMIT: u32 = 1;

/// Largest accepted candle limit for a single fetch.
pub const MAX_LIMIT: u32 = 1000;

/// Shortest accepted symbol length, in ASCII characters.
pub const MIN_SYMBOL_LEN: usize = 3;

/// Longest accepted symbol length, in ASCII characters.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Longest accepted output path length, in bytes.
pub const MAX_OUT_PATH_LEN: usize = 4096;

/// Candle intervals accepted by the fetch command, in exchange notation.
///
/// Note that `1m` (one minute) and `1M` (one month) are distinct and the
/// comparison is case-sensitive.
pub const SUPPORTED_INTERVALS: &[&str] = &[
    "1s", "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "6h", "8h", "12h", "1d", "3d", "1w",
    "1M",
];

/// Usage text for the `fetch` command.
pub const USAGE: &str = "\
Usage: fetch [--symbol BTCUSDT] [--interval 15m] [--limit 500] [--out PATH]

Fetch testnet klines for one symbol. All options are optional.

Options:
  -s, --symbol <SYMBOL>     Trading symbol (default: BTCUSDT)
  -i, --interval <INTERVAL> Candle interval (default: 15m)
                            One of: 1s 1m 3m 5m 15m 30m 1h 2h 4h 6h 8h 12h
                                    1d 3d 1w 1M
  -l, --limit <LIMIT>       Candles to fetch, 1..=1000 (default: 500)
  -o, --out <PATH>          Output file path (default: <symbol>-<interval>.json)
  -h, --help                Show this help text

A bare positional argument is treated as the symbol, e.g. `fetch BTCUSDT`.";

/// Validated arguments for the `fetch` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchArgs {
    /// Uppercase ASCII trading symbol, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Candle interval in exchange notation, e.g. `15m`.
    pub interval: String,
    /// Number of candles to fetch, within `MIN_LIMIT..=MAX_LIMIT`.
    pub limit: u32,
    /// Explicit output path, or `None` to use [`FetchArgs::effective_out_path`].
    pub out: Option<String>,
    /// Whether `--help` / `-h` was supplied.
    pub help: bool,
}

impl Default for FetchArgs {
    fn default() -> Self {
        Self {
            symbol: DEFAULT_SYMBOL.to_owned(),
            interval: DEFAULT_INTERVAL.to_owned(),
            limit: DEFAULT_LIMIT,
            out: None,
            help: false,
        }
    }
}

impl FetchArgs {
    /// Creates fetch arguments with the owner-gate defaults
    /// (`BTCUSDT`, `15m`, limit 500, derived output path).
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses fetch arguments from any iterator of string-like tokens.
    ///
    /// The tokens are the arguments after the `fetch` subcommand itself.
    /// Empty input yields the defaults. Malformed input yields a
    /// [`FetchArgsError`]; this function never panics.
    pub fn parse<I, S>(args: I) -> Result<Self, FetchArgsError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let tokens: Vec<String> = args
            .into_iter()
            .map(|arg| arg.as_ref().to_owned())
            .collect();
        let mut parsed = Self::default();
        let mut seen_symbol = false;
        let mut seen_interval = false;
        let mut seen_limit = false;
        let mut seen_out = false;
        let mut end_of_flags = false;
        let mut iter = tokens.into_iter().peekable();

        while let Some(token) = iter.next() {
            if !end_of_flags && token == "--" {
                end_of_flags = true;
                continue;
            }

            let is_flag = !end_of_flags && token.starts_with('-') && token.len() > 1;
            if !is_flag {
                if seen_symbol {
                    return Err(FetchArgsError::UnexpectedPositional(token));
                }
                parsed.symbol = normalize_symbol(&token)?;
                seen_symbol = true;
                continue;
            }

            let (flag, inline_value) = split_flag_token(token);
            let Some(canonical) = canonical_flag(&flag) else {
                return Err(FetchArgsError::UnknownFlag(flag));
            };

            if canonical == "help" {
                if inline_value.is_some() {
                    return Err(FetchArgsError::UnexpectedValue(flag));
                }
                parsed.help = true;
                continue;
            }

            let duplicate = match canonical {
                "symbol" => seen_symbol,
                "interval" => seen_interval,
                "limit" => seen_limit,
                "out" => seen_out,
                _ => false,
            };
            if duplicate {
                return Err(FetchArgsError::DuplicateFlag(flag));
            }

            let value = match inline_value {
                Some(value) => value,
                None => {
                    let has_value = matches!(
                        iter.peek(),
                        Some(next) if !(next.starts_with('-') && next.len() > 1)
                    );
                    if !has_value {
                        return Err(FetchArgsError::MissingValue(flag));
                    }
                    match iter.next() {
                        Some(value) => value,
                        None => return Err(FetchArgsError::MissingValue(flag)),
                    }
                }
            };

            match canonical {
                "symbol" => {
                    parsed.symbol = normalize_symbol(&value)?;
                    seen_symbol = true;
                }
                "interval" => {
                    parsed.interval = normalize_interval(&value)?;
                    seen_interval = true;
                }
                "limit" => {
                    parsed.limit = parse_limit(&value)?;
                    seen_limit = true;
                }
                "out" => {
                    parsed.out = Some(validate_out_path(&value)?);
                    seen_out = true;
                }
                _ => return Err(FetchArgsError::UnknownFlag(flag)),
            }
        }

        Ok(parsed)
    }

    /// Parses fetch arguments from a slice of string tokens.
    pub fn parse_slice(args: &[&str]) -> Result<Self, FetchArgsError> {
        Self::parse(args.iter().copied())
    }

    /// Parses fetch arguments from one whitespace-separated string.
    ///
    /// This is a convenience for tests and interactive prompts; output paths
    /// containing spaces cannot be expressed in this form, so real command
    /// lines should use [`FetchArgs::parse`].
    pub fn parse_str(input: &str) -> Result<Self, FetchArgsError> {
        Self::parse(input.split_whitespace())
    }

    /// Checks that every field holds a canonical, in-range value.
    ///
    /// Values produced by [`FetchArgs::parse`] always pass. This exists for
    /// callers that build or mutate a `FetchArgs` by hand: the symbol must
    /// already be uppercase, the interval must use exchange notation (not a
    /// word alias such as `15minutes`), the limit must be in range, and an
    /// explicit output path must be valid and unpadded.
    pub fn validate(&self) -> Result<(), FetchArgsError> {
        if normalize_symbol(&self.symbol)? != self.symbol {
            return Err(FetchArgsError::InvalidSymbol(self.symbol.clone()));
        }
        if normalize_interval(&self.interval)? != self.interval {
            return Err(FetchArgsError::InvalidInterval(self.interval.clone()));
        }
        if !(MIN_LIMIT..=MAX_LIMIT).contains(&self.limit) {
            return Err(FetchArgsError::LimitOutOfRange(u64::from(self.limit)));
        }
        if let Some(out) = &self.out {
            if validate_out_path(out)? != *out {
                return Err(FetchArgsError::InvalidOutPath(out.clone()));
            }
        }
        Ok(())
    }

    /// Returns the output path to write to: the explicit `--out` value when
    /// present, otherwise a derived `<symbol>-<interval>.json` file name with
    /// the symbol lowercased, e.g. `btcusdt-15m.json`.
    pub fn effective_out_path(&self) -> String {
        match &self.out {
            Some(out) => out.clone(),
            None => default_out_path(&self.symbol, &self.interval),
        }
    }

    /// Returns the candle length in seconds for the chosen interval, or
    /// `None` for the calendar-based `1M` interval.
    pub fn interval_seconds(&self) -> Option<u64> {
        interval_seconds(&self.interval)
    }

    /// Returns a one-line `key=value` summary of the effective arguments.
    pub fn summary(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for FetchArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let symbol = &self.symbol;
        let interval = &self.interval;
        let limit = self.limit;
        let out = self.effective_out_path();
        write!(
            f,
            "symbol={symbol} interval={interval} limit={limit} out={out}"
        )
    }
}

/// Errors produced while parsing or validating fetch arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchArgsError {
    /// A flag that the fetch command does not recognise.
    UnknownFlag(String),
    /// A flag that needs a value was given none.
    MissingValue(String),
    /// A flag that takes no value was given one, e.g. `--help=true`.
    UnexpectedValue(String),
    /// The same option was supplied more than once.
    DuplicateFlag(String),
    /// A positional argument appeared after the symbol was already set.
    UnexpectedPositional(String),
    /// The symbol is not 3-20 ASCII letters/digits with at least two letters.
    InvalidSymbol(String),
    /// The interval is not one of [`SUPPORTED_INTERVALS`] or a word alias.
    InvalidInterval(String),
    /// The limit is not a plain non-negative decimal integer.
    InvalidLimit(String),
    /// The limit parsed as a number but lies outside `MIN_LIMIT..=MAX_LIMIT`.
    LimitOutOfRange(u64),
    /// The output path is empty, a directory, `-`, or contains controls.
    InvalidOutPath(String),
}

impl fmt::Display for FetchArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFlag(flag) => {
                write!(f, "unknown flag: {flag}; run `fetch --help` for usage")
            }
            Self::MissingValue(flag) => write!(f, "missing value for {flag}"),
            Self::UnexpectedValue(flag) => write!(f, "flag {flag} does not take a value"),
            Self::DuplicateFlag(flag) => write!(f, "duplicate flag: {flag}"),
            Self::UnexpectedPositional(value) => {
                write!(f, "unexpected positional argument: {value}")
            }
            Self::InvalidSymbol(value) => write!(
                f,
                "invalid symbol '{value}'; expected {MIN_SYMBOL_LEN}-{MAX_SYMBOL_LEN} \
                 ASCII letters/digits, e.g. BTCUSDT"
            ),
            Self::InvalidInterval(value) => write!(
                f,
                "invalid interval '{value}'; supported intervals: {}",
                SUPPORTED_INTERVALS.join(", ")
            ),
            Self::InvalidLimit(value) => {
                write!(f, "invalid limit '{value}'; expected a whole number")
            }
            Self::LimitOutOfRange(value) => write!(
                f,
                "limit {value} is out of range; expected {MIN_LIMIT}..={MAX_LIMIT}"
            ),
            Self::InvalidOutPath(value) => write!(
                f,
                "invalid output path '{value}'; expected a non-empty file path"
            ),
        }
    }
}

impl std::error::Error for FetchArgsError {}

/// Returns the usage text for the `fetch` command.
pub fn usage() -> &'static str {
    USAGE
}

/// Maps a flag token (long or short form) to its canonical option name.
///
/// Returns `None` for unrecognised flags.
pub fn canonical_flag(flag: &str) -> Option<&'static str> {
    match flag {
        "--symbol" | "-s" => Some("symbol"),
        "--interval" | "--timeframe" | "-i" => Some("interval"),
        "--limit" | "--count" | "-l" | "-n" => Some("limit"),
        "--out" | "--output" | "-o" => Some("out"),
        "--help" | "-h" => Some("help"),
        _ => None,
    }
}

/// Splits a flag token into the flag name and any inline value.
///
/// Handles `--name=value`, `-nvalue`, and `-n=value`. A token with no inline
/// value is returned unchanged with `None`.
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
            .is_some_and(|byte| byte.is_ascii_alphabetic())
    {
        // The first two bytes are '-' plus an ASCII letter, so byte index 2
        // is always a char boundary here.
        let (name, value) = token.split_at(2);
        let value = value.strip_prefix('=').unwrap_or(value);
        (name.to_owned(), Some(value.to_owned()))
    } else {
        (token, None)
    }
}

/// Normalises a trading symbol to uppercase, rejecting anything that is not
/// 3-20 ASCII letters/digits containing at least two letters.
///
/// Surrounding whitespace is trimmed. Symbols that start with digits (such as
/// leveraged-token style names) are accepted as long as letters are present.
pub fn normalize_symbol(raw: &str) -> Result<String, FetchArgsError> {
    let trimmed = raw.trim();
    let letter_count = trimmed
        .bytes()
        .filter(|byte| byte.is_ascii_alphabetic())
        .count();
    let valid = (MIN_SYMBOL_LEN..=MAX_SYMBOL_LEN).contains(&trimmed.len())
        && trimmed.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && letter_count >= 2;
    if valid {
        Ok(trimmed.to_ascii_uppercase())
    } else {
        Err(FetchArgsError::InvalidSymbol(trimmed.to_owned()))
    }
}

/// Returns whether `interval` is a supported interval in exchange notation.
///
/// The comparison is exact and case-sensitive, so `1m` and `1M` differ and
/// word aliases such as `15minutes` return `false` here (see
/// [`normalize_interval`] for alias handling).
pub fn is_supported_interval(interval: &str) -> bool {
    SUPPORTED_INTERVALS.contains(&interval)
}

/// Normalises a candle interval to exchange notation.
///
/// Exact supported intervals pass through unchanged. Word aliases such as
/// `15minutes`, `1hour`, `3days`, `1week`, and `1month` are converted when
/// the result is a supported interval. Anything else is an error; in
/// particular `15M` is rejected because only `1M` is a monthly interval.
pub fn normalize_interval(raw: &str) -> Result<String, FetchArgsError> {
    let trimmed = raw.trim();
    if is_supported_interval(trimmed) {
        return Ok(trimmed.to_owned());
    }

    let lower = trimmed.to_ascii_lowercase();
    let digit_len = lower
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digit_len > 0 && digit_len < lower.len() {
        // Leading ASCII digits end on a char boundary, so this split is safe.
        let (number, unit) = lower.split_at(digit_len);
        let suffix = match unit {
            "sec" | "secs" | "second" | "seconds" => "s",
            "min" | "mins" | "minute" | "minutes" => "m",
            "hr" | "hrs" | "hour" | "hours" => "h",
            "day" | "days" => "d",
            "week" | "weeks" => "w",
            "month" | "months" => "M",
            _ => "",
        };
        if !suffix.is_empty() {
            let candidate = format!("{number}{suffix}");
            if is_supported_interval(&candidate) {
                return Ok(candidate);
            }
        }
    }

    Err(FetchArgsError::InvalidInterval(trimmed.to_owned()))
}

/// Returns the length of a supported interval in seconds.
///
/// Returns `None` for the calendar-based `1M` interval and for unsupported
/// interval strings.
pub fn interval_seconds(interval: &str) -> Option<u64> {
    match interval {
        "1s" => Some(1),
        "1m" => Some(60),
        "3m" => Some(3 * 60),
        "5m" => Some(5 * 60),
        "15m" => Some(15 * 60),
        "30m" => Some(30 * 60),
        "1h" => Some(60 * 60),
        "2h" => Some(2 * 60 * 60),
        "4h" => Some(4 * 60 * 60),
        "6h" => Some(6 * 60 * 60),
        "8h" => Some(8 * 60 * 60),
        "12h" => Some(12 * 60 * 60),
        "1d" => Some(24 * 60 * 60),
        "3d" => Some(3 * 24 * 60 * 60),
        "1w" => Some(7 * 24 * 60 * 60),
        _ => None,
    }
}

/// Parses a candle limit, requiring a plain decimal integer within
/// `MIN_LIMIT..=MAX_LIMIT`.
///
/// Signs, decimal points, thousands separators, and empty strings are
/// rejected. Leading zeros are accepted.
pub fn parse_limit(raw: &str) -> Result<u32, FetchArgsError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(FetchArgsError::InvalidLimit(trimmed.to_owned()));
    }
    let value: u64 = match trimmed.parse() {
        Ok(value) => value,
        Err(_) => return Err(FetchArgsError::InvalidLimit(trimmed.to_owned())),
    };
    if !(u64::from(MIN_LIMIT)..=u64::from(MAX_LIMIT)).contains(&value) {
        return Err(FetchArgsError::LimitOutOfRange(value));
    }
    match u32::try_from(value) {
        Ok(limit) => Ok(limit),
        Err(_) => Err(FetchArgsError::LimitOutOfRange(value)),
    }
}

/// Validates an output file path and returns it trimmed.
///
/// Empty paths, the `-` stdin/stdout convention, paths ending in a directory
/// separator, paths containing control characters, and absurdly long paths
/// are rejected. No filesystem access is performed and any file extension is
/// allowed.
pub fn validate_out_path(raw: &str) -> Result<String, FetchArgsError> {
    let trimmed = raw.trim();
    let valid = !trimmed.is_empty()
        && trimmed != "-"
        && trimmed.len() <= MAX_OUT_PATH_LEN
        && !trimmed.ends_with('/')
        && !trimmed.ends_with('\\')
        && !trimmed.chars().any(|ch| ch.is_control());
    if valid {
        Ok(trimmed.to_owned())
    } else {
        Err(FetchArgsError::InvalidOutPath(trimmed.to_owned()))
    }
}

/// Builds the default output file name for a symbol/interval pair, with the
/// symbol lowercased and the interval kept verbatim so `1m` and `1M` stay
/// distinct: `default_out_path("BTCUSDT", "15m")` is `btcusdt-15m.json`.
pub fn default_out_path(symbol: &str, interval: &str) -> String {
    let symbol = symbol.to_ascii_lowercase();
    format!("{symbol}-{interval}.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_args_use_owner_gate_defaults() {
        let args = FetchArgs::parse_slice(&[]).expect("empty args parse");
        assert_eq!(args.symbol, "BTCUSDT");
        assert_eq!(args.interval, "15m");
        assert_eq!(args.limit, DEFAULT_LIMIT);
        assert_eq!(args.out, None);
        assert!(!args.help);
        assert_eq!(args, FetchArgs::new());
        assert_eq!(args.effective_out_path(), "btcusdt-15m.json");
        assert_eq!(args.interval_seconds(), Some(900));
    }

    #[test]
    fn full_long_flags_parse() {
        let args = FetchArgs::parse_slice(&[
            "--symbol",
            "ETHUSDT",
            "--interval",
            "1h",
            "--limit",
            "250",
            "--out",
            "data/eth.json",
        ])
        .expect("long flags parse");
        assert_eq!(args.symbol, "ETHUSDT");
        assert_eq!(args.interval, "1h");
        assert_eq!(args.limit, 250);
        assert_eq!(args.out.as_deref(), Some("data/eth.json"));
        assert_eq!(args.effective_out_path(), "data/eth.json");
        assert_eq!(
            args.summary(),
            "symbol=ETHUSDT interval=1h limit=250 out=data/eth.json"
        );
    }

    #[test]
    fn equals_short_and_alias_forms_parse() {
        let args = FetchArgs::parse_slice(&[
            "--symbol=btcusdt",
            "--timeframe=30m",
            "--count=42",
            "--output=out.csv",
        ])
        .expect("equals and alias forms parse");
        assert_eq!(args.symbol, "BTCUSDT");
        assert_eq!(args.interval, "30m");
        assert_eq!(args.limit, 42);
        assert_eq!(args.out.as_deref(), Some("out.csv"));

        let short = FetchArgs::parse_slice(&["-sETHUSDT", "-i=5m", "-n", "10", "-o", "x.json"])
            .expect("short forms parse");
        assert_eq!(short.symbol, "ETHUSDT");
        assert_eq!(short.interval, "5m");
        assert_eq!(short.limit, 10);
        assert_eq!(short.out.as_deref(), Some("x.json"));
    }

    #[test]
    fn positional_symbol_and_terminator_parse() {
        let args = FetchArgs::parse_slice(&["solusdt", "--limit", "7"]).expect("positional");
        assert_eq!(args.symbol, "SOLUSDT");
        assert_eq!(args.limit, 7);
        assert_eq!(args.interval, "15m");

        let after_terminator = FetchArgs::parse_slice(&["--", "BTCUSDT"]).expect("terminator");
        assert_eq!(after_terminator.symbol, "BTCUSDT");

        let extra = FetchArgs::parse_slice(&["BTCUSDT", "ETHUSDT"]).unwrap_err();
        assert_eq!(
            extra,
            FetchArgsError::UnexpectedPositional("ETHUSDT".to_owned())
        );
    }

    #[test]
    fn help_flag_is_reported_not_an_error() {
        let args = FetchArgs::parse_slice(&["--help"]).expect("help parses");
        assert!(args.help);
        assert_eq!(args.symbol, DEFAULT_SYMBOL);
        assert!(usage().contains("--symbol"));
        assert!(usage().contains("15m"));

        let with_value = FetchArgs::parse_slice(&["--help=true"]).unwrap_err();
        assert_eq!(
            with_value,
            FetchArgsError::UnexpectedValue("--help".to_owned())
        );
    }

    #[test]
    fn unknown_missing_and_duplicate_flags_error() {
        assert_eq!(
            FetchArgs::parse_slice(&["--bogus", "1"]).unwrap_err(),
            FetchArgsError::UnknownFlag("--bogus".to_owned())
        );
        assert_eq!(
            FetchArgs::parse_slice(&["--symbol"]).unwrap_err(),
            FetchArgsError::MissingValue("--symbol".to_owned())
        );
        assert_eq!(
            FetchArgs::parse_slice(&["--symbol", "--limit", "5"]).unwrap_err(),
            FetchArgsError::MissingValue("--symbol".to_owned())
        );
        assert_eq!(
            FetchArgs::parse_slice(&["--limit", "5", "-l", "6"]).unwrap_err(),
            FetchArgsError::DuplicateFlag("-l".to_owned())
        );
        assert_eq!(
            FetchArgs::parse_slice(&["BTCUSDT", "--symbol", "ETHUSDT"]).unwrap_err(),
            FetchArgsError::DuplicateFlag("--symbol".to_owned())
        );
    }

    #[test]
    fn invalid_symbols_and_intervals_error() {
        for bad in ["", "BTC/USDT", "BTC USDT", "12345", "AB", "-"] {
            assert!(
                matches!(
                    FetchArgs::parse_slice(&["--symbol", bad]),
                    Err(FetchArgsError::InvalidSymbol(_)) | Err(FetchArgsError::MissingValue(_))
                ),
                "symbol {bad:?} must be rejected"
            );
        }
        assert_eq!(normalize_symbol(" btcusdt ").expect("trim"), "BTCUSDT");

        for bad in ["7m", "15M", "0m", "fortnight", ""] {
            assert!(
                matches!(
                    normalize_interval(bad),
                    Err(FetchArgsError::InvalidInterval(_))
                ),
                "interval {bad:?} must be rejected"
            );
        }
        assert_eq!(normalize_interval("15minutes").expect("alias"), "15m");
        assert_eq!(normalize_interval("1hour").expect("alias"), "1h");
        assert_eq!(normalize_interval("1month").expect("alias"), "1M");
        assert!(is_supported_interval("1M"));
        assert!(!is_supported_interval("15minutes"));
    }

    #[test]
    fn limit_bounds_are_enforced() {
        assert_eq!(parse_limit("1").expect("min"), MIN_LIMIT);
        assert_eq!(parse_limit("1000").expect("max"), MAX_LIMIT);
        assert_eq!(parse_limit(" 0500 ").expect("leading zeros"), 500);
        assert_eq!(
            parse_limit("0").unwrap_err(),
            FetchArgsError::LimitOutOfRange(0)
        );
        assert_eq!(
            parse_limit("1001").unwrap_err(),
            FetchArgsError::LimitOutOfRange(1001)
        );
        for bad in [
            "",
            "-5",
            "+5",
            "5.5",
            "1,000",
            "many",
            "99999999999999999999999",
        ] {
            assert!(
                matches!(parse_limit(bad), Err(FetchArgsError::InvalidLimit(_))),
                "limit {bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn out_path_validation_and_derivation() {
        assert_eq!(
            validate_out_path(" data/candles.ndjson ").expect("path"),
            "data/candles.ndjson"
        );
        for bad in ["", "   ", "-", "data/", "data\\", "a\nb.json"] {
            assert!(
                matches!(
                    validate_out_path(bad),
                    Err(FetchArgsError::InvalidOutPath(_))
                ),
                "path {bad:?} must be rejected"
            );
        }
        assert_eq!(default_out_path("BTCUSDT", "1M"), "btcusdt-1M.json");
        assert_eq!(default_out_path("BTCUSDT", "1m"), "btcusdt-1m.json");
    }

    #[test]
    fn interval_seconds_cover_supported_set() {
        assert_eq!(interval_seconds("1s"), Some(1));
        assert_eq!(interval_seconds("15m"), Some(900));
        assert_eq!(interval_seconds("1d"), Some(86_400));
        assert_eq!(interval_seconds("1w"), Some(604_800));
        assert_eq!(interval_seconds("1M"), None);
        assert_eq!(interval_seconds("7m"), None);
        for interval in SUPPORTED_INTERVALS {
            assert!(is_supported_interval(interval));
            assert_eq!(normalize_interval(interval).expect("round trip"), *interval);
        }
    }

    #[test]
    fn parse_str_and_validate_round_trip() {
        let args = FetchArgs::parse_str("--symbol BTCUSDT --interval 15m --limit 9")
            .expect("string form parses");
        assert_eq!(args.limit, 9);
        assert_eq!(args.validate(), Ok(()));

        let blank = FetchArgs::parse_str("   ").expect("blank string is defaults");
        assert_eq!(blank, FetchArgs::default());

        let mut manual = FetchArgs {
            symbol: "btcusdt".to_owned(),
            ..FetchArgs::default()
        };
        assert!(matches!(
            manual.validate(),
            Err(FetchArgsError::InvalidSymbol(_))
        ));
        manual.symbol = DEFAULT_SYMBOL.to_owned();
        manual.limit = 0;
        assert_eq!(
            manual.validate().unwrap_err(),
            FetchArgsError::LimitOutOfRange(0)
        );
    }

    #[test]
    fn error_messages_are_actionable() {
        let unknown = FetchArgsError::UnknownFlag("--bogus".to_owned()).to_string();
        assert!(unknown.contains("--bogus"));
        assert!(unknown.contains("--help"));
        let interval = FetchArgsError::InvalidInterval("7m".to_owned()).to_string();
        assert!(interval.contains("15m"));
        let limit = FetchArgsError::LimitOutOfRange(1001).to_string();
        assert!(limit.contains("1000"));
    }
}
