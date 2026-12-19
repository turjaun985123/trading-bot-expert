//! Parsing for the `replay` subcommand arguments.
//!
//! A replay run reads candles from a local fixture file (synthetic,
//! testnet-shaped data in Step 3) and evaluates the moving-average
//! crossover strategy over them. This module is pure logic: it turns
//! already-split command-line tokens into a validated [`ReplayArgs`]
//! value and performs no file, network, or environment access.
//!
//! Accepted forms:
//!
//! ```text
//! replay <fixture-path> [--fast <n>] [--slow <n>]
//! replay --fixture <path> [--fast=<n>] [--slow=<n>]
//! replay --fixture=<path> --fast-period <n> --slow-period <n>
//! ```
//!
//! Defaults follow the Step 3 owner gate: fast period 9, slow period 21.
//! The fast period must be strictly smaller than the slow period.

use std::fmt;

/// Default fast moving-average period (Step 3 owner gate).
pub const DEFAULT_FAST_PERIOD: usize = 9;

/// Default slow moving-average period (Step 3 owner gate).
pub const DEFAULT_SLOW_PERIOD: usize = 21;

/// Smallest accepted moving-average period.
pub const MIN_PERIOD: usize = 1;

/// Largest accepted moving-average period.
///
/// The cap keeps a typo such as `--slow 999999999` from turning into a
/// nonsensical warmup requirement; it is far above any period a 15-minute
/// replay fixture would plausibly use.
pub const MAX_PERIOD: usize = 5_000;

/// Validated arguments for one replay run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayArgs {
    /// Path to the candle fixture file, exactly as supplied (trimmed).
    pub fixture_path: String,
    /// Fast moving-average period, in bars.
    pub fast_period: usize,
    /// Slow moving-average period, in bars.
    pub slow_period: usize,
}

impl Default for ReplayArgs {
    /// Empty fixture path with the default 9 / 21 periods.
    ///
    /// The empty path is a placeholder only; [`ReplayArgs::validate`]
    /// rejects it, so a default value can never start a replay by itself.
    fn default() -> Self {
        Self {
            fixture_path: String::new(),
            fast_period: DEFAULT_FAST_PERIOD,
            slow_period: DEFAULT_SLOW_PERIOD,
        }
    }
}

impl ReplayArgs {
    /// Builds arguments from explicit parts without validating them.
    ///
    /// Call [`ReplayArgs::validate`] before use, or prefer
    /// [`parse_replay_args`], which validates as it parses.
    pub fn new(fixture_path: String, fast_period: usize, slow_period: usize) -> Self {
        Self {
            fixture_path,
            fast_period,
            slow_period,
        }
    }

    /// Builds arguments for `fixture_path` with the default 9 / 21 periods.
    pub fn with_default_periods(fixture_path: String) -> Self {
        Self::new(fixture_path, DEFAULT_FAST_PERIOD, DEFAULT_SLOW_PERIOD)
    }

    /// Checks every invariant a replay run relies on.
    pub fn validate(&self) -> Result<(), ReplayArgsError> {
        if self.fixture_path.trim().is_empty() {
            return Err(ReplayArgsError::MissingFixture);
        }
        if self.fixture_path.contains('\0') {
            return Err(ReplayArgsError::InvalidFixturePath {
                path: self.fixture_path.clone(),
                reason: "path contains a NUL byte".to_string(),
            });
        }
        validate_period("--fast", self.fast_period)?;
        validate_period("--slow", self.slow_period)?;
        if self.fast_period >= self.slow_period {
            return Err(ReplayArgsError::FastNotLessThanSlow {
                fast: self.fast_period,
                slow: self.slow_period,
            });
        }
        Ok(())
    }

    /// Returns `true` when both periods equal the 9 / 21 defaults.
    pub fn uses_default_periods(&self) -> bool {
        self.fast_period == DEFAULT_FAST_PERIOD && self.slow_period == DEFAULT_SLOW_PERIOD
    }

    /// Number of bars before both averages exist (the slow period).
    pub fn warmup_bars(&self) -> usize {
        self.slow_period
    }

    /// Distance between the slow and fast periods, saturating at zero.
    pub fn period_gap(&self) -> usize {
        self.slow_period.saturating_sub(self.fast_period)
    }

    /// File extension of the fixture path, if it has one.
    ///
    /// Returns the text after the final `.` in the last path component,
    /// without the dot. Both `/` and `\` count as separators so paths
    /// typed on Windows behave the same as paths typed elsewhere.
    pub fn fixture_extension(&self) -> Option<&str> {
        let name = self
            .fixture_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(self.fixture_path.as_str());
        let (_, extension) = name.rsplit_once('.')?;
        if extension.is_empty() {
            None
        } else {
            Some(extension)
        }
    }

    /// Returns `true` when the fixture path ends in `.json` (any case).
    pub fn is_json_fixture(&self) -> bool {
        self.fixture_extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    }
}

/// Why replay arguments could not be accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayArgsError {
    /// No fixture path was supplied at all.
    MissingFixture,
    /// A fixture path was supplied but is unusable.
    InvalidFixturePath {
        /// The offending path text.
        path: String,
        /// Human-readable explanation.
        reason: String,
    },
    /// A flag that needs a value was given none.
    MissingValue {
        /// The flag that is missing its value, e.g. `--fast`.
        flag: String,
    },
    /// A flag this subcommand does not recognise.
    UnknownFlag(String),
    /// The same setting was supplied more than once.
    DuplicateFlag(String),
    /// A period value could not be accepted.
    InvalidPeriod {
        /// The flag the value came from, e.g. `--slow`.
        flag: String,
        /// The raw value text.
        value: String,
        /// Human-readable explanation.
        reason: String,
    },
    /// The fast period is not strictly smaller than the slow period.
    FastNotLessThanSlow {
        /// The supplied fast period.
        fast: usize,
        /// The supplied slow period.
        slow: usize,
    },
    /// An extra positional argument after the fixture path.
    UnexpectedPositional(String),
    /// `-h` or `--help` was supplied; the caller should print usage.
    HelpRequested,
}

impl fmt::Display for ReplayArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFixture => {
                write!(f, "missing fixture path: {}", usage_line())
            }
            Self::InvalidFixturePath { path, reason } => {
                write!(f, "invalid fixture path {path:?}: {reason}")
            }
            Self::MissingValue { flag } => {
                write!(f, "flag {flag} requires a value")
            }
            Self::UnknownFlag(flag) => {
                write!(f, "unknown flag {flag:?}: {}", usage_line())
            }
            Self::DuplicateFlag(flag) => {
                write!(f, "flag {flag} was supplied more than once")
            }
            Self::InvalidPeriod {
                flag,
                value,
                reason,
            } => {
                write!(f, "invalid value {value:?} for {flag}: {reason}")
            }
            Self::FastNotLessThanSlow { fast, slow } => {
                write!(
                    f,
                    "fast period ({fast}) must be smaller than slow period ({slow})"
                )
            }
            Self::UnexpectedPositional(value) => {
                write!(f, "unexpected extra argument {value:?}: {}", usage_line())
            }
            Self::HelpRequested => write!(f, "{}", usage()),
        }
    }
}

impl std::error::Error for ReplayArgsError {}

/// One-line usage summary for error messages.
pub fn usage_line() -> &'static str {
    "usage: replay <fixture-path> [--fast <n>] [--slow <n>]"
}

/// Full usage text for the `replay` subcommand.
pub fn usage() -> &'static str {
    "usage: replay <fixture-path> [--fast <n>] [--slow <n>]\n\
     \n\
     Replay a candle fixture through the MA crossover strategy.\n\
     The fixture is a local file of synthetic, testnet-shaped candles;\n\
     replay never contacts a network and never places orders.\n\
     \n\
     arguments:\n\
     \x20 <fixture-path>        path to the candle fixture file\n\
     \x20 --fixture <path>      same, as a flag (also --fixture=<path>, -f <path>)\n\
     \x20 --fast <n>            fast MA period in bars (default 9)\n\
     \x20 --slow <n>            slow MA period in bars (default 21)\n\
     \x20 -h, --help            show this help\n\
     \n\
     The fast period must be smaller than the slow period."
}

/// Returns `true` for the help flags `-h` and `--help`.
pub fn is_help_flag(token: &str) -> bool {
    token == "-h" || token == "--help"
}

/// Validates a single period value that has already been parsed.
pub fn validate_period(flag: &str, period: usize) -> Result<(), ReplayArgsError> {
    if period < MIN_PERIOD {
        return Err(ReplayArgsError::InvalidPeriod {
            flag: flag.to_string(),
            value: period.to_string(),
            reason: format!("period must be at least {MIN_PERIOD}"),
        });
    }
    if period > MAX_PERIOD {
        return Err(ReplayArgsError::InvalidPeriod {
            flag: flag.to_string(),
            value: period.to_string(),
            reason: format!("period must be at most {MAX_PERIOD}"),
        });
    }
    Ok(())
}

/// Parses and validates one period value for `flag` (e.g. `--fast`).
///
/// Only plain unsigned decimal integers are accepted: signs, decimal
/// points, whitespace inside the digits, and values above
/// [`MAX_PERIOD`] are all rejected with a specific reason.
pub fn parse_period(flag: &str, value: &str) -> Result<usize, ReplayArgsError> {
    let trimmed = value.trim();
    let invalid = |reason: &str| ReplayArgsError::InvalidPeriod {
        flag: flag.to_string(),
        value: value.to_string(),
        reason: reason.to_string(),
    };
    if trimmed.is_empty() {
        return Err(invalid("period value is empty"));
    }
    if !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid("period must be a whole number of bars"));
    }
    let period: usize = trimmed
        .parse()
        .map_err(|_| invalid("period is too large to represent"))?;
    validate_period(flag, period).map_err(|error| match error {
        ReplayArgsError::InvalidPeriod { reason, .. } => invalid(&reason),
        other => other,
    })?;
    Ok(period)
}

/// Parses replay arguments from owned tokens (e.g. `std::env::args` tail).
///
/// The tokens must not include the program name or the `replay`
/// subcommand itself. See the module documentation for accepted forms.
pub fn parse_replay_args(args: &[String]) -> Result<ReplayArgs, ReplayArgsError> {
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    parse_replay_args_from_strs(&borrowed)
}

/// Parses replay arguments from borrowed tokens.
///
/// The tokens must not include the program name or the `replay`
/// subcommand itself. See the module documentation for accepted forms.
pub fn parse_replay_args_from_strs(args: &[&str]) -> Result<ReplayArgs, ReplayArgsError> {
    let mut fixture: Option<String> = None;
    let mut fast: Option<usize> = None;
    let mut slow: Option<usize> = None;
    let mut positional_only = false;
    let mut index = 0usize;

    while index < args.len() {
        let token = args[index];
        index = index.saturating_add(1);

        if positional_only {
            set_fixture(&mut fixture, token)?;
            continue;
        }
        if token == "--" {
            positional_only = true;
            continue;
        }
        if is_help_flag(token) {
            return Err(ReplayArgsError::HelpRequested);
        }

        let (flag, inline_value) = split_flag_value(token);
        match flag {
            "--fixture" | "--path" | "-f" => {
                let value = take_value(args, &mut index, flag, inline_value)?;
                set_fixture(&mut fixture, value)?;
            }
            "--fast" | "--fast-period" => {
                let value = take_value(args, &mut index, flag, inline_value)?;
                set_period(&mut fast, "--fast", value)?;
            }
            "--slow" | "--slow-period" => {
                let value = take_value(args, &mut index, flag, inline_value)?;
                set_period(&mut slow, "--slow", value)?;
            }
            _ if token.starts_with('-') && token.len() > 1 => {
                return Err(ReplayArgsError::UnknownFlag(token.to_string()));
            }
            _ => set_fixture(&mut fixture, token)?,
        }
    }

    let fixture_path = fixture.ok_or(ReplayArgsError::MissingFixture)?;
    let parsed = ReplayArgs::new(
        fixture_path,
        fast.unwrap_or(DEFAULT_FAST_PERIOD),
        slow.unwrap_or(DEFAULT_SLOW_PERIOD),
    );
    parsed.validate()?;
    Ok(parsed)
}

/// Splits `--flag=value` into (`--flag`, `Some(value)`).
///
/// Tokens without an `=` — including every positional path, even one
/// containing `=` later in the name — come back whole with `None`,
/// unless they look like a long flag. Short flags never split, so a
/// path such as `-f=odd.json` is treated as an unknown flag rather
/// than silently reinterpreted.
pub fn split_flag_value(token: &str) -> (&str, Option<&str>) {
    if token.starts_with("--") {
        if let Some((flag, value)) = token.split_once('=') {
            return (flag, Some(value));
        }
    }
    (token, None)
}

/// Resolves a flag's value from its inline `=value` or the next token.
///
/// A following token that looks like another long flag counts as a
/// missing value, so `--fast --slow 21` reports the real mistake
/// instead of failing to parse `--slow` as a number. Values that
/// genuinely start with `--` can still be passed inline, e.g.
/// `--fixture=--odd-name.json`.
pub fn take_value<'a>(
    args: &[&'a str],
    index: &mut usize,
    flag: &str,
    inline_value: Option<&'a str>,
) -> Result<&'a str, ReplayArgsError> {
    if let Some(value) = inline_value {
        if value.is_empty() {
            return Err(ReplayArgsError::MissingValue {
                flag: flag.to_string(),
            });
        }
        return Ok(value);
    }
    let Some(next) = args.get(*index).copied() else {
        return Err(ReplayArgsError::MissingValue {
            flag: flag.to_string(),
        });
    };
    if next.starts_with("--") && next.len() > 2 {
        return Err(ReplayArgsError::MissingValue {
            flag: flag.to_string(),
        });
    }
    *index = index.saturating_add(1);
    Ok(next)
}

/// Records the fixture path, rejecting duplicates and empty paths.
pub fn set_fixture(slot: &mut Option<String>, value: &str) -> Result<(), ReplayArgsError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ReplayArgsError::InvalidFixturePath {
            path: value.to_string(),
            reason: "path is empty".to_string(),
        });
    }
    if slot.is_some() {
        return Err(ReplayArgsError::UnexpectedPositional(trimmed.to_string()));
    }
    *slot = Some(trimmed.to_string());
    Ok(())
}

/// Records one period setting, rejecting duplicates.
pub fn set_period(
    slot: &mut Option<usize>,
    flag: &str,
    value: &str,
) -> Result<(), ReplayArgsError> {
    if slot.is_some() {
        return Err(ReplayArgsError::DuplicateFlag(flag.to_string()));
    }
    *slot = Some(parse_period(flag, value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_fixture_uses_default_periods() {
        let parsed = parse_replay_args_from_strs(&["fixtures/btcusdt-15m.json"])
            .expect("positional fixture should parse");
        assert_eq!(parsed.fixture_path, "fixtures/btcusdt-15m.json");
        assert_eq!(parsed.fast_period, DEFAULT_FAST_PERIOD);
        assert_eq!(parsed.slow_period, DEFAULT_SLOW_PERIOD);
        assert!(parsed.uses_default_periods());
        assert_eq!(parsed.warmup_bars(), 21);
        assert_eq!(parsed.period_gap(), 12);
    }

    #[test]
    fn flags_accept_space_and_equals_forms() {
        let parsed = parse_replay_args_from_strs(&[
            "--fixture=candles.json",
            "--fast",
            "5",
            "--slow-period=30",
        ])
        .expect("flag forms should parse");
        assert_eq!(parsed.fixture_path, "candles.json");
        assert_eq!(parsed.fast_period, 5);
        assert_eq!(parsed.slow_period, 30);
        assert!(!parsed.uses_default_periods());
    }

    #[test]
    fn owned_tokens_and_short_fixture_flag_parse() {
        let args = vec![
            "-f".to_string(),
            "data.json".to_string(),
            "--fast-period".to_string(),
            "3".to_string(),
        ];
        let parsed = parse_replay_args(&args).expect("owned tokens should parse");
        assert_eq!(parsed.fixture_path, "data.json");
        assert_eq!(parsed.fast_period, 3);
        assert_eq!(parsed.slow_period, DEFAULT_SLOW_PERIOD);
    }

    #[test]
    fn double_dash_allows_dash_prefixed_fixture() {
        let parsed = parse_replay_args_from_strs(&["--", "--odd-name.json"])
            .expect("path after -- should be positional");
        assert_eq!(parsed.fixture_path, "--odd-name.json");
    }

    #[test]
    fn missing_fixture_is_an_error() {
        assert_eq!(
            parse_replay_args_from_strs(&[]),
            Err(ReplayArgsError::MissingFixture)
        );
        assert_eq!(
            parse_replay_args_from_strs(&["--fast", "5"]),
            Err(ReplayArgsError::MissingFixture)
        );
    }

    #[test]
    fn fast_must_be_smaller_than_slow() {
        let equal = parse_replay_args_from_strs(&["a.json", "--fast", "21"]);
        assert_eq!(
            equal,
            Err(ReplayArgsError::FastNotLessThanSlow { fast: 21, slow: 21 })
        );
        let inverted = parse_replay_args_from_strs(&["a.json", "--fast=30", "--slow=10"]);
        assert!(matches!(
            inverted,
            Err(ReplayArgsError::FastNotLessThanSlow { .. })
        ));
    }

    #[test]
    fn invalid_periods_are_rejected_with_reasons() {
        for value in [
            "0",
            "-3",
            "9.5",
            "nine",
            "",
            "  ",
            "5001",
            "99999999999999999999",
        ] {
            let result = parse_period("--fast", value);
            assert!(
                matches!(result, Err(ReplayArgsError::InvalidPeriod { .. })),
                "value {value:?} should be rejected"
            );
        }
        assert_eq!(parse_period("--fast", " 9 "), Ok(9));
        assert_eq!(parse_period("--slow", "5000"), Ok(MAX_PERIOD));
    }

    #[test]
    fn unknown_duplicate_and_missing_value_flags_are_errors() {
        assert_eq!(
            parse_replay_args_from_strs(&["a.json", "--turbo"]),
            Err(ReplayArgsError::UnknownFlag("--turbo".to_string()))
        );
        assert_eq!(
            parse_replay_args_from_strs(&["a.json", "--fast", "5", "--fast=6"]),
            Err(ReplayArgsError::DuplicateFlag("--fast".to_string()))
        );
        assert_eq!(
            parse_replay_args_from_strs(&["a.json", "--slow"]),
            Err(ReplayArgsError::MissingValue {
                flag: "--slow".to_string(),
            })
        );
        assert_eq!(
            parse_replay_args_from_strs(&["a.json", "--fast", "--slow", "21"]),
            Err(ReplayArgsError::MissingValue {
                flag: "--fast".to_string(),
            })
        );
        assert_eq!(
            parse_replay_args_from_strs(&["a.json", "--fast="]),
            Err(ReplayArgsError::MissingValue {
                flag: "--fast".to_string(),
            })
        );
    }

    #[test]
    fn extra_positional_and_help_are_distinct_errors() {
        assert_eq!(
            parse_replay_args_from_strs(&["a.json", "b.json"]),
            Err(ReplayArgsError::UnexpectedPositional("b.json".to_string()))
        );
        assert_eq!(
            parse_replay_args_from_strs(&["--help"]),
            Err(ReplayArgsError::HelpRequested)
        );
        assert!(is_help_flag("-h"));
        assert!(!is_help_flag("--fast"));
    }

    #[test]
    fn fixture_extension_handles_separators_and_case() {
        let json = ReplayArgs::with_default_periods("fixtures\\BTCUSDT.JSON".to_string());
        assert_eq!(json.fixture_extension(), Some("JSON"));
        assert!(json.is_json_fixture());
        let bare = ReplayArgs::with_default_periods("fixtures/candles".to_string());
        assert_eq!(bare.fixture_extension(), None);
        assert!(!bare.is_json_fixture());
        let dotted_dir = ReplayArgs::with_default_periods("my.dir/candles".to_string());
        assert_eq!(dotted_dir.fixture_extension(), None);
    }

    #[test]
    fn validate_rejects_default_and_nul_paths() {
        assert_eq!(
            ReplayArgs::default().validate(),
            Err(ReplayArgsError::MissingFixture)
        );
        let nul = ReplayArgs::with_default_periods("a\0b.json".to_string());
        assert!(matches!(
            nul.validate(),
            Err(ReplayArgsError::InvalidFixturePath { .. })
        ));
        let good = ReplayArgs::new("a.json".to_string(), 9, 21);
        assert_eq!(good.validate(), Ok(()));
    }

    #[test]
    fn error_messages_name_the_problem() {
        let message = ReplayArgsError::FastNotLessThanSlow { fast: 21, slow: 21 }.to_string();
        assert!(message.contains("21"));
        assert!(message.contains("smaller"));
        assert!(usage().contains("--fast"));
        assert!(usage_line().contains("replay"));
    }
}
