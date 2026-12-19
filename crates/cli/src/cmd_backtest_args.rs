//! Argument parsing for the `backtest-summary` command.
//!
//! The command replays the BTCUSDT 15m MA-crossover strategy over a local,
//! synthetic testnet-shaped fixture and reports the effect of trading fees
//! and slippage on a starting equity balance. This module only parses and
//! validates the command-line options; it performs no file or network I/O,
//! places no orders, and makes no profit or accuracy claim.
//!
//! Supported options (each may use `--flag value` or `--flag=value`):
//!
//! - `--fixture PATH` — local fixture file to replay.
//! - `--fee-bps N` — trading fee in basis points, charged on each side.
//! - `--slippage-bps N` — adverse fill slippage in basis points, each side.
//! - `--equity N` — starting equity balance, must be positive.
//!
//! Parsing is strict: unknown flags, duplicates, missing values, stray
//! positional arguments, non-finite numbers, and out-of-range values are
//! all rejected with a descriptive [`BacktestArgsError`].

use std::fmt;

/// Default local fixture replayed when `--fixture` is not given.
///
/// The fixture is synthetic data shaped like Binance Spot testnet klines;
/// it is not live market data.
pub const DEFAULT_FIXTURE: &str = "parity/btcusdt_15m_fixture.json";

/// Default trading fee in basis points (10 bps = 0.10%), charged per side.
pub const DEFAULT_FEE_BPS: f64 = 10.0;

/// Default slippage in basis points (5 bps = 0.05%), applied per side.
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;

/// Default starting equity balance for the summary.
pub const DEFAULT_START_EQUITY: f64 = 10_000.0;

/// Largest accepted fee, in basis points (1,000 bps = 10%).
pub const MAX_FEE_BPS: f64 = 1_000.0;

/// Largest accepted slippage, in basis points (1,000 bps = 10%).
pub const MAX_SLIPPAGE_BPS: f64 = 1_000.0;

/// Largest accepted starting equity balance.
pub const MAX_START_EQUITY: f64 = 1_000_000_000_000.0;

/// One basis point as a fraction denominator: 10,000 bps = 100%.
pub const BPS_DENOMINATOR: f64 = 10_000.0;

/// Usage line for the `backtest-summary` command.
pub const USAGE: &str = "usage: trading-bot backtest-summary [--fixture PATH] \
    [--fee-bps N] [--slippage-bps N] [--equity N]";

/// Validated options for the `backtest-summary` command.
#[derive(Debug, Clone, PartialEq)]
pub struct BacktestArgs {
    /// Local fixture file to replay.
    pub fixture: String,
    /// Trading fee in basis points, charged on entry and exit.
    pub fee_bps: f64,
    /// Adverse slippage in basis points, applied on entry and exit.
    pub slippage_bps: f64,
    /// Starting equity balance; always positive after validation.
    pub start_equity: f64,
}

impl Default for BacktestArgs {
    fn default() -> Self {
        Self {
            fixture: DEFAULT_FIXTURE.to_string(),
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
            start_equity: DEFAULT_START_EQUITY,
        }
    }
}

impl BacktestArgs {
    /// Builds validated arguments from raw field values.
    ///
    /// Applies the same checks as command-line parsing, so programmatically
    /// constructed arguments cannot smuggle in a remote fixture, a negative
    /// fee, or a non-positive equity balance.
    pub fn new(
        fixture: &str,
        fee_bps: f64,
        slippage_bps: f64,
        start_equity: f64,
    ) -> Result<Self, BacktestArgsError> {
        Ok(Self {
            fixture: validate_fixture_path(fixture)?,
            fee_bps: validate_bps("--fee-bps", fee_bps, MAX_FEE_BPS)?,
            slippage_bps: validate_bps("--slippage-bps", slippage_bps, MAX_SLIPPAGE_BPS)?,
            start_equity: validate_equity(start_equity)?,
        })
    }

    /// Re-checks every field, returning the first problem found.
    ///
    /// Useful after a caller mutates the public fields directly.
    pub fn validate(&self) -> Result<(), BacktestArgsError> {
        validate_fixture_path(&self.fixture)?;
        validate_bps("--fee-bps", self.fee_bps, MAX_FEE_BPS)?;
        validate_bps("--slippage-bps", self.slippage_bps, MAX_SLIPPAGE_BPS)?;
        validate_equity(self.start_equity)?;
        Ok(())
    }

    /// Trading fee as a fraction of notional (10 bps becomes 0.001).
    pub fn fee_rate(&self) -> f64 {
        self.fee_bps / BPS_DENOMINATOR
    }

    /// Slippage as a fraction of price (5 bps becomes 0.0005).
    pub fn slippage_rate(&self) -> f64 {
        self.slippage_bps / BPS_DENOMINATOR
    }

    /// Combined one-side cost in basis points: fee plus slippage.
    pub fn one_side_cost_bps(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }

    /// Combined round-trip cost in basis points: both sides charged.
    pub fn round_trip_cost_bps(&self) -> f64 {
        self.one_side_cost_bps() * 2.0
    }

    /// Renders the arguments back into canonical `--flag value` form.
    ///
    /// The result round-trips through [`parse_backtest_args`].
    pub fn to_argv(&self) -> Vec<String> {
        let fixture = &self.fixture;
        let fee = self.fee_bps;
        let slippage = self.slippage_bps;
        let equity = self.start_equity;
        vec![
            "--fixture".to_string(),
            fixture.clone(),
            "--fee-bps".to_string(),
            format!("{fee}"),
            "--slippage-bps".to_string(),
            format!("{slippage}"),
            "--equity".to_string(),
            format!("{equity}"),
        ]
    }

    /// One-line `key=value` summary of the effective options.
    pub fn summary_line(&self) -> String {
        let fixture = &self.fixture;
        let fee = self.fee_bps;
        let slippage = self.slippage_bps;
        let equity = self.start_equity;
        format!("fixture={fixture} fee_bps={fee} slippage_bps={slippage} start_equity={equity:.2}")
    }
}

/// Why backtest-summary argument parsing or validation failed.
#[derive(Debug, Clone, PartialEq)]
pub enum BacktestArgsError {
    /// `-h` or `--help` was supplied; the caller should print [`USAGE`].
    HelpRequested,
    /// A flag this command does not recognize.
    UnknownFlag(String),
    /// A recognized flag appeared more than once (aliases count together).
    DuplicateFlag(String),
    /// A recognized flag had no value after it.
    MissingValue {
        /// Canonical flag that is missing its value.
        flag: String,
    },
    /// A bare argument where only `--flag value` options are allowed.
    UnexpectedPositional(String),
    /// A numeric option could not be parsed or fell outside its range.
    InvalidNumber {
        /// Canonical flag the value belongs to.
        flag: String,
        /// Raw value as supplied, or the offending number rendered.
        value: String,
        /// Human-readable explanation of what is wrong.
        reason: String,
    },
    /// The fixture path was empty or only whitespace.
    EmptyFixture,
    /// The fixture path contained control characters.
    InvalidFixture {
        /// Raw fixture value as supplied.
        value: String,
        /// Human-readable explanation of what is wrong.
        reason: String,
    },
    /// The fixture looked like a remote URL; only local files are replayed.
    RemoteFixtureNotAllowed(String),
}

impl fmt::Display for BacktestArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HelpRequested => write!(f, "{USAGE}"),
            Self::UnknownFlag(flag) => write!(f, "unknown flag: {flag}"),
            Self::DuplicateFlag(flag) => write!(f, "flag given more than once: {flag}"),
            Self::MissingValue { flag } => write!(f, "missing value for {flag}"),
            Self::UnexpectedPositional(arg) => write!(f, "unexpected positional argument: {arg}"),
            Self::InvalidNumber {
                flag,
                value,
                reason,
            } => write!(f, "invalid value for {flag}: {value:?} ({reason})"),
            Self::EmptyFixture => write!(f, "fixture path must not be empty"),
            Self::InvalidFixture { value, reason } => {
                write!(f, "invalid fixture path: {value:?} ({reason})")
            }
            Self::RemoteFixtureNotAllowed(value) => {
                write!(f, "fixture must be a local file, not a remote URL: {value}")
            }
        }
    }
}

impl std::error::Error for BacktestArgsError {}

/// Returns the usage line for the `backtest-summary` command.
pub fn usage() -> &'static str {
    USAGE
}

/// Canonical flag names accepted by the `backtest-summary` command.
pub fn supported_flags() -> [&'static str; 4] {
    ["--fixture", "--fee-bps", "--slippage-bps", "--equity"]
}

/// Maps a flag (including aliases) to its canonical name, if recognized.
pub fn canonical_flag(flag: &str) -> Option<&'static str> {
    match flag {
        "--fixture" => Some("--fixture"),
        "--fee-bps" | "--fee" => Some("--fee-bps"),
        "--slippage-bps" | "--slippage" => Some("--slippage-bps"),
        "--equity" | "--start-equity" | "--initial-equity" => Some("--equity"),
        _ => None,
    }
}

/// Reports whether a token asks for help (`-h` or `--help`).
pub fn is_help_flag(token: &str) -> bool {
    token == "-h" || token == "--help"
}

/// Validates a fixture path and returns it trimmed.
///
/// Only local paths are accepted: empty values, control characters, and
/// anything that looks like a URL (`scheme://...`) are rejected so the
/// summary can never silently fetch live data.
pub fn validate_fixture_path(path: &str) -> Result<String, BacktestArgsError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(BacktestArgsError::EmptyFixture);
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(BacktestArgsError::InvalidFixture {
            value: path.to_string(),
            reason: "path contains control characters".to_string(),
        });
    }
    if trimmed.contains("://") {
        return Err(BacktestArgsError::RemoteFixtureNotAllowed(
            trimmed.to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Parses a finite number for `flag`, rejecting NaN and infinities.
///
/// Rust's float parser accepts `inf` and `NaN`; those are never sensible
/// fees or balances, so they are rejected here along with empty input.
pub fn parse_finite_number(flag: &str, raw: &str) -> Result<f64, BacktestArgsError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BacktestArgsError::InvalidNumber {
            flag: flag.to_string(),
            value: raw.to_string(),
            reason: "value is empty".to_string(),
        });
    }
    let parsed: f64 = match trimmed.parse() {
        Ok(value) => value,
        Err(_) => {
            return Err(BacktestArgsError::InvalidNumber {
                flag: flag.to_string(),
                value: raw.to_string(),
                reason: "not a number".to_string(),
            });
        }
    };
    if !parsed.is_finite() {
        return Err(BacktestArgsError::InvalidNumber {
            flag: flag.to_string(),
            value: raw.to_string(),
            reason: "number must be finite".to_string(),
        });
    }
    Ok(parsed)
}

/// Checks a basis-points value lies within `0..=max_bps` and is finite.
pub fn validate_bps(flag: &str, value: f64, max_bps: f64) -> Result<f64, BacktestArgsError> {
    if !value.is_finite() {
        return Err(BacktestArgsError::InvalidNumber {
            flag: flag.to_string(),
            value: format!("{value}"),
            reason: "number must be finite".to_string(),
        });
    }
    if value < 0.0 {
        return Err(BacktestArgsError::InvalidNumber {
            flag: flag.to_string(),
            value: format!("{value}"),
            reason: "basis points must not be negative".to_string(),
        });
    }
    if value > max_bps {
        return Err(BacktestArgsError::InvalidNumber {
            flag: flag.to_string(),
            value: format!("{value}"),
            reason: format!("basis points must be at most {max_bps}"),
        });
    }
    Ok(value)
}

/// Checks a starting equity balance is positive, finite, and in range.
pub fn validate_equity(value: f64) -> Result<f64, BacktestArgsError> {
    if !value.is_finite() {
        return Err(BacktestArgsError::InvalidNumber {
            flag: "--equity".to_string(),
            value: format!("{value}"),
            reason: "number must be finite".to_string(),
        });
    }
    if value <= 0.0 {
        return Err(BacktestArgsError::InvalidNumber {
            flag: "--equity".to_string(),
            value: format!("{value}"),
            reason: "starting equity must be greater than zero".to_string(),
        });
    }
    if value > MAX_START_EQUITY {
        return Err(BacktestArgsError::InvalidNumber {
            flag: "--equity".to_string(),
            value: format!("{value}"),
            reason: format!("starting equity must be at most {MAX_START_EQUITY}"),
        });
    }
    Ok(value)
}

/// Parses and validates a basis-points option value in one step.
pub fn parse_bps_value(flag: &str, raw: &str, max_bps: f64) -> Result<f64, BacktestArgsError> {
    let value = parse_finite_number(flag, raw)?;
    validate_bps(flag, value, max_bps)
}

/// Parses and validates the `--equity` option value in one step.
pub fn parse_equity_value(raw: &str) -> Result<f64, BacktestArgsError> {
    let value = parse_finite_number("--equity", raw)?;
    validate_equity(value)
}

/// Parses `backtest-summary` arguments into validated [`BacktestArgs`].
///
/// Accepts any iterator of string-like tokens (for example `&[String]`,
/// `Vec<String>`, or `&[&str]`), excluding the subcommand name itself.
/// Unspecified options fall back to the `DEFAULT_*` constants. A trailing
/// `--` with nothing after it is tolerated; anything after it is treated
/// as an unexpected positional argument.
pub fn parse_backtest_args<I, S>(args: I) -> Result<BacktestArgs, BacktestArgsError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let tokens: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_string())
        .collect();
    let mut parsed = BacktestArgs::default();
    let mut seen: Vec<&'static str> = Vec::new();
    let mut iter = tokens.iter();
    while let Some(token) = iter.next() {
        if token == "--" {
            if let Some(extra) = iter.next() {
                return Err(BacktestArgsError::UnexpectedPositional(extra.clone()));
            }
            break;
        }
        if is_help_flag(token) {
            return Err(BacktestArgsError::HelpRequested);
        }
        let (flag, inline_value) = match token.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (token.clone(), None),
        };
        let canonical = match canonical_flag(&flag) {
            Some(name) => name,
            None => {
                if flag.starts_with('-') {
                    return Err(BacktestArgsError::UnknownFlag(flag));
                }
                return Err(BacktestArgsError::UnexpectedPositional(flag));
            }
        };
        if seen.contains(&canonical) {
            return Err(BacktestArgsError::DuplicateFlag(canonical.to_string()));
        }
        seen.push(canonical);
        let value = match inline_value {
            Some(value) if !value.is_empty() => value,
            Some(_) => {
                return Err(BacktestArgsError::MissingValue {
                    flag: canonical.to_string(),
                });
            }
            None => match iter.next() {
                Some(value) if !value.starts_with("--") => value.clone(),
                _ => {
                    return Err(BacktestArgsError::MissingValue {
                        flag: canonical.to_string(),
                    });
                }
            },
        };
        match canonical {
            "--fixture" => parsed.fixture = validate_fixture_path(&value)?,
            "--fee-bps" => parsed.fee_bps = parse_bps_value(canonical, &value, MAX_FEE_BPS)?,
            "--slippage-bps" => {
                parsed.slippage_bps = parse_bps_value(canonical, &value, MAX_SLIPPAGE_BPS)?;
            }
            "--equity" => parsed.start_equity = parse_equity_value(&value)?,
            _ => return Err(BacktestArgsError::UnknownFlag(flag)),
        }
    }
    parsed.validate()?;
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn empty_args_use_defaults() {
        let parsed = parse_backtest_args(Vec::<String>::new()).expect("defaults parse");
        assert_eq!(parsed.fixture, DEFAULT_FIXTURE);
        assert_close(parsed.fee_bps, DEFAULT_FEE_BPS);
        assert_close(parsed.slippage_bps, DEFAULT_SLIPPAGE_BPS);
        assert_close(parsed.start_equity, DEFAULT_START_EQUITY);
        assert_eq!(parsed, BacktestArgs::default());
    }

    #[test]
    fn parses_space_and_equals_forms() {
        let parsed = parse_backtest_args([
            "--fixture",
            "data/btc.json",
            "--fee-bps=7.5",
            "--slippage-bps",
            "2.25",
            "--equity=2500.5",
        ])
        .expect("full args parse");
        assert_eq!(parsed.fixture, "data/btc.json");
        assert_close(parsed.fee_bps, 7.5);
        assert_close(parsed.slippage_bps, 2.25);
        assert_close(parsed.start_equity, 2500.5);
    }

    #[test]
    fn aliases_map_to_canonical_flags() {
        let parsed = parse_backtest_args(["--fee", "3", "--slippage", "1", "--start-equity", "42"])
            .expect("aliases parse");
        assert_close(parsed.fee_bps, 3.0);
        assert_close(parsed.slippage_bps, 1.0);
        assert_close(parsed.start_equity, 42.0);
        assert_eq!(canonical_flag("--initial-equity"), Some("--equity"));
        assert_eq!(canonical_flag("--nope"), None);
        assert_eq!(supported_flags().len(), 4);
    }

    #[test]
    fn help_is_reported_not_parsed() {
        assert_eq!(
            parse_backtest_args(["--help"]),
            Err(BacktestArgsError::HelpRequested)
        );
        assert_eq!(
            parse_backtest_args(["-h"]),
            Err(BacktestArgsError::HelpRequested)
        );
        assert!(is_help_flag("--help"));
        assert!(!is_help_flag("--fee-bps"));
        assert!(usage().contains("backtest-summary"));
    }

    #[test]
    fn unknown_duplicate_and_positional_are_rejected() {
        assert_eq!(
            parse_backtest_args(["--bogus", "1"]),
            Err(BacktestArgsError::UnknownFlag("--bogus".to_string()))
        );
        assert_eq!(
            parse_backtest_args(["--fee-bps", "1", "--fee", "2"]),
            Err(BacktestArgsError::DuplicateFlag("--fee-bps".to_string()))
        );
        assert_eq!(
            parse_backtest_args(["btcusdt"]),
            Err(BacktestArgsError::UnexpectedPositional(
                "btcusdt".to_string()
            ))
        );
        assert_eq!(
            parse_backtest_args(["--", "extra"]),
            Err(BacktestArgsError::UnexpectedPositional("extra".to_string()))
        );
        assert!(parse_backtest_args(["--"]).is_ok());
    }

    #[test]
    fn missing_values_are_rejected() {
        assert_eq!(
            parse_backtest_args(["--fixture"]),
            Err(BacktestArgsError::MissingValue {
                flag: "--fixture".to_string(),
            })
        );
        assert_eq!(
            parse_backtest_args(["--fee-bps="]),
            Err(BacktestArgsError::MissingValue {
                flag: "--fee-bps".to_string(),
            })
        );
        assert_eq!(
            parse_backtest_args(["--fee-bps", "--equity", "100"]),
            Err(BacktestArgsError::MissingValue {
                flag: "--fee-bps".to_string(),
            })
        );
    }

    #[test]
    fn invalid_numbers_are_rejected() {
        for raw in ["abc", "", "NaN", "inf", "-inf", "1,000"] {
            assert!(
                parse_finite_number("--fee-bps", raw).is_err(),
                "value {raw:?} should be rejected"
            );
        }
        assert!(parse_backtest_args(["--fee-bps", "-1"]).is_err());
        assert!(parse_backtest_args(["--slippage-bps", "1000.1"]).is_err());
        assert!(parse_backtest_args(["--equity", "0"]).is_err());
        assert!(parse_backtest_args(["--equity", "-500"]).is_err());
        assert!(parse_backtest_args(["--equity", "1e13"]).is_err());
        assert!(parse_backtest_args(["--fee-bps", "0", "--equity", "0.01"]).is_ok());
    }

    #[test]
    fn remote_or_empty_fixture_is_rejected() {
        assert_eq!(
            parse_backtest_args(["--fixture", "https://example.invalid/data.json"]),
            Err(BacktestArgsError::RemoteFixtureNotAllowed(
                "https://example.invalid/data.json".to_string(),
            ))
        );
        assert_eq!(
            validate_fixture_path("   "),
            Err(BacktestArgsError::EmptyFixture)
        );
        assert!(validate_fixture_path("a\u{7}b").is_err());
        assert_eq!(
            validate_fixture_path("  data/x.json  ").expect("trimmed path"),
            "data/x.json"
        );
    }

    #[test]
    fn cost_rates_and_round_trip() {
        let parsed = BacktestArgs::new("data/x.json", 10.0, 5.0, 10_000.0).expect("valid args");
        assert_close(parsed.fee_rate(), 0.001);
        assert_close(parsed.slippage_rate(), 0.0005);
        assert_close(parsed.one_side_cost_bps(), 15.0);
        assert_close(parsed.round_trip_cost_bps(), 30.0);
        let reparsed = parse_backtest_args(parsed.to_argv()).expect("argv round-trips");
        assert_eq!(reparsed, parsed);
        assert!(parsed.summary_line().contains("fee_bps=10"));
        assert!(parsed.summary_line().contains("start_equity=10000.00"));
    }

    #[test]
    fn constructor_and_validate_reject_bad_fields() {
        assert!(BacktestArgs::new("", 10.0, 5.0, 100.0).is_err());
        assert!(BacktestArgs::new("x.json", f64::NAN, 5.0, 100.0).is_err());
        assert!(BacktestArgs::new("x.json", 10.0, 5.0, f64::INFINITY).is_err());
        let mut mutated = BacktestArgs {
            start_equity: -1.0,
            ..BacktestArgs::default()
        };
        assert!(mutated.validate().is_err());
        mutated.start_equity = 100.0;
        assert!(mutated.validate().is_ok());
    }

    #[test]
    fn error_messages_are_descriptive() {
        let err = BacktestArgsError::UnknownFlag("--bogus".to_string());
        assert_eq!(err.to_string(), "unknown flag: --bogus");
        let err = parse_backtest_args(["--equity", "0"]).expect_err("zero equity rejected");
        assert!(err.to_string().contains("--equity"));
        assert!(err.to_string().contains("greater than zero"));
    }
}
