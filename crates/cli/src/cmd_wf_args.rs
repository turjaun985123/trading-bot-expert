//! Argument parsing for the `walk-forward` command.
//!
//! Rolling walk-forward over recorded BTCUSDT 15m candles: parameters
//! are selected on each training window only, then measured out of
//! sample (OOS) on the next test window. This module only parses and
//! validates options; no I/O, no orders, no profit/accuracy claim.
//! Past OOS results do not predict future returns.
//!
//! Options (each `--flag value` or `--flag=value`): `--train-days`,
//! `--test-days`, `--step-days`, `--cost-bps` (total per side, fee
//! plus slippage; default 10 + 5 = 15 bps).
//! Parsing is strict: unknown flags, duplicates, missing values,
//! stray positionals, non-finite numbers, and out-of-range values
//! are rejected with a descriptive [`WfArgsError`].

use std::fmt;

pub const DEFAULT_TRAIN_DAYS: u32 = 30;
pub const DEFAULT_TEST_DAYS: u32 = 7;
/// Default step between folds, in days (= test length, no overlap).
pub const DEFAULT_STEP_DAYS: u32 = 7;
pub const DEFAULT_COST_BPS: f64 = 15.0;
pub const MIN_TRAIN_DAYS: u32 = 2;
pub const MAX_TRAIN_DAYS: u32 = 3_650;
pub const MAX_TEST_DAYS: u32 = 730;
pub const MAX_STEP_DAYS: u32 = 730;
pub const MAX_COST_BPS: f64 = 1_000.0;
pub const BPS_DENOMINATOR: f64 = 10_000.0;
pub const BARS_PER_DAY_15M: u32 = 96;
pub const USAGE: &str = "usage: trading-bot walk-forward [--train-days N] \
    [--test-days N] [--step-days N] [--cost-bps N]";

/// Validated options for the `walk-forward` command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfArgs {
    /// Length of each training window, in days.
    pub train_days: u32,
    /// Length of each out-of-sample test window, in days.
    pub test_days: u32,
    /// Days the window advances between folds.
    pub step_days: u32,
    /// Total cost per side in basis points (fee plus slippage).
    pub cost_bps: f64,
}

impl Default for WfArgs {
    fn default() -> Self {
        Self {
            train_days: DEFAULT_TRAIN_DAYS,
            test_days: DEFAULT_TEST_DAYS,
            step_days: DEFAULT_STEP_DAYS,
            cost_bps: DEFAULT_COST_BPS,
        }
    }
}

impl WfArgs {
    /// Builds validated arguments, same checks as parsing.
    pub fn new(
        train_days: u32,
        test_days: u32,
        step_days: u32,
        cost_bps: f64,
    ) -> Result<Self, WfArgsError> {
        check_days("--train-days", train_days, MIN_TRAIN_DAYS, MAX_TRAIN_DAYS)?;
        check_days("--test-days", test_days, 1, MAX_TEST_DAYS)?;
        check_days("--step-days", step_days, 1, MAX_STEP_DAYS)?;
        if !cost_bps.is_finite() || !(0.0..=MAX_COST_BPS).contains(&cost_bps) {
            return Err(WfArgsError::OutOfRange {
                flag: "--cost-bps",
                value: cost_bps.to_string(),
                requirement: "a finite number between 0 and 1000",
            });
        }
        Ok(Self {
            train_days,
            test_days,
            step_days,
            cost_bps,
        })
    }

    /// Parses options after `walk-forward`; missing options use
    /// the Step 4 defaults (30d / 7d / 7d / 15 bps per side).
    pub fn parse<I, S>(args: I) -> Result<Self, WfArgsError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut train: Option<u32> = None;
        let mut test: Option<u32> = None;
        let mut step: Option<u32> = None;
        let mut cost: Option<f64> = None;
        let mut iter = args.into_iter();
        while let Some(raw) = iter.next() {
            let arg = raw.as_ref();
            let (flag, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (arg, None),
            };
            if matches!(flag, "-h" | "--help") {
                return Err(WfArgsError::HelpRequested);
            }
            if !matches!(
                flag,
                "--train-days" | "--test-days" | "--step-days" | "--cost-bps"
            ) {
                return Err(if flag.starts_with('-') {
                    WfArgsError::UnknownFlag {
                        flag: flag.to_string(),
                    }
                } else {
                    WfArgsError::UnexpectedPositional {
                        value: arg.to_string(),
                    }
                });
            }
            let value = match inline {
                Some(value) if !value.is_empty() => value,
                Some(_) => return Err(missing(flag)),
                None => match iter.next() {
                    Some(next) => next.as_ref().to_string(),
                    None => return Err(missing(flag)),
                },
            };
            match flag {
                "--train-days" => set_once(&mut train, flag, parse_days(flag, &value)?)?,
                "--test-days" => set_once(&mut test, flag, parse_days(flag, &value)?)?,
                "--step-days" => set_once(&mut step, flag, parse_days(flag, &value)?)?,
                _ => {
                    let parsed = value
                        .parse::<f64>()
                        .map_err(|_| WfArgsError::InvalidNumber {
                            flag: "--cost-bps",
                            value: value.clone(),
                        })?;
                    set_once(&mut cost, flag, parsed)?;
                }
            }
        }
        let d = Self::default();
        Self::new(
            train.unwrap_or(d.train_days),
            test.unwrap_or(d.test_days),
            step.unwrap_or(d.step_days),
            cost.unwrap_or(d.cost_bps),
        )
    }

    /// Total cost per side as a fraction (15 bps becomes `0.0015`).
    pub fn cost_fraction_per_side(&self) -> f64 {
        self.cost_bps / BPS_DENOMINATOR
    }

    /// Number of 15-minute bars in the training window.
    pub fn train_bars(&self) -> u32 {
        self.train_days * BARS_PER_DAY_15M
    }

    /// Number of 15-minute bars in the test window.
    pub fn test_bars(&self) -> u32 {
        self.test_days * BARS_PER_DAY_15M
    }

    /// Complete folds fitting in `total_days` (planning estimate;
    /// the runner still checks actual candles/timestamps).
    pub fn fold_count(&self, total_days: u32) -> u32 {
        let first = self.train_days + self.test_days;
        if total_days < first {
            0
        } else {
            1 + (total_days - first) / self.step_days
        }
    }
}

fn flag_name(flag: &str) -> &'static str {
    match flag {
        "--train-days" => "--train-days",
        "--test-days" => "--test-days",
        "--step-days" => "--step-days",
        _ => "--cost-bps",
    }
}

fn missing(flag: &str) -> WfArgsError {
    WfArgsError::MissingValue {
        flag: flag_name(flag),
    }
}

fn parse_days(flag: &str, value: &str) -> Result<u32, WfArgsError> {
    value
        .parse::<u32>()
        .map_err(|_| WfArgsError::InvalidNumber {
            flag: flag_name(flag),
            value: value.to_string(),
        })
}

fn set_once<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), WfArgsError> {
    if slot.is_some() {
        return Err(WfArgsError::DuplicateFlag {
            flag: flag_name(flag),
        });
    }
    *slot = Some(value);
    Ok(())
}

fn check_days(flag: &'static str, days: u32, min: u32, max: u32) -> Result<(), WfArgsError> {
    if (min..=max).contains(&days) {
        Ok(())
    } else {
        Err(WfArgsError::OutOfRange {
            flag,
            value: days.to_string(),
            requirement: if flag == "--train-days" {
                "a whole number of days between 2 and 3650"
            } else {
                "a whole number of days between 1 and 730"
            },
        })
    }
}

/// Why walk-forward argument parsing or validation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WfArgsError {
    /// `-h`/`--help` given; caller should print [`USAGE`].
    HelpRequested,
    /// A flag this command does not recognise.
    UnknownFlag { flag: String },
    /// The same flag was supplied more than once.
    DuplicateFlag { flag: &'static str },
    /// A flag that needs a value was given none.
    MissingValue { flag: &'static str },
    /// A value that is not a number of the expected shape.
    InvalidNumber { flag: &'static str, value: String },
    /// A numeric value outside its accepted range.
    OutOfRange {
        flag: &'static str,
        value: String,
        requirement: &'static str,
    },
    /// A bare positional argument; this command takes none.
    UnexpectedPositional { value: String },
}

impl fmt::Display for WfArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HelpRequested => write!(f, "{USAGE}"),
            Self::UnknownFlag { flag } => write!(f, "unknown flag '{flag}'\n{USAGE}"),
            Self::DuplicateFlag { flag } => write!(f, "flag '{flag}' given more than once"),
            Self::MissingValue { flag } => write!(f, "flag '{flag}' needs a value\n{USAGE}"),
            Self::InvalidNumber { flag, value } => {
                write!(f, "flag '{flag}': '{value}' is not a valid number")
            }
            Self::OutOfRange {
                flag,
                value,
                requirement,
            } => {
                write!(f, "flag '{flag}': '{value}' must be {requirement}")
            }
            Self::UnexpectedPositional { value } => {
                write!(f, "unexpected argument '{value}'\n{USAGE}")
            }
        }
    }
}

impl std::error::Error for WfArgsError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<WfArgs, WfArgsError> {
        WfArgs::parse(args.iter().copied())
    }

    #[test]
    fn defaults_match_step4_spec() {
        let args = parse(&[]).expect("empty args parse");
        assert_eq!(
            (args.train_days, args.test_days, args.step_days),
            (30, 7, 7)
        );
        assert!((args.cost_bps - 15.0).abs() < f64::EPSILON);
        assert!((args.cost_fraction_per_side() - 0.0015).abs() < 1e-12);
        let zero = parse(&["--cost-bps", "0"]).expect("zero cost allowed");
        assert_eq!(zero.train_days, DEFAULT_TRAIN_DAYS);
        assert!(zero.cost_bps.abs() < f64::EPSILON);
    }

    #[test]
    fn parses_space_and_equals_forms() {
        let args = parse(&[
            "--train-days",
            "45",
            "--test-days=14",
            "--step-days",
            "7",
            "--cost-bps=10.5",
        ])
        .expect("valid args parse");
        assert_eq!(
            (args.train_days, args.test_days, args.step_days),
            (45, 14, 7)
        );
        assert!((args.cost_bps - 10.5).abs() < f64::EPSILON);
    }

    #[test]
    fn rejects_unknown_duplicate_and_positional() {
        assert!(matches!(
            parse(&["--fee-bps", "10"]),
            Err(WfArgsError::UnknownFlag { .. })
        ));
        assert!(matches!(
            parse(&["--test-days", "7", "--test-days=7"]),
            Err(WfArgsError::DuplicateFlag { .. })
        ));
        assert!(matches!(
            parse(&["btcusdt"]),
            Err(WfArgsError::UnexpectedPositional { .. })
        ));
    }

    #[test]
    fn rejects_missing_and_invalid_values() {
        assert!(matches!(
            parse(&["--train-days"]),
            Err(WfArgsError::MissingValue { .. })
        ));
        assert!(matches!(
            parse(&["--train-days="]),
            Err(WfArgsError::MissingValue { .. })
        ));
        assert!(matches!(
            parse(&["--train-days", "thirty"]),
            Err(WfArgsError::InvalidNumber { .. })
        ));
        assert!(matches!(
            parse(&["--test-days", "7.5"]),
            Err(WfArgsError::InvalidNumber { .. })
        ));
        assert!(matches!(
            parse(&["--step-days", "-7"]),
            Err(WfArgsError::InvalidNumber { .. })
        ));
    }

    #[test]
    fn rejects_out_of_range_values() {
        for bad in [
            vec!["--train-days", "1"],
            vec!["--train-days", "3651"],
            vec!["--test-days", "0"],
            vec!["--step-days", "731"],
            vec!["--cost-bps", "-1"],
            vec!["--cost-bps", "1000.1"],
            vec!["--cost-bps", "NaN"],
            vec!["--cost-bps", "inf"],
        ] {
            assert!(
                matches!(parse(&bad), Err(WfArgsError::OutOfRange { .. })),
                "expected out-of-range for {bad:?}"
            );
        }
        assert!(WfArgs::new(30, 7, 7, f64::NAN).is_err());
    }

    #[test]
    fn help_is_reported_not_parsed() {
        assert_eq!(parse(&["--help"]), Err(WfArgsError::HelpRequested));
        assert_eq!(parse(&["-h"]), Err(WfArgsError::HelpRequested));
        let err = parse(&["--cost-bps", "99999"]).expect_err("too costly");
        assert!(err.to_string().contains("--cost-bps"));
    }

    #[test]
    fn bar_counts_and_fold_estimate() {
        let args = WfArgs::default();
        assert_eq!(args.train_bars(), 30 * 96);
        assert_eq!(args.test_bars(), 7 * 96);
        // 91 days (Sep-Nov), 30/7/7: last fold's test ends day 86.
        assert_eq!(args.fold_count(91), 8);
        assert_eq!(args.fold_count(37), 1);
        assert_eq!(args.fold_count(36), 0);
    }

}
