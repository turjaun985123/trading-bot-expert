//! Argument parsing for `strategy-compare`: walk-forward comparison
//! (train 30d / test 7d / step 7d, params selected on train only,
//! long-only, next-open fill) of MA crossover, RSI mean-reversion,
//! RSI + regime filter, and buy-and-hold over recorded BTCUSDT 15m
//! candles. A family passes only if OOS compounded return is positive
//! after costs; negatives are reported as negative. No I/O, orders,
//! keys, or profit/accuracy claim; best-of-grid bias applies.
//!
//! `--strategy ma|rsi|rsi-regime|buy-hold|all` (default `all`),
//! `--data PATH`, `--fee-bps N` (10), `--slippage-bps N` (5), boolean
//! `--csv`/`--folds` (optionally `=true`/`=false`); value flags accept
//! `--flag value` or `--flag=value`. Strict: unknown/duplicate flags,
//! missing values, positionals, non-finite/out-of-range numbers fail.

use std::fmt;

/// Default recorded dataset replayed when `--data` is not given.
pub const DEFAULT_DATA: &str = "data/btcusdt_15m_recorded.csv";
pub const DEFAULT_FEE_BPS: f64 = 10.0;
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;
pub const MAX_COST_BPS: f64 = 1_000.0;
pub const BPS_DENOMINATOR: f64 = 10_000.0;
/// Usage line for the `strategy-compare` command.
pub const USAGE: &str = "usage: trading-bot strategy-compare [--data PATH] \
    [--strategy ma|rsi|rsi-regime|buy-hold|all] [--fee-bps N] \
    [--slippage-bps N] [--csv] [--folds]";

/// Strategy family selected by `--strategy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpStrategy {
    Ma,
    Rsi,
    RsiRegime,
    BuyHold,
    All,
}

impl CmpStrategy {
    /// Canonical `--strategy` spelling of this selection.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ma => "ma",
            Self::Rsi => "rsi",
            Self::RsiRegime => "rsi-regime",
            Self::BuyHold => "buy-hold",
            Self::All => "all",
        }
    }

    /// Parses a `--strategy` value, case-insensitively, accepting the
    /// aliases `ma-crossover`, `rsi_regime`, `buy-and-hold`, `benchmark`.
    pub fn parse(raw: &str) -> Result<Self, CmpArgsError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ma" | "ma-crossover" => Ok(Self::Ma),
            "rsi" => Ok(Self::Rsi),
            "rsi-regime" | "rsi_regime" => Ok(Self::RsiRegime),
            "buy-hold" | "buy-and-hold" | "buy_hold" | "benchmark" => Ok(Self::BuyHold),
            "all" => Ok(Self::All),
            _ => Err(CmpArgsError::InvalidStrategy {
                value: raw.to_string(),
            }),
        }
    }

    /// Concrete families to run, expanding `all` in report order.
    pub fn selected(&self) -> Vec<CmpStrategy> {
        match self {
            Self::All => vec![Self::Ma, Self::Rsi, Self::RsiRegime, Self::BuyHold],
            single => vec![*single],
        }
    }

    /// Parameter combinations searched per training window. Buy-and-hold
    /// searches none; `all` totals 15 + 12 + 36 = 63 (multiple testing).
    pub fn combo_count(&self) -> u32 {
        match self {
            Self::Ma => 15,
            Self::Rsi => 12,
            Self::RsiRegime => 36,
            Self::BuyHold => 0,
            Self::All => 63,
        }
    }
}

/// Validated options for `strategy-compare`. Costs are bps per side;
/// `csv`/`folds` are output switches; `data` is a local CSV path.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpArgs {
    pub strategy: CmpStrategy,
    pub data: String,
    pub fee_bps: f64,
    pub slippage_bps: f64,
    pub csv: bool,
    pub folds: bool,
}

impl Default for CmpArgs {
    fn default() -> Self {
        Self {
            strategy: CmpStrategy::All,
            data: DEFAULT_DATA.to_string(),
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
            csv: false,
            folds: false,
        }
    }
}

impl CmpArgs {
    /// Builds validated arguments, applying the same checks as parsing.
    pub fn new(
        strategy: CmpStrategy,
        data: &str,
        fee_bps: f64,
        slippage_bps: f64,
        csv: bool,
        folds: bool,
    ) -> Result<Self, CmpArgsError> {
        Ok(Self {
            strategy,
            data: validate_data_path(data)?,
            fee_bps: validate_bps("--fee-bps", fee_bps)?,
            slippage_bps: validate_bps("--slippage-bps", slippage_bps)?,
            csv,
            folds,
        })
    }

    /// Parses options after `strategy-compare` (Step 5 defaults if absent).
    pub fn parse<I, S>(args: I) -> Result<Self, CmpArgsError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let tokens: Vec<String> = args.into_iter().map(|a| a.as_ref().to_string()).collect();
        let mut parsed = Self::default();
        let mut seen: Vec<&'static str> = Vec::new();
        let mut iter = tokens.iter();
        while let Some(token) = iter.next() {
            if token == "--" {
                if let Some(extra) = iter.next() {
                    return Err(CmpArgsError::UnexpectedPositional {
                        value: extra.clone(),
                    });
                }
                break;
            }
            if matches!(token.as_str(), "-h" | "--help") {
                return Err(CmpArgsError::HelpRequested);
            }
            let (flag, inline) = match token.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (token.as_str(), None),
            };
            let canonical: &'static str = match flag {
                "--strategy" => "--strategy",
                "--data" => "--data",
                "--fee-bps" => "--fee-bps",
                "--slippage-bps" => "--slippage-bps",
                "--csv" => "--csv",
                "--folds" => "--folds",
                _ if flag.starts_with('-') => {
                    return Err(CmpArgsError::UnknownFlag {
                        flag: flag.to_string(),
                    });
                }
                _ => {
                    return Err(CmpArgsError::UnexpectedPositional {
                        value: token.clone(),
                    });
                }
            };
            if seen.contains(&canonical) {
                return Err(CmpArgsError::DuplicateFlag { flag: canonical });
            }
            seen.push(canonical);
            if matches!(canonical, "--csv" | "--folds") {
                let value = parse_bool(canonical, inline.as_deref())?;
                if canonical == "--csv" {
                    parsed.csv = value;
                } else {
                    parsed.folds = value;
                }
                continue;
            }
            let value = match inline {
                Some(value) if !value.is_empty() => value,
                Some(_) => return Err(CmpArgsError::MissingValue { flag: canonical }),
                None => match iter.next() {
                    Some(next) if !next.starts_with("--") => next.clone(),
                    _ => return Err(CmpArgsError::MissingValue { flag: canonical }),
                },
            };
            match canonical {
                "--strategy" => parsed.strategy = CmpStrategy::parse(&value)?,
                "--data" => parsed.data = validate_data_path(&value)?,
                "--fee-bps" => parsed.fee_bps = parse_bps(canonical, &value)?,
                _ => parsed.slippage_bps = parse_bps(canonical, &value)?,
            }
        }
        Ok(parsed)
    }

    /// Combined cost per side (fee + slippage), in basis points.
    pub fn cost_bps_per_side(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }

    /// Combined cost per side as a fraction (15 bps becomes `0.0015`).
    pub fn cost_fraction_per_side(&self) -> f64 {
        self.cost_bps_per_side() / BPS_DENOMINATOR
    }
}

/// Validates a recorded-data path and returns it trimmed. Only local
/// paths: empty values, control characters, and URLs are rejected so
/// the comparison can never silently fetch live data.
pub fn validate_data_path(path: &str) -> Result<String, CmpArgsError> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) || trimmed.contains("://") {
        return Err(CmpArgsError::InvalidDataPath {
            value: path.to_string(),
        });
    }
    Ok(trimmed.to_string())
}

fn parse_bool(flag: &'static str, inline: Option<&str>) -> Result<bool, CmpArgsError> {
    match inline {
        None | Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(value) => Err(CmpArgsError::InvalidValue {
            flag,
            value: value.to_string(),
            requirement: "true or false (or no value)",
        }),
    }
}

fn parse_bps(flag: &'static str, raw: &str) -> Result<f64, CmpArgsError> {
    match raw.trim().parse::<f64>() {
        Ok(value) => validate_bps(flag, value),
        Err(_) => Err(CmpArgsError::InvalidNumber {
            flag,
            value: raw.to_string(),
        }),
    }
}

fn validate_bps(flag: &'static str, value: f64) -> Result<f64, CmpArgsError> {
    if value.is_finite() && (0.0..=MAX_COST_BPS).contains(&value) {
        Ok(value)
    } else {
        Err(CmpArgsError::OutOfRange {
            flag,
            value: value.to_string(),
            requirement: "a finite number between 0 and 1000",
        })
    }
}

/// Why strategy-compare argument parsing or validation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CmpArgsError {
    HelpRequested,
    UnknownFlag {
        flag: String,
    },
    DuplicateFlag {
        flag: &'static str,
    },
    MissingValue {
        flag: &'static str,
    },
    InvalidStrategy {
        value: String,
    },
    InvalidValue {
        flag: &'static str,
        value: String,
        requirement: &'static str,
    },
    InvalidNumber {
        flag: &'static str,
        value: String,
    },
    OutOfRange {
        flag: &'static str,
        value: String,
        requirement: &'static str,
    },
    InvalidDataPath {
        value: String,
    },
    UnexpectedPositional {
        value: String,
    },
}

impl fmt::Display for CmpArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HelpRequested => write!(f, "{USAGE}"),
            Self::UnknownFlag { flag } => write!(f, "unknown flag '{flag}'\n{USAGE}"),
            Self::DuplicateFlag { flag } => write!(f, "flag '{flag}' given more than once"),
            Self::MissingValue { flag } => write!(f, "flag '{flag}' needs a value\n{USAGE}"),
            Self::InvalidStrategy { value } => write!(
                f,
                "unknown --strategy '{value}' (expected ma|rsi|rsi-regime|buy-hold|all)"
            ),
            Self::InvalidValue {
                flag,
                value,
                requirement,
            } => write!(f, "flag '{flag}': '{value}' must be {requirement}"),
            Self::InvalidNumber { flag, value } => write!(f, "invalid number '{value}' for {flag}"),
            Self::OutOfRange {
                flag,
                value,
                requirement,
            } => write!(f, "flag '{flag}': '{value}' must be {requirement}"),
            Self::InvalidDataPath { value } => write!(f, "--data must be local, got '{value}'"),
            Self::UnexpectedPositional { value } => write!(f, "unexpected '{value}'\n{USAGE}"),
        }
    }
}

impl std::error::Error for CmpArgsError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<CmpArgs, CmpArgsError> {
        CmpArgs::parse(args.iter().copied())
    }

    #[test]
    fn defaults_match_step5_spec() {
        let args = parse(&[]).expect("empty args parse");
        assert_eq!(args.strategy, CmpStrategy::All);
        assert_eq!(args.data, DEFAULT_DATA);
        assert!((args.cost_bps_per_side() - 15.0).abs() < f64::EPSILON);
        assert!((args.cost_fraction_per_side() - 0.0015).abs() < 1e-12);
        assert!(!args.csv && !args.folds);
        assert_eq!(args, CmpArgs::default());
    }

    #[test]
    fn parses_each_strategy_and_aliases() {
        for (raw, expected) in [
            ("ma", CmpStrategy::Ma),
            ("rsi", CmpStrategy::Rsi),
            ("rsi-regime", CmpStrategy::RsiRegime),
            ("buy-hold", CmpStrategy::BuyHold),
            ("all", CmpStrategy::All),
            ("RSI-REGIME", CmpStrategy::RsiRegime),
            ("benchmark", CmpStrategy::BuyHold),
        ] {
            assert_eq!(
                parse(&["--strategy", raw]).expect("parses").strategy,
                expected
            );
            assert_eq!(CmpStrategy::parse(expected.label()), Ok(expected));
        }
        assert!(matches!(
            parse(&["--strategy", "macd"]),
            Err(CmpArgsError::InvalidStrategy { .. })
        ));
    }

    #[test]
    fn parses_space_equals_and_boolean_forms() {
        let args = parse(&[
            "--strategy=rsi-regime",
            "--data",
            "data/custom.csv",
            "--fee-bps",
            "7.5",
            "--slippage-bps=2.25",
            "--csv",
            "--folds=true",
        ])
        .expect("valid args parse");
        assert_eq!(args.strategy, CmpStrategy::RsiRegime);
        assert_eq!(args.data, "data/custom.csv");
        assert!((args.cost_bps_per_side() - 9.75).abs() < f64::EPSILON);
        assert!(args.csv && args.folds);
        assert!(!parse(&["--csv=false"]).expect("false parses").csv);
        assert!(matches!(
            parse(&["--csv=yes"]),
            Err(CmpArgsError::InvalidValue { .. })
        ));
    }

    #[test]
    fn selection_expansion_and_combo_counts() {
        let labels: Vec<&str> = CmpStrategy::All
            .selected()
            .iter()
            .map(|s| s.label())
            .collect();
        assert_eq!(labels, ["ma", "rsi", "rsi-regime", "buy-hold"]);
        assert_eq!(CmpStrategy::Rsi.selected(), vec![CmpStrategy::Rsi]);
        assert_eq!(CmpStrategy::Ma.combo_count(), 15);
        assert_eq!(CmpStrategy::Rsi.combo_count(), 12);
        assert_eq!(CmpStrategy::RsiRegime.combo_count(), 36);
        assert_eq!(CmpStrategy::BuyHold.combo_count(), 0);
        assert_eq!(CmpStrategy::All.combo_count(), 63);
    }

    #[test]
    fn rejects_unknown_duplicate_and_positional() {
        assert!(matches!(
            parse(&["--live"]),
            Err(CmpArgsError::UnknownFlag { .. })
        ));
        assert!(matches!(
            parse(&["--csv", "--csv"]),
            Err(CmpArgsError::DuplicateFlag { .. })
        ));
        assert!(matches!(
            parse(&["--fee-bps", "1", "--fee-bps=2"]),
            Err(CmpArgsError::DuplicateFlag { .. })
        ));
        assert!(matches!(
            parse(&["btcusdt"]),
            Err(CmpArgsError::UnexpectedPositional { .. })
        ));
        assert!(parse(&["--"]).is_ok());
        assert!(matches!(
            parse(&["--", "extra"]),
            Err(CmpArgsError::UnexpectedPositional { .. })
        ));
    }

    #[test]
    fn rejects_missing_and_invalid_values() {
        for bad in [
            vec!["--strategy"],
            vec!["--data="],
            vec!["--fee-bps", "--csv"],
        ] {
            assert!(
                matches!(parse(&bad), Err(CmpArgsError::MissingValue { .. })),
                "expected missing value for {bad:?}"
            );
        }
        assert!(matches!(
            parse(&["--fee-bps", "ten"]),
            Err(CmpArgsError::InvalidNumber { .. })
        ));
        assert!(matches!(
            parse(&["--data", "https://example.invalid/x.csv"]),
            Err(CmpArgsError::InvalidDataPath { .. })
        ));
        assert!(validate_data_path("  ").is_err());
        assert_eq!(
            validate_data_path(" data/x.csv ").expect("trimmed"),
            "data/x.csv"
        );
    }

    #[test]
    fn rejects_out_of_range_costs() {
        for bad in [
            vec!["--fee-bps", "-1"],
            vec!["--slippage-bps", "1000.1"],
            vec!["--fee-bps", "NaN"],
            vec!["--slippage-bps", "inf"],
        ] {
            assert!(
                matches!(parse(&bad), Err(CmpArgsError::OutOfRange { .. })),
                "expected out-of-range for {bad:?}"
            );
        }
        assert!(parse(&["--fee-bps", "0", "--slippage-bps", "0"]).is_ok());
        assert!(CmpArgs::new(CmpStrategy::Ma, "x.csv", f64::NAN, 5.0, false, false).is_err());
    }

    #[test]
    fn help_and_error_messages() {
        assert_eq!(parse(&["--help"]), Err(CmpArgsError::HelpRequested));
        assert_eq!(parse(&["-h"]), Err(CmpArgsError::HelpRequested));
        assert!(USAGE.contains("strategy-compare"));
        let err = parse(&["--strategy", "macd"]).expect_err("bad strategy");
        assert!(err.to_string().contains("ma|rsi|rsi-regime"));
        let args = CmpArgs::new(CmpStrategy::Rsi, "data/x.csv", 10.0, 5.0, true, false)
            .expect("valid args");
        assert!(args.csv && !args.folds);
    }
}
