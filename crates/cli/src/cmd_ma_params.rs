//! Moving-average fast/slow parameter parsing and validation.
//!
//! Step 3 of Trading Bot Expert uses a moving-average crossover on
//! BTCUSDT at the 15-minute timeframe, with owner-chosen defaults of a
//! fast period of 9 bars and a slow period of 21 bars. This module is
//! the single place that turns user-supplied text (a `"9/21"` pair or
//! `--fast` / `--slow` style flags) into a validated [`MaParams`], so
//! the rest of the CLI never has to re-check period sanity.
//!
//! Rules enforced here:
//!
//! * Both periods are plain decimal integers (no sign, no fraction,
//!   no exponent, no thousands separators).
//! * Each period is at least [`MIN_PERIOD`] and at most
//!   [`MAX_PERIOD`].
//! * The fast period is strictly smaller than the slow period; equal
//!   or inverted periods would make a crossover meaningless.
//!
//! The module is pure logic: no network, no file I/O, no API keys,
//! and no claims about strategy performance. Defaults are a starting
//! configuration chosen by the owner, not a recommendation.

use std::fmt;

/// Default fast moving-average period, in bars.
pub const DEFAULT_FAST_PERIOD: usize = 9;

/// Default slow moving-average period, in bars.
pub const DEFAULT_SLOW_PERIOD: usize = 21;

/// Smallest accepted moving-average period, in bars.
///
/// A period of 1 is the raw close itself; it is allowed so callers
/// can express "price versus average" without a special case.
pub const MIN_PERIOD: usize = 1;

/// Largest accepted moving-average period, in bars.
///
/// The cap keeps warm-up requirements bounded and catches obvious
/// typos such as an extra trailing zero in a large value.
pub const MAX_PERIOD: usize = 1_000;

/// Flag name that sets the fast period (also `--ma-fast`).
pub const FAST_FLAG: &str = "--fast";

/// Flag name that sets the slow period (also `--ma-slow`).
pub const SLOW_FLAG: &str = "--slow";

/// Flag name that sets both periods from a `"fast/slow"` pair.
pub const PAIR_FLAG: &str = "--ma";

/// A validated pair of moving-average periods.
///
/// Construct through [`MaParams::new`], [`MaParams::parse_pair`], or
/// [`MaParams::parse_args`] to guarantee the invariants; the fields
/// are public for easy reading, and [`MaParams::validate`] re-checks
/// a value that was built by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaParams {
    /// Fast period in bars; strictly less than `slow`.
    pub fast: usize,
    /// Slow period in bars; strictly greater than `fast`.
    pub slow: usize,
}

impl Default for MaParams {
    fn default() -> Self {
        Self {
            fast: DEFAULT_FAST_PERIOD,
            slow: DEFAULT_SLOW_PERIOD,
        }
    }
}

/// Why a moving-average parameter value was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaParamsError {
    /// A period token was empty or only whitespace.
    EmptyPeriod {
        /// Which period was being parsed: `"fast"` or `"slow"`.
        which: &'static str,
    },
    /// A period token was not a plain decimal integer.
    NotANumber {
        /// Which period was being parsed: `"fast"` or `"slow"`.
        which: &'static str,
        /// The offending token, as supplied.
        token: String,
    },
    /// A period was below [`MIN_PERIOD`].
    PeriodTooSmall {
        /// Which period was too small: `"fast"` or `"slow"`.
        which: &'static str,
        /// The rejected value.
        value: usize,
    },
    /// A period was above [`MAX_PERIOD`].
    PeriodTooLarge {
        /// Which period was too large: `"fast"` or `"slow"`.
        which: &'static str,
        /// The rejected value.
        value: usize,
    },
    /// The fast period was not strictly below the slow period.
    FastNotBelowSlow {
        /// The fast period supplied.
        fast: usize,
        /// The slow period supplied.
        slow: usize,
    },
    /// A pair string did not contain exactly one separator.
    MalformedPair {
        /// The offending pair text, as supplied.
        text: String,
    },
    /// A recognised flag was given without a following value.
    MissingValue {
        /// The flag that lacked a value.
        flag: String,
    },
    /// The same period was set more than once in one argument list.
    DuplicateFlag {
        /// Which period was set twice: `"fast"` or `"slow"`.
        which: &'static str,
    },
    /// An argument was not a recognised moving-average flag.
    UnknownArgument {
        /// The unrecognised argument.
        argument: String,
    },
    /// Fewer bars are available than the slow period needs to warm up.
    InsufficientBars {
        /// Bars required before both averages exist.
        needed: usize,
        /// Bars actually available.
        available: usize,
    },
}

impl fmt::Display for MaParamsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPeriod { which } => {
                write!(f, "{which} period is empty; expected an integer")
            }
            Self::NotANumber { which, token } => {
                write!(f, "{which} period {token:?} is not a plain integer")
            }
            Self::PeriodTooSmall { which, value } => {
                write!(
                    f,
                    "{which} period {value} is below the minimum of {MIN_PERIOD}"
                )
            }
            Self::PeriodTooLarge { which, value } => {
                write!(
                    f,
                    "{which} period {value} exceeds the maximum of {MAX_PERIOD}"
                )
            }
            Self::FastNotBelowSlow { fast, slow } => {
                write!(
                    f,
                    "fast period {fast} must be strictly below slow period {slow}"
                )
            }
            Self::MalformedPair { text } => {
                write!(f, "MA pair {text:?} must look like \"9/21\"")
            }
            Self::MissingValue { flag } => {
                write!(f, "flag {flag} needs a value, for example {flag} 9")
            }
            Self::DuplicateFlag { which } => {
                write!(f, "{which} period was set more than once")
            }
            Self::UnknownArgument { argument } => {
                write!(f, "unrecognised moving-average argument {argument:?}")
            }
            Self::InsufficientBars { needed, available } => {
                write!(
                    f,
                    "need at least {needed} bars for the slow average, have {available}"
                )
            }
        }
    }
}

impl std::error::Error for MaParamsError {}

/// Result alias for moving-average parameter parsing.
pub type MaParamsResult<T> = Result<T, MaParamsError>;

impl MaParams {
    /// Builds validated parameters from numeric periods.
    pub fn new(fast: usize, slow: usize) -> MaParamsResult<Self> {
        let params = Self { fast, slow };
        params.validate()?;
        Ok(params)
    }

    /// The owner-chosen Step 3 defaults: fast 9, slow 21.
    pub fn defaults() -> Self {
        Self::default()
    }

    /// Re-checks the invariants on a value built by hand.
    pub fn validate(&self) -> MaParamsResult<()> {
        check_period("fast", self.fast)?;
        check_period("slow", self.slow)?;
        if self.fast >= self.slow {
            return Err(MaParamsError::FastNotBelowSlow {
                fast: self.fast,
                slow: self.slow,
            });
        }
        Ok(())
    }

    /// Whether these are exactly the 9/21 defaults.
    pub fn is_default(&self) -> bool {
        self.fast == DEFAULT_FAST_PERIOD && self.slow == DEFAULT_SLOW_PERIOD
    }

    /// Bars that must be seen before both averages exist.
    ///
    /// The slow average is the binding constraint, so warm-up equals
    /// the slow period. Saturating arithmetic keeps hand-built
    /// extreme values from overflowing.
    pub fn warmup_bars(&self) -> usize {
        self.slow.max(self.fast).max(MIN_PERIOD)
    }

    /// Difference between the slow and fast periods, in bars.
    pub fn spread(&self) -> usize {
        self.slow.saturating_sub(self.fast)
    }

    /// Slow-to-fast period ratio, for display purposes only.
    ///
    /// Returns `0.0` for a hand-built zero fast period instead of
    /// dividing by zero.
    pub fn ratio(&self) -> f64 {
        if self.fast == 0 {
            return 0.0;
        }
        self.slow as f64 / self.fast as f64
    }

    /// Checks that enough bars exist for both averages to be defined.
    pub fn check_bar_count(&self, available: usize) -> MaParamsResult<()> {
        let needed = self.warmup_bars();
        if available < needed {
            return Err(MaParamsError::InsufficientBars { needed, available });
        }
        Ok(())
    }

    /// Number of bars, out of `available`, where both averages exist.
    pub fn usable_bars(&self, available: usize) -> usize {
        available.saturating_sub(self.warmup_bars().saturating_sub(1))
    }

    /// Canonical `"fast/slow"` text, for example `"9/21"`.
    pub fn to_pair_string(&self) -> String {
        format!("{}/{}", self.fast, self.slow)
    }

    /// Short human-readable description, for example
    /// `"MA crossover fast=9 slow=21 (default)"`.
    pub fn describe(&self) -> String {
        if self.is_default() {
            format!(
                "MA crossover fast={} slow={} (default)",
                self.fast, self.slow
            )
        } else {
            format!("MA crossover fast={} slow={}", self.fast, self.slow)
        }
    }

    /// Parses a `"fast/slow"` pair.
    ///
    /// Accepted separators are `/`, `,`, `x`, and `:`; surrounding
    /// whitespace is ignored. Exactly one separator is required, so
    /// `"9/21/50"` and `"9"` are both rejected.
    pub fn parse_pair(text: &str) -> MaParamsResult<Self> {
        let trimmed = text.trim();
        let mut split_at: Option<usize> = None;
        for (index, ch) in trimmed.char_indices() {
            if matches!(ch, '/' | ',' | 'x' | 'X' | ':') {
                if split_at.is_some() {
                    return Err(MaParamsError::MalformedPair {
                        text: text.to_string(),
                    });
                }
                split_at = Some(index);
            }
        }
        let Some(index) = split_at else {
            return Err(MaParamsError::MalformedPair {
                text: text.to_string(),
            });
        };
        let (fast_text, rest) = trimmed.split_at(index);
        // Every accepted separator is one ASCII byte, so skipping one
        // byte lands on a character boundary.
        let slow_text = &rest[1..];
        let fast = parse_period("fast", fast_text)?;
        let slow = parse_period("slow", slow_text)?;
        Self::new(fast, slow)
    }

    /// Parses separate fast and slow tokens, as from two CLI values.
    pub fn parse_tokens(fast_token: &str, slow_token: &str) -> MaParamsResult<Self> {
        let fast = parse_period("fast", fast_token)?;
        let slow = parse_period("slow", slow_token)?;
        Self::new(fast, slow)
    }

    /// Parses moving-average flags from an argument list.
    ///
    /// Recognised forms are `--fast 9`, `--fast=9`, `--ma-fast 9`,
    /// the `--slow` / `--ma-slow` equivalents, and `--ma 9/21` /
    /// `--ma=9/21`. Omitted periods keep their 9/21 defaults, so an
    /// empty list yields the defaults. Setting the same period twice,
    /// a missing value, or any unrecognised argument is an error;
    /// callers that mix these flags with others should extract the
    /// moving-average flags before calling this.
    pub fn parse_args(args: &[String]) -> MaParamsResult<Self> {
        let mut fast: Option<usize> = None;
        let mut slow: Option<usize> = None;
        let mut index = 0usize;
        while index < args.len() {
            let argument = &args[index];
            let (flag, inline_value) = split_flag_value(argument);
            match flag {
                "--fast" | "--ma-fast" => {
                    let value = take_value(args, &mut index, flag, inline_value)?;
                    set_once(&mut fast, "fast", parse_period("fast", &value)?)?;
                }
                "--slow" | "--ma-slow" => {
                    let value = take_value(args, &mut index, flag, inline_value)?;
                    set_once(&mut slow, "slow", parse_period("slow", &value)?)?;
                }
                "--ma" => {
                    let value = take_value(args, &mut index, flag, inline_value)?;
                    let pair = Self::parse_pair(&value)?;
                    set_once(&mut fast, "fast", pair.fast)?;
                    set_once(&mut slow, "slow", pair.slow)?;
                }
                _ => {
                    return Err(MaParamsError::UnknownArgument {
                        argument: argument.clone(),
                    });
                }
            }
            index = index.saturating_add(1);
        }
        Self::new(
            fast.unwrap_or(DEFAULT_FAST_PERIOD),
            slow.unwrap_or(DEFAULT_SLOW_PERIOD),
        )
    }

    /// Renders the parameters back as canonical CLI flags.
    pub fn to_args(&self) -> Vec<String> {
        vec![
            FAST_FLAG.to_string(),
            self.fast.to_string(),
            SLOW_FLAG.to_string(),
            self.slow.to_string(),
        ]
    }
}

impl fmt::Display for MaParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_pair_string())
    }
}

/// Parses and range-checks one period token.
///
/// Only ASCII digits are accepted, so signs, decimal points, and
/// exponent notation are rejected rather than silently reinterpreted.
/// Leading zeros are accepted and normalised away. Overflow is
/// reported as [`MaParamsError::PeriodTooLarge`].
pub fn parse_period(which: &'static str, token: &str) -> MaParamsResult<usize> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(MaParamsError::EmptyPeriod { which });
    }
    if !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(MaParamsError::NotANumber {
            which,
            token: token.to_string(),
        });
    }
    let mut value: usize = 0;
    for byte in trimmed.bytes() {
        let digit = usize::from(byte - b'0');
        value = match value
            .checked_mul(10)
            .and_then(|scaled| scaled.checked_add(digit))
        {
            Some(next) => next,
            None => {
                return Err(MaParamsError::PeriodTooLarge {
                    which,
                    value: usize::MAX,
                });
            }
        };
    }
    check_period(which, value)?;
    Ok(value)
}

/// Range-checks an already numeric period.
pub fn check_period(which: &'static str, value: usize) -> MaParamsResult<()> {
    if value < MIN_PERIOD {
        return Err(MaParamsError::PeriodTooSmall { which, value });
    }
    if value > MAX_PERIOD {
        return Err(MaParamsError::PeriodTooLarge { which, value });
    }
    Ok(())
}

/// Help lines describing the moving-average flags and defaults.
pub fn ma_params_help_lines() -> Vec<String> {
    vec![
        format!("{FAST_FLAG} <bars>    fast MA period (default {DEFAULT_FAST_PERIOD})"),
        format!("{SLOW_FLAG} <bars>    slow MA period (default {DEFAULT_SLOW_PERIOD})"),
        format!("{PAIR_FLAG} <fast/slow> both periods, e.g. {PAIR_FLAG} 9/21"),
        format!("periods must satisfy {MIN_PERIOD} <= fast < slow <= {MAX_PERIOD}"),
    ]
}

/// Splits `--flag=value` into flag and inline value; a bare flag
/// yields `None` for the value.
fn split_flag_value(argument: &str) -> (&str, Option<&str>) {
    match argument.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (argument, None),
    }
}

/// Returns a flag's inline value, or consumes the next argument.
fn take_value(
    args: &[String],
    index: &mut usize,
    flag: &str,
    inline_value: Option<&str>,
) -> MaParamsResult<String> {
    if let Some(value) = inline_value {
        return Ok(value.to_string());
    }
    let next = index.saturating_add(1);
    match args.get(next) {
        Some(value) if !value.starts_with("--") => {
            *index = next;
            Ok(value.clone())
        }
        _ => Err(MaParamsError::MissingValue {
            flag: flag.to_string(),
        }),
    }
}

/// Stores a period once, rejecting a second assignment.
fn set_once(slot: &mut Option<usize>, which: &'static str, value: usize) -> MaParamsResult<()> {
    if slot.is_some() {
        return Err(MaParamsError::DuplicateFlag { which });
    }
    *slot = Some(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn defaults_are_nine_and_twenty_one() {
        let params = MaParams::defaults();
        assert_eq!(params.fast, 9);
        assert_eq!(params.slow, 21);
        assert!(params.is_default());
        assert_eq!(MaParams::default(), params);
        assert_eq!(params.to_pair_string(), "9/21");
        assert_eq!(params.to_string(), "9/21");
    }

    #[test]
    fn new_accepts_valid_and_rejects_inverted_or_equal() {
        assert_eq!(MaParams::new(5, 20), Ok(MaParams { fast: 5, slow: 20 }));
        assert_eq!(
            MaParams::new(21, 9),
            Err(MaParamsError::FastNotBelowSlow { fast: 21, slow: 9 })
        );
        assert_eq!(
            MaParams::new(10, 10),
            Err(MaParamsError::FastNotBelowSlow { fast: 10, slow: 10 })
        );
    }

    #[test]
    fn new_enforces_period_bounds() {
        assert_eq!(
            MaParams::new(0, 21),
            Err(MaParamsError::PeriodTooSmall {
                which: "fast",
                value: 0
            })
        );
        assert_eq!(
            MaParams::new(9, MAX_PERIOD + 1),
            Err(MaParamsError::PeriodTooLarge {
                which: "slow",
                value: MAX_PERIOD + 1
            })
        );
        assert!(MaParams::new(1, MAX_PERIOD).is_ok());
    }

    #[test]
    fn parse_pair_accepts_separators_and_whitespace() {
        for text in ["9/21", " 9 / 21 ", "9,21", "9x21", "9:21", "09/021"] {
            assert_eq!(
                MaParams::parse_pair(text),
                Ok(MaParams::defaults()),
                "input {text:?}"
            );
        }
    }

    #[test]
    fn parse_pair_rejects_malformed_input() {
        for text in ["", "9", "9/21/50", "/21", "9/", "fast/slow"] {
            assert!(MaParams::parse_pair(text).is_err(), "input {text:?}");
        }
        assert_eq!(
            MaParams::parse_pair("21/9"),
            Err(MaParamsError::FastNotBelowSlow { fast: 21, slow: 9 })
        );
    }

    #[test]
    fn parse_period_rejects_non_integers_and_overflow() {
        for token in ["-9", "+9", "9.0", "1e2", "9 bars", "0x9"] {
            assert!(parse_period("fast", token).is_err(), "input {token:?}");
        }
        assert_eq!(
            parse_period("fast", "  "),
            Err(MaParamsError::EmptyPeriod { which: "fast" })
        );
        assert_eq!(
            parse_period("slow", "99999999999999999999999999"),
            Err(MaParamsError::PeriodTooLarge {
                which: "slow",
                value: usize::MAX
            })
        );
        assert_eq!(parse_period("fast", " 12 "), Ok(12));
    }

    #[test]
    fn parse_args_defaults_and_overrides() {
        assert_eq!(MaParams::parse_args(&[]), Ok(MaParams::defaults()));
        assert_eq!(
            MaParams::parse_args(&args(&["--fast", "5"])),
            Ok(MaParams { fast: 5, slow: 21 })
        );
        assert_eq!(
            MaParams::parse_args(&args(&["--slow=30", "--ma-fast=10"])),
            Ok(MaParams { fast: 10, slow: 30 })
        );
        assert_eq!(
            MaParams::parse_args(&args(&["--ma", "7/25"])),
            Ok(MaParams { fast: 7, slow: 25 })
        );
    }

    #[test]
    fn parse_args_rejects_bad_flag_use() {
        assert_eq!(
            MaParams::parse_args(&args(&["--fast"])),
            Err(MaParamsError::MissingValue {
                flag: "--fast".to_string()
            })
        );
        assert_eq!(
            MaParams::parse_args(&args(&["--fast", "--slow", "30"])),
            Err(MaParamsError::MissingValue {
                flag: "--fast".to_string()
            })
        );
        assert_eq!(
            MaParams::parse_args(&args(&["--fast", "5", "--fast=6"])),
            Err(MaParamsError::DuplicateFlag { which: "fast" })
        );
        assert_eq!(
            MaParams::parse_args(&args(&["--ma", "9/21", "--slow", "30"])),
            Err(MaParamsError::DuplicateFlag { which: "slow" })
        );
        assert!(MaParams::parse_args(&args(&["--rsi", "14"])).is_err());
        assert!(MaParams::parse_args(&args(&["--fast", "25"])).is_err());
    }

    #[test]
    fn warmup_and_bar_counts_are_consistent() {
        let params = MaParams::defaults();
        assert_eq!(params.warmup_bars(), 21);
        assert_eq!(params.spread(), 12);
        assert!(params.check_bar_count(21).is_ok());
        assert_eq!(
            params.check_bar_count(20),
            Err(MaParamsError::InsufficientBars {
                needed: 21,
                available: 20
            })
        );
        assert_eq!(params.usable_bars(21), 1);
        assert_eq!(params.usable_bars(100), 80);
        assert_eq!(params.usable_bars(0), 0);
    }

    #[test]
    fn ratio_and_describe_and_args_round_trip() {
        let params = MaParams::new(10, 30).expect("valid params");
        assert!((params.ratio() - 3.0).abs() < f64::EPSILON);
        assert_eq!(params.describe(), "MA crossover fast=10 slow=30");
        assert_eq!(
            MaParams::defaults().describe(),
            "MA crossover fast=9 slow=21 (default)"
        );
        assert_eq!(MaParams::parse_args(&params.to_args()), Ok(params));
        let zero = MaParams { fast: 0, slow: 5 };
        assert!((zero.ratio() - 0.0).abs() < f64::EPSILON);
        assert!(zero.validate().is_err());
    }

    #[test]
    fn help_lines_mention_flags_and_defaults() {
        let lines = ma_params_help_lines();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("--fast"));
        assert!(lines[0].contains('9'));
        assert!(lines[1].contains("--slow"));
        assert!(lines[1].contains("21"));
        assert!(lines[2].contains("--ma"));
    }

    #[test]
    fn error_messages_are_informative() {
        let error = MaParams::new(21, 9).expect_err("inverted periods");
        let message = error.to_string();
        assert!(message.contains("21"));
        assert!(message.contains('9'));
        assert!(message.contains("fast"));
    }
}
