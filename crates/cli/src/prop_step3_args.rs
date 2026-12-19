//! Property-style tests and a reference model for Step 3 CLI arguments.
//!
//! This module is a self-contained, pure-logic model of the argument
//! surface for the Step 3 owner gate: symbol `BTCUSDT`, timeframe `15m`,
//! and a moving-average crossover with fast period 9 and slow period 21.
//! It performs no network or file I/O, holds no credentials, and refuses
//! any request for a live environment: testnet is the only environment
//! this argument model can represent.
//!
//! The parser is written so that a set of invariants can be stated and
//! checked over many generated inputs in the test module:
//!
//! * Empty input yields exactly the documented defaults.
//! * Every successfully parsed value satisfies [`Step3Args::validate`].
//! * Rendering parsed arguments and re-parsing them is a fixed point
//!   (round-trip stability / idempotence).
//! * Flag order does not change the parsed result.
//! * A repeated flag keeps the last value supplied.
//! * Malformed input produces an [`ArgError`], never a panic.
//! * The fast period is always strictly smaller than the slow period.

use std::fmt;

/// Default trading symbol for the Step 3 owner gate.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
/// Default candle timeframe for the Step 3 owner gate.
pub const DEFAULT_TIMEFRAME: &str = "15m";
/// Default fast moving-average period.
pub const DEFAULT_FAST_PERIOD: usize = 9;
/// Default slow moving-average period.
pub const DEFAULT_SLOW_PERIOD: usize = 21;
/// Default number of candles requested.
pub const DEFAULT_LIMIT: usize = 500;
/// Smallest accepted fast period.
pub const MIN_FAST_PERIOD: usize = 1;
/// Largest accepted fast period.
pub const MAX_FAST_PERIOD: usize = 200;
/// Smallest accepted slow period.
pub const MIN_SLOW_PERIOD: usize = 2;
/// Largest accepted slow period.
pub const MAX_SLOW_PERIOD: usize = 500;
/// Smallest accepted candle limit.
pub const MIN_LIMIT: usize = 1;
/// Largest accepted candle limit.
pub const MAX_LIMIT: usize = 1000;
/// Shortest accepted symbol length, in characters.
pub const MIN_SYMBOL_LEN: usize = 5;
/// Longest accepted symbol length, in characters.
pub const MAX_SYMBOL_LEN: usize = 20;
/// Timeframes accepted by this argument model, in canonical form.
pub const SUPPORTED_TIMEFRAMES: [&str; 6] = ["1m", "5m", "15m", "1h", "4h", "1d"];

/// Parsed Step 3 command-line arguments.
///
/// Values are stored in canonical form: the symbol is uppercase ASCII
/// alphanumeric and the timeframe is one of [`SUPPORTED_TIMEFRAMES`].
/// `testnet_only` is always `true` for values produced by [`parse_args`];
/// there is deliberately no way to express a live environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step3Args {
    /// Canonical (uppercase) trading symbol, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Canonical timeframe, e.g. `15m`.
    pub timeframe: String,
    /// Fast moving-average period; always `< slow_period` when valid.
    pub fast_period: usize,
    /// Slow moving-average period; always `> fast_period` when valid.
    pub slow_period: usize,
    /// Number of candles requested, within `MIN_LIMIT..=MAX_LIMIT`.
    pub limit: usize,
    /// Whether `--help` / `-h` was supplied.
    pub help: bool,
    /// Always `true`: only a testnet environment can be represented.
    pub testnet_only: bool,
}

impl Default for Step3Args {
    fn default() -> Self {
        Self {
            symbol: DEFAULT_SYMBOL.to_string(),
            timeframe: DEFAULT_TIMEFRAME.to_string(),
            fast_period: DEFAULT_FAST_PERIOD,
            slow_period: DEFAULT_SLOW_PERIOD,
            limit: DEFAULT_LIMIT,
            help: false,
            testnet_only: true,
        }
    }
}

impl Step3Args {
    /// Creates the default argument set (the Step 3 owner-gate values).
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks every invariant a parsed argument set must satisfy.
    ///
    /// Returns the first violated invariant as an [`ArgError`]. This is
    /// the same validation [`parse_args`] applies before returning, so
    /// any `Ok` value from the parser passes this check by construction.
    pub fn validate(&self) -> Result<(), ArgError> {
        validate_symbol(&self.symbol)?;
        validate_timeframe(&self.timeframe)?;
        validate_period("fast", self.fast_period, MIN_FAST_PERIOD, MAX_FAST_PERIOD)?;
        validate_period("slow", self.slow_period, MIN_SLOW_PERIOD, MAX_SLOW_PERIOD)?;
        if self.fast_period >= self.slow_period {
            return Err(ArgError::FastNotBelowSlow {
                fast: self.fast_period,
                slow: self.slow_period,
            });
        }
        if !(MIN_LIMIT..=MAX_LIMIT).contains(&self.limit) {
            return Err(ArgError::OutOfRange {
                flag: "limit".to_string(),
                value: self.limit,
                min: MIN_LIMIT,
                max: MAX_LIMIT,
            });
        }
        if !self.testnet_only {
            return Err(ArgError::LiveRefused);
        }
        Ok(())
    }

    /// Renders the arguments back to canonical `--flag value` tokens.
    ///
    /// Invariant: `parse_args(&args.render()) == Ok(args)` for every
    /// valid `args`, which the property tests check over generated
    /// inputs. Rendering is also idempotent: rendering a re-parsed
    /// value yields the identical token list.
    pub fn render(&self) -> Vec<String> {
        let mut tokens = vec![
            "--symbol".to_string(),
            self.symbol.clone(),
            "--timeframe".to_string(),
            self.timeframe.clone(),
            "--fast".to_string(),
            self.fast_period.to_string(),
            "--slow".to_string(),
            self.slow_period.to_string(),
            "--limit".to_string(),
            self.limit.to_string(),
            "--testnet".to_string(),
        ];
        if self.help {
            tokens.push("--help".to_string());
        }
        tokens
    }

    /// Number of warm-up candles the slow average needs before its
    /// first value exists. Saturating, so it never overflows.
    pub fn warmup_candles(&self) -> usize {
        self.slow_period.saturating_sub(1)
    }

    /// Whether the requested limit covers the slow warm-up plus at
    /// least one usable candle.
    pub fn limit_covers_warmup(&self) -> bool {
        self.limit > self.warmup_candles()
    }
}

/// Why argument parsing or validation failed.
///
/// Every malformed input maps to one of these variants; the parser
/// never panics on empty, short, or malformed token lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    /// A token that is not a recognised flag was supplied.
    UnknownFlag(String),
    /// A flag that needs a value was the last token, or its value was
    /// empty (for example `--fast=`).
    MissingValue(String),
    /// A numeric flag value could not be parsed as an unsigned integer.
    InvalidNumber {
        /// Flag name without leading dashes, e.g. `fast`.
        flag: String,
        /// The offending raw value.
        value: String,
    },
    /// A numeric value fell outside its accepted inclusive range.
    OutOfRange {
        /// Flag name without leading dashes, e.g. `limit`.
        flag: String,
        /// The offending value.
        value: usize,
        /// Smallest accepted value.
        min: usize,
        /// Largest accepted value.
        max: usize,
    },
    /// The symbol was not 5-20 uppercase ASCII alphanumeric characters
    /// (after case normalisation).
    InvalidSymbol(String),
    /// The timeframe was not one of [`SUPPORTED_TIMEFRAMES`].
    InvalidTimeframe(String),
    /// The fast period was not strictly below the slow period.
    FastNotBelowSlow {
        /// Supplied fast period.
        fast: usize,
        /// Supplied slow period.
        slow: usize,
    },
    /// A live environment was requested; only testnet is supported.
    LiveRefused,
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFlag(flag) => write!(f, "unknown flag: {flag}"),
            Self::MissingValue(flag) => write!(f, "missing value for --{flag}"),
            Self::InvalidNumber { flag, value } => {
                write!(f, "invalid number for --{flag}: {value}")
            }
            Self::OutOfRange {
                flag,
                value,
                min,
                max,
            } => write!(f, "--{flag} value {value} outside {min}..={max}"),
            Self::InvalidSymbol(symbol) => write!(f, "invalid symbol: {symbol}"),
            Self::InvalidTimeframe(timeframe) => {
                write!(f, "invalid timeframe: {timeframe}")
            }
            Self::FastNotBelowSlow { fast, slow } => {
                write!(f, "fast period {fast} must be below slow period {slow}")
            }
            Self::LiveRefused => {
                write!(f, "live environment refused; testnet only")
            }
        }
    }
}

impl std::error::Error for ArgError {}

/// Validates a canonical symbol: 5-20 chars, uppercase ASCII
/// alphanumeric, containing at least one letter.
pub fn validate_symbol(symbol: &str) -> Result<(), ArgError> {
    let len = symbol.chars().count();
    let shape_ok = (MIN_SYMBOL_LEN..=MAX_SYMBOL_LEN).contains(&len)
        && symbol
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && symbol.chars().any(|c| c.is_ascii_uppercase());
    if shape_ok {
        Ok(())
    } else {
        Err(ArgError::InvalidSymbol(symbol.to_string()))
    }
}

/// Validates a canonical timeframe against [`SUPPORTED_TIMEFRAMES`].
pub fn validate_timeframe(timeframe: &str) -> Result<(), ArgError> {
    if SUPPORTED_TIMEFRAMES.contains(&timeframe) {
        Ok(())
    } else {
        Err(ArgError::InvalidTimeframe(timeframe.to_string()))
    }
}

/// Validates one moving-average period against its inclusive range.
pub fn validate_period(flag: &str, value: usize, min: usize, max: usize) -> Result<(), ArgError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ArgError::OutOfRange {
            flag: flag.to_string(),
            value,
            min,
            max,
        })
    }
}

/// Normalises a raw symbol to canonical uppercase form.
///
/// Returns `None` when the normalised form is not a valid symbol, so
/// callers can distinguish "fixable case" from "genuinely invalid".
pub fn normalize_symbol(raw: &str) -> Option<String> {
    let upper = raw.trim().to_ascii_uppercase();
    if validate_symbol(&upper).is_ok() {
        Some(upper)
    } else {
        None
    }
}

/// Normalises a raw timeframe to canonical lowercase form.
///
/// Returns `None` when the normalised form is unsupported.
pub fn normalize_timeframe(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if validate_timeframe(&lower).is_ok() {
        Some(lower)
    } else {
        None
    }
}

/// Parses a numeric flag value, rejecting signs, decimals, whitespace
/// inside the digits, and values too large for `usize`.
pub fn parse_usize_flag(flag: &str, raw: &str) -> Result<usize, ArgError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err(ArgError::InvalidNumber {
            flag: flag.to_string(),
            value: raw.to_string(),
        });
    }
    trimmed
        .parse::<usize>()
        .map_err(|_| ArgError::InvalidNumber {
            flag: flag.to_string(),
            value: raw.to_string(),
        })
}

/// Splits one token into `(flag_name, inline_value)`.
///
/// `--fast=9` yields `("fast", Some("9"))`, `--fast` yields
/// `("fast", None)`, and `-h` yields `("h", None)`. Tokens without a
/// leading dash yield `None`, marking them as positional/unknown.
pub fn split_flag(token: &str) -> Option<(String, Option<String>)> {
    let body = token
        .strip_prefix("--")
        .or_else(|| token.strip_prefix('-'))?;
    if body.is_empty() {
        return None;
    }
    match body.split_once('=') {
        Some((name, value)) => Some((name.to_string(), Some(value.to_string()))),
        None => Some((body.to_string(), None)),
    }
}

/// Parses Step 3 arguments from raw tokens (excluding the program name).
///
/// Supported flags: `--symbol`, `--timeframe`, `--fast`, `--slow`,
/// `--limit` (each as `--flag value` or `--flag=value`), plus the
/// boolean flags `--help`/`-h` and `--testnet`. `--live` is always
/// refused with [`ArgError::LiveRefused`]. Repeated value flags keep
/// the last value. Unspecified flags keep their defaults, so empty
/// input yields [`Step3Args::default`].
pub fn parse_args(tokens: &[String]) -> Result<Step3Args, ArgError> {
    let mut args = Step3Args::default();
    let mut index = 0usize;
    while index < tokens.len() {
        let token = &tokens[index];
        let (name, inline) = match split_flag(token) {
            Some(parts) => parts,
            None => return Err(ArgError::UnknownFlag(token.clone())),
        };
        match name.as_str() {
            "help" | "h" => {
                reject_inline_value(&name, &inline)?;
                args.help = true;
            }
            "testnet" => {
                reject_inline_value(&name, &inline)?;
                args.testnet_only = true;
            }
            "live" => return Err(ArgError::LiveRefused),
            "symbol" | "timeframe" | "fast" | "slow" | "limit" => {
                let (value, consumed) = take_value(&name, inline, tokens, index)?;
                apply_value(&mut args, &name, &value)?;
                index = index.saturating_add(consumed);
            }
            _ => return Err(ArgError::UnknownFlag(token.clone())),
        }
        index = index.saturating_add(1);
    }
    args.validate()?;
    Ok(args)
}

/// Boolean flags must not carry an inline `=value`.
pub fn reject_inline_value(name: &str, inline: &Option<String>) -> Result<(), ArgError> {
    if inline.is_some() {
        Err(ArgError::UnknownFlag(format!("--{name}")))
    } else {
        Ok(())
    }
}

/// Resolves a flag value from its inline form or the next token.
///
/// Returns the value and how many extra tokens were consumed (0 for
/// inline, 1 for a separate token). A following token that itself
/// looks like a flag is still taken as the value only when it cannot
/// be a value at all it will fail validation downstream; a missing
/// final token is [`ArgError::MissingValue`].
pub fn take_value(
    name: &str,
    inline: Option<String>,
    tokens: &[String],
    index: usize,
) -> Result<(String, usize), ArgError> {
    if let Some(value) = inline {
        if value.is_empty() {
            return Err(ArgError::MissingValue(name.to_string()));
        }
        return Ok((value, 0));
    }
    match tokens.get(index.saturating_add(1)) {
        Some(value) if !value.is_empty() => Ok((value.clone(), 1)),
        _ => Err(ArgError::MissingValue(name.to_string())),
    }
}

/// Applies one `--flag value` pair to the argument set being built.
///
/// Symbol and timeframe values are normalised to canonical form here;
/// range and cross-field checks happen in [`Step3Args::validate`] so
/// that flag order cannot affect which combinations are accepted.
pub fn apply_value(args: &mut Step3Args, name: &str, value: &str) -> Result<(), ArgError> {
    match name {
        "symbol" => {
            args.symbol = normalize_symbol(value)
                .ok_or_else(|| ArgError::InvalidSymbol(value.to_string()))?;
        }
        "timeframe" => {
            args.timeframe = normalize_timeframe(value)
                .ok_or_else(|| ArgError::InvalidTimeframe(value.to_string()))?;
        }
        "fast" => args.fast_period = parse_usize_flag(name, value)?,
        "slow" => args.slow_period = parse_usize_flag(name, value)?,
        "limit" => args.limit = parse_usize_flag(name, value)?,
        _ => return Err(ArgError::UnknownFlag(format!("--{name}"))),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic linear congruential generator so the property
    /// loops are reproducible on every platform without external crates.
    #[derive(Debug)]
    struct Lcg {
        state: u64,
    }

    impl Lcg {
        fn new(seed: u64) -> Self {
            Self { state: seed | 1 }
        }

        fn next_u64(&mut self) -> u64 {
            self.state = self
                .state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.state >> 11
        }

        /// Value in `0..bound`; `bound` must be non-zero.
        fn below(&mut self, bound: usize) -> usize {
            (self.next_u64() % bound as u64) as usize
        }

        /// Value in the inclusive range `min..=max`.
        fn in_range(&mut self, min: usize, max: usize) -> usize {
            min + self.below(max - min + 1)
        }
    }

    fn tokens(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    /// Builds a random but always-valid argument set.
    fn random_valid_args(rng: &mut Lcg) -> Step3Args {
        let symbols = ["BTCUSDT", "ETHUSDT", "SOLUSDT", "ADAUSDT", "XRPUSDT"];
        let fast = rng.in_range(MIN_FAST_PERIOD, MAX_FAST_PERIOD);
        let slow_min = (fast + 1).max(MIN_SLOW_PERIOD);
        let slow = rng.in_range(slow_min, MAX_SLOW_PERIOD);
        Step3Args {
            symbol: symbols[rng.below(symbols.len())].to_string(),
            timeframe: SUPPORTED_TIMEFRAMES[rng.below(SUPPORTED_TIMEFRAMES.len())].to_string(),
            fast_period: fast,
            slow_period: slow,
            limit: rng.in_range(MIN_LIMIT, MAX_LIMIT),
            help: rng.below(2) == 0,
            testnet_only: true,
        }
    }

    #[test]
    fn empty_input_yields_owner_gate_defaults() {
        let parsed = parse_args(&[]).expect("empty input must parse");
        assert_eq!(parsed, Step3Args::default());
        assert_eq!(parsed.symbol, "BTCUSDT");
        assert_eq!(parsed.timeframe, "15m");
        assert_eq!(parsed.fast_period, 9);
        assert_eq!(parsed.slow_period, 21);
        assert!(parsed.testnet_only);
        assert!(!parsed.help);
        assert!(parsed.validate().is_ok());
        assert!(parsed.limit_covers_warmup());
        assert_eq!(parsed.warmup_candles(), 20);
    }

    #[test]
    fn defaults_are_stable_under_render_and_reparse() {
        let defaults = Step3Args::default();
        let reparsed = parse_args(&defaults.render()).expect("rendered defaults parse");
        assert_eq!(reparsed, defaults);
        assert_eq!(reparsed.render(), defaults.render());
    }

    #[test]
    fn property_round_trip_over_generated_valid_args() {
        let mut rng = Lcg::new(0x5eed_0001);
        for _ in 0..500 {
            let args = random_valid_args(&mut rng);
            assert!(args.validate().is_ok(), "generated args invalid: {args:?}");
            assert!(args.fast_period < args.slow_period);
            let rendered = args.render();
            let reparsed = parse_args(&rendered).expect("rendered args must reparse");
            assert_eq!(reparsed, args);
            assert_eq!(reparsed.render(), rendered, "render must be idempotent");
            assert!(reparsed.testnet_only);
        }
    }

    #[test]
    fn property_flag_order_does_not_change_result() {
        let mut rng = Lcg::new(0x5eed_0002);
        for _ in 0..200 {
            let args = random_valid_args(&mut rng);
            let pairs: Vec<[String; 2]> = vec![
                ["--symbol".to_string(), args.symbol.clone()],
                ["--timeframe".to_string(), args.timeframe.clone()],
                ["--fast".to_string(), args.fast_period.to_string()],
                ["--slow".to_string(), args.slow_period.to_string()],
                ["--limit".to_string(), args.limit.to_string()],
            ];
            // Fisher-Yates shuffle driven by the same generator.
            let mut order: Vec<usize> = (0..pairs.len()).collect();
            for i in (1..order.len()).rev() {
                let j = rng.below(i + 1);
                order.swap(i, j);
            }
            let mut shuffled: Vec<String> = Vec::new();
            for idx in order {
                shuffled.push(pairs[idx][0].clone());
                shuffled.push(pairs[idx][1].clone());
            }
            if args.help {
                shuffled.push("--help".to_string());
            }
            let parsed = parse_args(&shuffled).expect("shuffled flags must parse");
            assert_eq!(parsed, args);
        }
    }

    #[test]
    fn property_inline_and_spaced_forms_agree() {
        let mut rng = Lcg::new(0x5eed_0003);
        for _ in 0..200 {
            let args = random_valid_args(&mut rng);
            let inline = vec![
                format!("--symbol={}", args.symbol),
                format!("--timeframe={}", args.timeframe),
                format!("--fast={}", args.fast_period),
                format!("--slow={}", args.slow_period),
                format!("--limit={}", args.limit),
            ];
            let mut expected = args.clone();
            expected.help = false;
            assert_eq!(parse_args(&inline).expect("inline form parses"), expected);
        }
    }

    #[test]
    fn property_case_is_normalised_to_canonical_form() {
        let mut rng = Lcg::new(0x5eed_0004);
        for _ in 0..200 {
            let args = random_valid_args(&mut rng);
            let lowered = vec![
                "--symbol".to_string(),
                args.symbol.to_ascii_lowercase(),
                "--timeframe".to_string(),
                args.timeframe.to_ascii_uppercase(),
                "--fast".to_string(),
                args.fast_period.to_string(),
                "--slow".to_string(),
                args.slow_period.to_string(),
                "--limit".to_string(),
                args.limit.to_string(),
            ];
            let mut expected = args.clone();
            expected.help = false;
            let parsed = parse_args(&lowered).expect("mixed case must parse");
            assert_eq!(parsed, expected);
            assert_eq!(parsed.symbol, parsed.symbol.to_ascii_uppercase());
        }
    }

    #[test]
    fn repeated_flags_keep_last_value() {
        let parsed = parse_args(&tokens(&[
            "--fast",
            "5",
            "--fast",
            "12",
            "--symbol",
            "ETHUSDT",
            "--symbol",
            "BTCUSDT",
            "--limit=10",
            "--limit=42",
        ]))
        .expect("repeated flags parse");
        assert_eq!(parsed.fast_period, 12);
        assert_eq!(parsed.symbol, "BTCUSDT");
        assert_eq!(parsed.limit, 42);
        assert_eq!(parsed.slow_period, DEFAULT_SLOW_PERIOD);
    }

    #[test]
    fn partial_input_keeps_remaining_defaults() {
        let parsed = parse_args(&tokens(&["--fast", "3"])).expect("single flag parses");
        assert_eq!(parsed.fast_period, 3);
        assert_eq!(parsed.symbol, DEFAULT_SYMBOL);
        assert_eq!(parsed.timeframe, DEFAULT_TIMEFRAME);
        assert_eq!(parsed.slow_period, DEFAULT_SLOW_PERIOD);
        assert_eq!(parsed.limit, DEFAULT_LIMIT);
    }

    #[test]
    fn live_is_always_refused() {
        for input in [
            tokens(&["--live"]),
            tokens(&["--testnet", "--live"]),
            tokens(&["--live", "--testnet"]),
            tokens(&["--symbol", "BTCUSDT", "--live=true"]),
        ] {
            assert_eq!(parse_args(&input), Err(ArgError::LiveRefused));
        }
        let forged = Step3Args {
            testnet_only: false,
            ..Step3Args::default()
        };
        assert_eq!(forged.validate(), Err(ArgError::LiveRefused));
    }

    #[test]
    fn boundary_values_are_accepted_and_just_outside_rejected() {
        let at_bounds = parse_args(&tokens(&[
            "--fast", "1", "--slow", "500", "--limit", "1000",
        ]))
        .expect("boundary values parse");
        assert_eq!(at_bounds.fast_period, MIN_FAST_PERIOD);
        assert_eq!(at_bounds.slow_period, MAX_SLOW_PERIOD);
        assert_eq!(at_bounds.limit, MAX_LIMIT);

        let min_limit = parse_args(&tokens(&["--limit", "1"])).expect("minimum limit parses");
        assert_eq!(min_limit.limit, MIN_LIMIT);
        assert!(!min_limit.limit_covers_warmup());

        for input in [
            tokens(&["--fast", "0"]),
            tokens(&["--fast", "201", "--slow", "500"]),
            tokens(&["--slow", "501"]),
            tokens(&["--limit", "0"]),
            tokens(&["--limit", "1001"]),
        ] {
            assert!(
                matches!(parse_args(&input), Err(ArgError::OutOfRange { .. })),
                "expected OutOfRange for {input:?}"
            );
        }
    }

    #[test]
    fn fast_must_stay_below_slow_for_all_generated_pairs() {
        let mut rng = Lcg::new(0x5eed_0005);
        for _ in 0..500 {
            let fast = rng.in_range(MIN_FAST_PERIOD, MAX_FAST_PERIOD);
            let slow = rng.in_range(MIN_SLOW_PERIOD, MAX_SLOW_PERIOD);
            let input = vec![
                "--fast".to_string(),
                fast.to_string(),
                "--slow".to_string(),
                slow.to_string(),
            ];
            match parse_args(&input) {
                Ok(parsed) => {
                    assert!(fast < slow, "accepted fast {fast} >= slow {slow}");
                    assert_eq!(parsed.fast_period, fast);
                    assert_eq!(parsed.slow_period, slow);
                }
                Err(ArgError::FastNotBelowSlow {
                    fast: got_fast,
                    slow: got_slow,
                }) => {
                    assert!(fast >= slow, "rejected valid pair {fast}/{slow}");
                    assert_eq!(got_fast, fast);
                    assert_eq!(got_slow, slow);
                }
                Err(other) => panic!("unexpected error for {fast}/{slow}: {other}"),
            }
        }
        // Equal periods are the sharpest edge of the invariant.
        assert_eq!(
            parse_args(&tokens(&["--fast", "21", "--slow", "21"])),
            Err(ArgError::FastNotBelowSlow { fast: 21, slow: 21 })
        );
    }

    #[test]
    fn property_malformed_input_never_panics() {
        let fragments = [
            "",
            "-",
            "--",
            "=",
            "--=",
            "--fast",
            "--fast=",
            "--fast=abc",
            "--fast=-1",
            "--fast=1.5",
            "--fast=+9",
            "--symbol",
            "--symbol=",
            "--symbol=!",
            "--symbol=AB",
            "--timeframe=2m",
            "--limit=99999999999999999999",
            "--unknown",
            "positional",
            "--help=x",
            "--testnet=1",
            "-x",
            "BTCUSDT",
            "--slow",
            "--limit",
            "0",
            "15m",
        ];
        let mut rng = Lcg::new(0x5eed_0006);
        for _ in 0..1000 {
            let count = rng.below(6);
            let mut input: Vec<String> = Vec::new();
            for _ in 0..count {
                input.push(fragments[rng.below(fragments.len())].to_string());
            }
            // The only assertion is totality: Ok values are valid,
            // Err values are well-formed, and nothing panics.
            if let Ok(parsed) = parse_args(&input) {
                assert!(parsed.validate().is_ok(), "invalid Ok for {input:?}");
                assert!(parsed.testnet_only);
                assert!(parsed.fast_period < parsed.slow_period);
                let reparsed = parse_args(&parsed.render()).expect("Ok value must round-trip");
                assert_eq!(reparsed, parsed);
            }
        }
    }

    #[test]
    fn specific_malformed_inputs_map_to_specific_errors() {
        assert_eq!(
            parse_args(&tokens(&["--nope"])),
            Err(ArgError::UnknownFlag("--nope".to_string()))
        );
        assert_eq!(
            parse_args(&tokens(&["positional"])),
            Err(ArgError::UnknownFlag("positional".to_string()))
        );
        assert_eq!(
            parse_args(&tokens(&["--fast"])),
            Err(ArgError::MissingValue("fast".to_string()))
        );
        assert_eq!(
            parse_args(&tokens(&["--fast="])),
            Err(ArgError::MissingValue("fast".to_string()))
        );
        assert!(matches!(
            parse_args(&tokens(&["--fast", "nine"])),
            Err(ArgError::InvalidNumber { .. })
        ));
        assert!(matches!(
            parse_args(&tokens(&["--symbol", "BTC-USDT"])),
            Err(ArgError::InvalidSymbol(_))
        ));
        assert!(matches!(
            parse_args(&tokens(&["--timeframe", "3m"])),
            Err(ArgError::InvalidTimeframe(_))
        ));
        assert!(matches!(
            parse_args(&tokens(&["--help=yes"])),
            Err(ArgError::UnknownFlag(_))
        ));
    }

    #[test]
    fn every_supported_timeframe_parses_and_others_do_not() {
        for timeframe in SUPPORTED_TIMEFRAMES {
            let parsed = parse_args(&tokens(&["--timeframe", timeframe]))
                .expect("supported timeframe parses");
            assert_eq!(parsed.timeframe, timeframe);
        }
        for timeframe in ["", "m", "15", "15M ", "2h", "1w", "1M", "60m"] {
            // Note: "15M " trims and lowercases to a supported value.
            let result = parse_args(&tokens(&["--timeframe", timeframe]));
            if timeframe == "15M " {
                assert_eq!(result.expect("trimmed timeframe").timeframe, "15m");
            } else {
                assert!(result.is_err(), "timeframe {timeframe:?} must fail");
            }
        }
    }

    #[test]
    fn help_flag_is_sticky_and_round_trips() {
        for input in [
            tokens(&["--help"]),
            tokens(&["-h"]),
            tokens(&["-h", "--help"]),
        ] {
            let parsed = parse_args(&input).expect("help parses");
            assert!(parsed.help);
            let reparsed = parse_args(&parsed.render()).expect("help render reparses");
            assert_eq!(reparsed, parsed);
        }
    }

    #[test]
    fn error_messages_are_non_empty_and_mention_the_flag() {
        let errors = [
            ArgError::UnknownFlag("--nope".to_string()),
            ArgError::MissingValue("fast".to_string()),
            ArgError::InvalidNumber {
                flag: "fast".to_string(),
                value: "nine".to_string(),
            },
            ArgError::OutOfRange {
                flag: "limit".to_string(),
                value: 0,
                min: MIN_LIMIT,
                max: MAX_LIMIT,
            },
            ArgError::InvalidSymbol("!".to_string()),
            ArgError::InvalidTimeframe("3m".to_string()),
            ArgError::FastNotBelowSlow { fast: 21, slow: 9 },
            ArgError::LiveRefused,
        ];
        for error in &errors {
            let message = error.to_string();
            assert!(!message.is_empty(), "empty message for {error:?}");
        }
        assert!(errors[1].to_string().contains("fast"));
        assert!(errors[7].to_string().contains("testnet"));
    }
}
