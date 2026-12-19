//! Fee and slippage basis-point parsing for Step 5 backtest commands.
//!
//! Costs are expressed in basis points (bps) per side: 1 bp is 0.01%, so
//! the default 10 bps fee plus 5 bps slippage costs 15 bps on entry and
//! another 15 bps on exit. This module only parses and validates those
//! inputs; it places no orders and makes no claim about profitability.
//! Execution elsewhere stays Binance Spot testnet-only.

use std::fmt;

/// Default fee charged per side, in basis points.
pub const DEFAULT_FEE_BPS: f64 = 10.0;
/// Default slippage assumed per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;
/// Smallest accepted fee or slippage value, in basis points.
pub const MIN_COST_BPS: f64 = 0.0;
/// Largest accepted fee per side (200 bps = 2%); higher values are
/// almost certainly a percent-vs-bps unit mistake, so they are rejected.
pub const MAX_FEE_BPS: f64 = 200.0;
/// Largest accepted slippage per side (500 bps = 5%), wider than the fee
/// bound to allow stress-testing illiquid fills.
pub const MAX_SLIPPAGE_BPS: f64 = 500.0;
/// Largest accepted sensitivity level, in basis points per side.
pub const MAX_SENSITIVITY_BPS: f64 = 100.0;
/// Sensitivity levels swept by the Step 5 walk-forward comparison (bps/side).
pub const SENSITIVITY_LEVELS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Help text describing the cost flags accepted by [`parse_cost_args`].
pub const COST_FLAGS_HELP: &str = "\
  --fee-bps <bps>        Fee per side in basis points (default 10, range 0..=200)
  --slippage-bps <bps>   Slippage per side in basis points (default 5, range 0..=500)
                         Values may carry a 'bps' suffix (10bps) or be given
                         as a percent (0.10% = 10 bps). Aliases: --fee,
                         --slippage. The --flag=value form is also accepted.";

/// Validated per-side trading costs, in basis points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostParams {
    /// Fee charged on each side of a trade, in basis points.
    pub fee_bps: f64,
    /// Slippage assumed on each side of a trade, in basis points.
    pub slippage_bps: f64,
}

impl CostParams {
    /// Creates cost parameters after validating both values.
    pub fn new(fee_bps: f64, slippage_bps: f64) -> Result<Self, CostParseError> {
        Ok(Self {
            fee_bps: validate_fee_bps(fee_bps)?,
            slippage_bps: validate_slippage_bps(slippage_bps)?,
        })
    }

    /// The Step 5 defaults: 10 bps fee and 5 bps slippage per side.
    pub fn defaults() -> Self {
        Self {
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
        }
    }

    /// Combined fee plus slippage charged on one side, in basis points.
    pub fn per_side_bps(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }

    /// Combined cost of a full round trip (entry plus exit), in bps.
    pub fn round_trip_bps(&self) -> f64 {
        2.0 * self.per_side_bps()
    }

    /// Per-side cost as a fraction of notional (15 bps becomes 0.0015).
    pub fn per_side_fraction(&self) -> f64 {
        bps_to_fraction(self.per_side_bps())
    }
}

impl Default for CostParams {
    fn default() -> Self {
        Self::defaults()
    }
}

/// Why a cost value or cost flag could not be accepted.
#[derive(Debug, Clone, PartialEq)]
pub enum CostParseError {
    /// The value was empty or only whitespace.
    Empty {
        field: &'static str,
    },
    /// The value was not a number.
    InvalidNumber {
        field: &'static str,
        input: String,
    },
    /// The value parsed but was NaN or infinite.
    NonFinite {
        field: &'static str,
        input: String,
    },
    /// The value was below the accepted minimum of 0 bps.
    Negative {
        field: &'static str,
        value_bps: f64,
    },
    /// The value exceeded the accepted maximum for its field.
    TooLarge {
        field: &'static str,
        value_bps: f64,
        max_bps: f64,
    },
    /// A flag that is not a recognised cost flag was supplied.
    UnknownFlag {
        flag: String,
    },
    /// A cost flag was supplied without a following value.
    MissingValue {
        flag: String,
    },
    /// The same cost flag was supplied more than once.
    DuplicateFlag {
        field: &'static str,
    },
    /// A sensitivity list contained the same level twice.
    DuplicateSensitivity {
        value_bps: f64,
    },
}

impl fmt::Display for CostParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { field } => write!(f, "{field} value is empty"),
            Self::InvalidNumber { field, input } => {
                write!(f, "{field} value {input:?} is not a number")
            }
            Self::NonFinite { field, input } => {
                write!(f, "{field} value {input:?} is not finite")
            }
            Self::Negative { field, value_bps } => {
                write!(f, "{field} must be at least 0 bps, got {value_bps} bps")
            }
            Self::TooLarge {
                field,
                value_bps,
                max_bps,
            } => write!(
                f,
                "{field} must be at most {max_bps} bps, got {value_bps} bps"
            ),
            Self::UnknownFlag { flag } => write!(f, "unknown cost flag {flag:?}"),
            Self::MissingValue { flag } => write!(f, "flag {flag} requires a value"),
            Self::DuplicateFlag { field } => write!(f, "{field} flag given more than once"),
            Self::DuplicateSensitivity { value_bps } => {
                write!(f, "sensitivity level {value_bps} bps given more than once")
            }
        }
    }
}

impl std::error::Error for CostParseError {}

/// Converts basis points to a fraction of notional (100 bps = 0.01).
pub fn bps_to_fraction(bps: f64) -> f64 {
    bps / 10_000.0
}

/// Converts basis points to percent (100 bps = 1.0).
pub fn bps_to_percent(bps: f64) -> f64 {
    bps / 100.0
}

/// Converts a percent value to basis points (1.0% = 100 bps).
pub fn percent_to_bps(percent: f64) -> f64 {
    percent * 100.0
}

/// Returns `true` if `bps` is one of the standard sensitivity levels.
pub fn is_sensitivity_level(bps: f64) -> bool {
    SENSITIVITY_LEVELS_BPS
        .iter()
        .any(|level| (level - bps).abs() < 1e-9)
}

fn check_range(field: &'static str, value_bps: f64, max_bps: f64) -> Result<f64, CostParseError> {
    if !value_bps.is_finite() {
        return Err(CostParseError::NonFinite {
            field,
            input: value_bps.to_string(),
        });
    }
    if value_bps < MIN_COST_BPS {
        return Err(CostParseError::Negative { field, value_bps });
    }
    if value_bps > max_bps {
        return Err(CostParseError::TooLarge {
            field,
            value_bps,
            max_bps,
        });
    }
    Ok(value_bps)
}

/// Validates a fee value in bps, returning it unchanged when in range.
pub fn validate_fee_bps(fee_bps: f64) -> Result<f64, CostParseError> {
    check_range("fee", fee_bps, MAX_FEE_BPS)
}

/// Validates a slippage value in bps, returning it unchanged when in range.
pub fn validate_slippage_bps(slippage_bps: f64) -> Result<f64, CostParseError> {
    check_range("slippage", slippage_bps, MAX_SLIPPAGE_BPS)
}

/// Validates both fields of a literally-constructed [`CostParams`].
pub fn validate_cost_params(params: &CostParams) -> Result<CostParams, CostParseError> {
    CostParams::new(params.fee_bps, params.slippage_bps)
}

fn parse_bps_text(field: &'static str, raw: &str, max_bps: f64) -> Result<f64, CostParseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CostParseError::Empty { field });
    }
    // Accept "10", "10bps", "10 bps" and "0.10%" (percent converts to bps).
    // ASCII-lowercasing preserves byte length, so slicing `trimmed` at the
    // stripped length is on a char boundary (the suffix itself is ASCII).
    let lowered = trimmed.to_ascii_lowercase();
    let (number_text, is_percent) = if let Some(stripped) = trimmed.strip_suffix('%') {
        (stripped.trim_end(), true)
    } else if let Some(stripped) = lowered.strip_suffix("bps") {
        (trimmed[..stripped.len()].trim_end(), false)
    } else {
        (trimmed, false)
    };
    if number_text.is_empty() {
        return Err(CostParseError::Empty { field });
    }
    let parsed: f64 = number_text
        .parse()
        .map_err(|_| CostParseError::InvalidNumber {
            field,
            input: raw.to_string(),
        })?;
    if !parsed.is_finite() {
        return Err(CostParseError::NonFinite {
            field,
            input: raw.to_string(),
        });
    }
    let value_bps = if is_percent {
        percent_to_bps(parsed)
    } else {
        parsed
    };
    check_range(field, value_bps, max_bps)
}

/// Parses and validates a fee value such as `"10"`, `"10bps"` or `"0.10%"`.
pub fn parse_fee_bps(raw: &str) -> Result<f64, CostParseError> {
    parse_bps_text("fee", raw, MAX_FEE_BPS)
}

/// Parses and validates a slippage value such as `"5"`, `"5bps"` or `"0.05%"`.
pub fn parse_slippage_bps(raw: &str) -> Result<f64, CostParseError> {
    parse_bps_text("slippage", raw, MAX_SLIPPAGE_BPS)
}

/// Parses a comma-separated sensitivity list such as `"0,5,10,15,20"`.
/// Each level must be within `0..=MAX_SENSITIVITY_BPS` and unique; order
/// is preserved and an empty list is an error.
pub fn parse_sensitivity_levels(raw: &str) -> Result<Vec<f64>, CostParseError> {
    if raw.trim().is_empty() {
        return Err(CostParseError::Empty {
            field: "sensitivity",
        });
    }
    let mut levels: Vec<f64> = Vec::new();
    for part in raw.split(',') {
        let level = parse_bps_text("sensitivity", part, MAX_SENSITIVITY_BPS)?;
        if levels.iter().any(|seen| (seen - level).abs() < 1e-9) {
            return Err(CostParseError::DuplicateSensitivity { value_bps: level });
        }
        levels.push(level);
    }
    Ok(levels)
}

/// Parses `--fee-bps` / `--slippage-bps` flags (aliases `--fee` /
/// `--slippage`) from `args`, as `--flag value` or `--flag=value`.
/// Absent flags use the defaults; unknown, missing-value and repeated
/// flags are errors so a typo cannot silently change the cost model.
pub fn parse_cost_args(args: &[&str]) -> Result<CostParams, CostParseError> {
    let mut fee_bps: Option<f64> = None;
    let mut slippage_bps: Option<f64> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index];
        let (flag, inline_value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (arg, None),
        };
        let field = match flag {
            "--fee-bps" | "--fee" => "fee",
            "--slippage-bps" | "--slippage" => "slippage",
            _ => {
                return Err(CostParseError::UnknownFlag {
                    flag: arg.to_string(),
                });
            }
        };
        let slot = if field == "fee" {
            &mut fee_bps
        } else {
            &mut slippage_bps
        };
        if slot.is_some() {
            return Err(CostParseError::DuplicateFlag { field });
        }
        let value_text = match inline_value {
            Some(value) => value,
            None => {
                index += 1;
                match args.get(index) {
                    Some(value) => value,
                    None => {
                        return Err(CostParseError::MissingValue {
                            flag: flag.to_string(),
                        });
                    }
                }
            }
        };
        let parsed = if field == "fee" {
            parse_fee_bps(value_text)?
        } else {
            parse_slippage_bps(value_text)?
        };
        *slot = Some(parsed);
        index += 1;
    }
    CostParams::new(
        fee_bps.unwrap_or(DEFAULT_FEE_BPS),
        slippage_bps.unwrap_or(DEFAULT_SLIPPAGE_BPS),
    )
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
    fn defaults_are_step5_costs() {
        let params = parse_cost_args(&[]).expect("no flags uses defaults");
        assert_close(params.fee_bps, 10.0);
        assert_close(params.slippage_bps, 5.0);
        assert_close(params.per_side_bps(), 15.0);
        assert_close(params.round_trip_bps(), 30.0);
        assert_close(params.per_side_fraction(), 0.0015);
        assert_close(bps_to_percent(100.0), 1.0);
        assert_close(percent_to_bps(0.1), 10.0);
        assert!(validate_cost_params(&params).is_ok());
    }

    #[test]
    fn parses_space_and_equals_forms() {
        let params = parse_cost_args(&["--fee-bps", "12.5", "--slippage-bps=7"])
            .expect("both flag forms parse");
        assert_close(params.fee_bps, 12.5);
        assert_close(params.slippage_bps, 7.0);
    }

    #[test]
    fn parses_aliases_and_suffixes() {
        let params =
            parse_cost_args(&["--fee", "10bps", "--slippage", "0.05%"]).expect("aliases parse");
        assert_close(params.fee_bps, 10.0);
        assert_close(params.slippage_bps, 5.0);
        assert_close(parse_fee_bps(" 10 bps ").expect("spaced suffix"), 10.0);
    }

    #[test]
    fn rejects_negative_nonfinite_and_oversized_values() {
        assert!(matches!(
            parse_fee_bps("-1"),
            Err(CostParseError::Negative { .. })
        ));
        assert!(matches!(
            parse_fee_bps("NaN"),
            Err(CostParseError::NonFinite { .. })
        ));
        assert!(matches!(
            parse_slippage_bps("inf"),
            Err(CostParseError::NonFinite { .. })
        ));
        assert!(matches!(
            parse_fee_bps("201"),
            Err(CostParseError::TooLarge { .. })
        ));
        // Slippage has the wider stress-test bound, but it is still bounded.
        assert_close(parse_slippage_bps("500").expect("at slippage max"), 500.0);
        assert!(parse_slippage_bps("500.1").is_err());
    }

    #[test]
    fn rejects_empty_and_non_numeric_values() {
        assert!(matches!(
            parse_fee_bps("  "),
            Err(CostParseError::Empty { .. })
        ));
        assert!(matches!(
            parse_fee_bps("ten"),
            Err(CostParseError::InvalidNumber { .. })
        ));
        assert!(parse_cost_args(&["--fee-bps="]).is_err());
    }

    #[test]
    fn rejects_unknown_missing_and_duplicate_flags() {
        assert!(matches!(
            parse_cost_args(&["--fees", "10"]),
            Err(CostParseError::UnknownFlag { .. })
        ));
        assert!(matches!(
            parse_cost_args(&["--fee-bps"]),
            Err(CostParseError::MissingValue { .. })
        ));
        assert!(matches!(
            parse_cost_args(&["--fee-bps", "10", "--fee", "11"]),
            Err(CostParseError::DuplicateFlag { field: "fee" })
        ));
    }

    #[test]
    fn sensitivity_levels_parse_and_validate() {
        let levels = parse_sensitivity_levels("0,5,10,15,20").expect("standard sweep parses");
        assert_eq!(levels.len(), SENSITIVITY_LEVELS_BPS.len());
        for (actual, expected) in levels.iter().zip(SENSITIVITY_LEVELS_BPS.iter()) {
            assert_close(*actual, *expected);
        }
        assert!(is_sensitivity_level(15.0));
        assert!(!is_sensitivity_level(12.0));
        assert!(parse_sensitivity_levels("").is_err());
        assert!(matches!(
            parse_sensitivity_levels("5,5"),
            Err(CostParseError::DuplicateSensitivity { .. })
        ));
        assert!(parse_sensitivity_levels("0,101").is_err());
    }
}
