//! Cost-sensitivity flag parsing for walk-forward backtests.
//!
//! Step 4 reports out-of-sample results across assumed total costs
//! per side (fees plus slippage). Defaults are [`DEFAULT_LEVELS_BPS`]
//! (0/5/10/15/20 bps), bracketing the 15 bps default (10 + 5). This
//! module only parses the list; it claims nothing about performance.

use std::fmt;

/// Flag that sets the levels, e.g. `--sensitivity-bps 0,5,10,15,20`.
pub const SENSITIVITY_FLAG: &str = "--sensitivity-bps";
/// Short alias for [`SENSITIVITY_FLAG`].
pub const SENSITIVITY_ALIAS: &str = "--sensitivity";
/// Default total-cost-per-side levels, in basis points.
pub const DEFAULT_LEVELS_BPS: [u32; 5] = [0, 5, 10, 15, 20];
/// Largest accepted level: 500 bps (5%/side); beyond that the input
/// is almost certainly a typo (e.g. percent typed as bps).
pub const MAX_LEVEL_BPS: u32 = 500;
/// Most levels accepted in one list, bounding report size.
pub const MAX_LEVELS: usize = 16;

/// A validated, ascending, duplicate-free list of cost levels.
/// Construct via [`SensitivityArgs::new`], [`SensitivityArgs::parse_list`],
/// or [`SensitivityArgs::parse_args`] to guarantee the invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensitivityArgs {
    /// Total cost per side per level (bps), sorted, no duplicates.
    pub levels_bps: Vec<u32>,
}

impl Default for SensitivityArgs {
    fn default() -> Self {
        Self {
            levels_bps: DEFAULT_LEVELS_BPS.to_vec(),
        }
    }
}

/// Why a sensitivity level list was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SensitivityArgsError {
    /// The list text was empty or only whitespace.
    EmptyList,
    /// An entry was not a plain non-negative integer.
    NotANumber { token: String },
    /// An entry exceeded [`MAX_LEVEL_BPS`] (saturates on overflow).
    LevelTooLarge { value: u32 },
    /// The same level appeared more than once.
    DuplicateLevel { value: u32 },
    /// More than [`MAX_LEVELS`] entries were supplied.
    TooManyLevels { count: usize },
    /// The flag was given without a following value.
    MissingValue { flag: String },
    /// The flag was given more than once.
    DuplicateFlag,
    /// An argument was not a recognised sensitivity flag.
    UnknownArgument { argument: String },
}

impl fmt::Display for SensitivityArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyList => write!(
                f,
                "sensitivity list is empty; expected e.g. {SENSITIVITY_FLAG} 0,5,10,15,20"
            ),
            Self::NotANumber { token } => {
                write!(
                    f,
                    "sensitivity level {token:?} is not a plain integer (bps)"
                )
            }
            Self::LevelTooLarge { value } => write!(
                f,
                "sensitivity level {value} bps exceeds the maximum of {MAX_LEVEL_BPS} bps"
            ),
            Self::DuplicateLevel { value } => {
                write!(f, "sensitivity level {value} bps appears more than once")
            }
            Self::TooManyLevels { count } => {
                write!(
                    f,
                    "{count} sensitivity levels exceed the maximum of {MAX_LEVELS}"
                )
            }
            Self::MissingValue { flag } => {
                write!(f, "flag {flag} needs a value, e.g. {flag} 0,5,10,15,20")
            }
            Self::DuplicateFlag => write!(f, "{SENSITIVITY_FLAG} was given more than once"),
            Self::UnknownArgument { argument } => {
                write!(f, "unrecognised sensitivity argument {argument:?}")
            }
        }
    }
}

impl std::error::Error for SensitivityArgsError {}

/// Result alias for sensitivity argument parsing.
pub type SensitivityArgsResult<T> = Result<T, SensitivityArgsError>;

impl SensitivityArgs {
    /// Builds validated levels from numbers, sorting ascending.
    pub fn new(mut levels_bps: Vec<u32>) -> SensitivityArgsResult<Self> {
        if levels_bps.is_empty() {
            return Err(SensitivityArgsError::EmptyList);
        }
        if levels_bps.len() > MAX_LEVELS {
            return Err(SensitivityArgsError::TooManyLevels {
                count: levels_bps.len(),
            });
        }
        for &value in &levels_bps {
            if value > MAX_LEVEL_BPS {
                return Err(SensitivityArgsError::LevelTooLarge { value });
            }
        }
        levels_bps.sort_unstable();
        for pair in levels_bps.windows(2) {
            if pair[0] == pair[1] {
                return Err(SensitivityArgsError::DuplicateLevel { value: pair[0] });
            }
        }
        Ok(Self { levels_bps })
    }

    /// Whether these are exactly the default levels.
    pub fn is_default(&self) -> bool {
        self.levels_bps == DEFAULT_LEVELS_BPS
    }

    /// Parses a comma-separated list such as `"0,5,10,15,20"`.
    /// Whitespace is ignored and entries may be in any order (the
    /// result is sorted). Signs, fractions, percent signs, empty
    /// entries, and duplicates are rejected, not reinterpreted.
    pub fn parse_list(text: &str) -> SensitivityArgsResult<Self> {
        if text.trim().is_empty() {
            return Err(SensitivityArgsError::EmptyList);
        }
        let mut levels = Vec::new();
        for entry in text.split(',') {
            levels.push(parse_level(entry)?);
        }
        Self::new(levels)
    }

    /// Parses sensitivity flags from an argument list: spaced or
    /// `--flag=value`, plus the `--sensitivity` alias. An empty list
    /// yields the defaults; any other argument is an error, so
    /// callers mixing flags should extract these first.
    pub fn parse_args(args: &[String]) -> SensitivityArgsResult<Self> {
        let mut parsed: Option<Self> = None;
        let mut index = 0usize;
        while index < args.len() {
            let argument = &args[index];
            let (flag, inline) = match argument.split_once('=') {
                Some((flag, value)) => (flag, Some(value)),
                None => (argument.as_str(), None),
            };
            if flag != SENSITIVITY_FLAG && flag != SENSITIVITY_ALIAS {
                return Err(SensitivityArgsError::UnknownArgument {
                    argument: argument.clone(),
                });
            }
            if parsed.is_some() {
                return Err(SensitivityArgsError::DuplicateFlag);
            }
            let value = match inline {
                Some(value) => value.to_string(),
                None => match args.get(index + 1) {
                    Some(next) if !next.starts_with("--") => {
                        index += 1;
                        next.clone()
                    }
                    _ => {
                        return Err(SensitivityArgsError::MissingValue {
                            flag: flag.to_string(),
                        });
                    }
                },
            };
            parsed = Some(Self::parse_list(&value)?);
            index += 1;
        }
        Ok(parsed.unwrap_or_default())
    }

    /// Lowest (cheapest) level, in basis points.
    pub fn min_bps(&self) -> u32 {
        self.levels_bps.first().copied().unwrap_or(0)
    }

    /// Highest (most expensive) level, in basis points.
    pub fn max_bps(&self) -> u32 {
        self.levels_bps.last().copied().unwrap_or(0)
    }

    /// Whether `bps` is one of the levels.
    pub fn contains(&self, bps: u32) -> bool {
        self.levels_bps.binary_search(&bps).is_ok()
    }

    /// Levels as per-side cost fractions (bps / 10,000), in order.
    pub fn fractions(&self) -> Vec<f64> {
        self.levels_bps
            .iter()
            .map(|&bps| f64::from(bps) / 10_000.0)
            .collect()
    }

    /// Canonical comma-separated text, e.g. `"0,5,10,15,20"`.
    pub fn to_list_string(&self) -> String {
        self.levels_bps
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Renders back as canonical CLI flags.
    pub fn to_args(&self) -> Vec<String> {
        vec![SENSITIVITY_FLAG.to_string(), self.to_list_string()]
    }
}

impl fmt::Display for SensitivityArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_list_string())
    }
}

/// Parses one level entry: ASCII digits only, range-checked.
pub fn parse_level(token: &str) -> SensitivityArgsResult<u32> {
    let trimmed = token.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(SensitivityArgsError::NotANumber {
            token: token.to_string(),
        });
    }
    let mut value: u32 = 0;
    for byte in trimmed.bytes() {
        let digit = u32::from(byte - b'0');
        value = match value
            .checked_mul(10)
            .and_then(|scaled| scaled.checked_add(digit))
        {
            Some(next) => next,
            None => return Err(SensitivityArgsError::LevelTooLarge { value: u32::MAX }),
        };
    }
    if value > MAX_LEVEL_BPS {
        return Err(SensitivityArgsError::LevelTooLarge { value });
    }
    Ok(value)
}

/// Help lines describing the sensitivity flag and defaults.
pub fn sensitivity_help_lines() -> Vec<String> {
    vec![
        format!("{SENSITIVITY_FLAG} <bps,...> total cost/side levels (default 0,5,10,15,20)"),
        format!("levels are integers 0..={MAX_LEVEL_BPS} bps, at most {MAX_LEVELS}, no duplicates"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn defaults_match_step4_levels() {
        let parsed = SensitivityArgs::default();
        assert_eq!(parsed.levels_bps, vec![0, 5, 10, 15, 20]);
        assert!(parsed.is_default());
        assert_eq!(parsed.to_list_string(), "0,5,10,15,20");
        assert_eq!((parsed.min_bps(), parsed.max_bps()), (0, 20));
        assert!(parsed.contains(15) && !parsed.contains(7));
    }

    #[test]
    fn parse_list_sorts_and_trims() {
        let parsed = SensitivityArgs::parse_list(" 20, 0 ,10,5 ").expect("valid list");
        assert_eq!(parsed.levels_bps, vec![0, 5, 10, 20]);
        assert!(!parsed.is_default());
        assert_eq!(
            SensitivityArgs::parse_list("15").expect("one").levels_bps,
            vec![15]
        );
        assert_eq!(parse_level(" 007 "), Ok(7));
    }

    #[test]
    fn parse_list_rejects_malformed_entries() {
        for text in [
            "", "  ", "0,,5", "0,5,", "-5", "+5", "5.0", "5%", "five", "1e2",
        ] {
            assert!(SensitivityArgs::parse_list(text).is_err(), "input {text:?}");
        }
        assert_eq!(
            SensitivityArgs::parse_list(""),
            Err(SensitivityArgsError::EmptyList)
        );
    }

    #[test]
    fn bounds_duplicates_and_count_are_enforced() {
        assert_eq!(
            SensitivityArgs::parse_list("0,501"),
            Err(SensitivityArgsError::LevelTooLarge { value: 501 })
        );
        assert_eq!(
            SensitivityArgs::parse_list("99999999999999999999"),
            Err(SensitivityArgsError::LevelTooLarge { value: u32::MAX })
        );
        assert!(SensitivityArgs::parse_list("500").is_ok());
        assert_eq!(
            SensitivityArgs::parse_list("10,5,10"),
            Err(SensitivityArgsError::DuplicateLevel { value: 10 })
        );
        let many: Vec<u32> = (0..=MAX_LEVELS as u32).collect();
        assert_eq!(
            SensitivityArgs::new(many),
            Err(SensitivityArgsError::TooManyLevels {
                count: MAX_LEVELS + 1
            })
        );
        assert_eq!(
            SensitivityArgs::new(Vec::new()),
            Err(SensitivityArgsError::EmptyList)
        );
    }

    #[test]
    fn parse_args_forms_and_defaults() {
        assert_eq!(
            SensitivityArgs::parse_args(&[]),
            Ok(SensitivityArgs::default())
        );
        let spaced = SensitivityArgs::parse_args(&args(&["--sensitivity-bps", "0,15,30"]));
        assert_eq!(spaced.expect("spaced").levels_bps, vec![0, 15, 30]);
        let inline = SensitivityArgs::parse_args(&args(&["--sensitivity=5,10"]));
        assert_eq!(inline.expect("inline alias").levels_bps, vec![5, 10]);
    }

    #[test]
    fn parse_args_rejects_bad_flag_use() {
        assert_eq!(
            SensitivityArgs::parse_args(&args(&["--sensitivity-bps"])),
            Err(SensitivityArgsError::MissingValue {
                flag: "--sensitivity-bps".to_string()
            })
        );
        assert!(SensitivityArgs::parse_args(&args(&["--sensitivity", "--fast", "9"])).is_err());
        assert_eq!(
            SensitivityArgs::parse_args(&args(&["--sensitivity-bps", "0,5", "--sensitivity=10"])),
            Err(SensitivityArgsError::DuplicateFlag)
        );
        assert!(SensitivityArgs::parse_args(&args(&["--fees-bps", "10"])).is_err());
    }

    #[test]
    fn fractions_and_round_trip() {
        let parsed = SensitivityArgs::default();
        let fractions = parsed.fractions();
        assert_eq!(fractions.len(), 5);
        assert!((fractions[0] - 0.0).abs() < f64::EPSILON);
        assert!((fractions[3] - 0.0015).abs() < 1e-12);
        assert!((fractions[4] - 0.002).abs() < 1e-12);
        assert_eq!(
            SensitivityArgs::parse_args(&parsed.to_args()),
            Ok(parsed.clone())
        );
        assert_eq!(parsed.to_string(), "0,5,10,15,20");
    }

    #[test]
    fn help_and_errors_are_informative() {
        let lines = sensitivity_help_lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("--sensitivity-bps") && lines[0].contains("0,5,10,15,20"));
        let message = SensitivityArgs::parse_list("10,10")
            .expect_err("duplicate")
            .to_string();
        assert!(message.contains("10"));
    }
}
