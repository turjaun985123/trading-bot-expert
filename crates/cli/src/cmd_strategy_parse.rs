//! Strategy name parsing for the Step 5 strategy-depth comparison.
//!
//! Parses user-supplied strategy names (with aliases) into [`StrategyKind`]
//! values and, on failure, offers a "did you mean" suggestion based on edit
//! distance. Parsing is purely lexical: it selects which strategy family a
//! backtest or walk-forward run should evaluate and makes no claim about
//! profitability. Execution remains Binance Spot testnet-only elsewhere;
//! this module performs no I/O, places no orders, and handles no keys.

use std::fmt;
use std::str::FromStr;

/// A strategy family compared in the Step 5 walk-forward study.
///
/// The three tradable families are long-only and evaluated on closed bars
/// with next-open fills; [`StrategyKind::BuyAndHold`] is a per-fold
/// benchmark, not a tradable signal strategy. A family passes the Step 5
/// gate only if its out-of-sample compounded return is positive after
/// costs, which this parser neither knows nor implies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StrategyKind {
    /// Moving-average crossover grid (fast/slow pairs, fast < slow).
    MaCrossover,
    /// Wilder RSI mean-reversion with stop-loss and max-hold exits.
    RsiReversion,
    /// RSI mean-reversion gated by a regime filter (EMA slope, ADX, ATR).
    RsiRegime,
    /// Buy-and-hold benchmark over the same fold window.
    BuyAndHold,
}

impl StrategyKind {
    /// All strategy kinds, in canonical comparison order.
    pub const ALL: [StrategyKind; 4] = [
        StrategyKind::MaCrossover,
        StrategyKind::RsiReversion,
        StrategyKind::RsiRegime,
        StrategyKind::BuyAndHold,
    ];

    /// Returns the canonical kebab-case name accepted on the command line.
    pub fn canonical_name(self) -> &'static str {
        match self {
            StrategyKind::MaCrossover => "ma-crossover",
            StrategyKind::RsiReversion => "rsi-reversion",
            StrategyKind::RsiRegime => "rsi-regime",
            StrategyKind::BuyAndHold => "buy-and-hold",
        }
    }

    /// Returns a short human-readable label for reports and help text.
    pub fn display_name(self) -> &'static str {
        match self {
            StrategyKind::MaCrossover => "MA crossover",
            StrategyKind::RsiReversion => "RSI mean-reversion",
            StrategyKind::RsiRegime => "RSI + regime filter",
            StrategyKind::BuyAndHold => "Buy and hold",
        }
    }

    /// Returns a one-line description of what the family does.
    ///
    /// Descriptions state mechanics only; none of them asserts an edge.
    pub fn description(self) -> &'static str {
        match self {
            StrategyKind::MaCrossover => "long while the fast moving average is above the slow one",
            StrategyKind::RsiReversion => {
                "buy RSI oversold crossings; exit on recovery, stop, or max hold"
            }
            StrategyKind::RsiRegime => {
                "RSI mean-reversion allowed only when the regime filter agrees"
            }
            StrategyKind::BuyAndHold => "benchmark: hold the asset for the whole fold",
        }
    }

    /// Returns every accepted alias for this kind, canonical name first.
    ///
    /// Aliases are stored in normalized form (lowercase, hyphen-separated);
    /// input is normalized the same way before lookup, so case, spaces,
    /// underscores, and `+` separators do not matter to the user.
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            StrategyKind::MaCrossover => &[
                "ma-crossover",
                "ma",
                "macross",
                "ma-cross",
                "moving-average",
                "moving-average-crossover",
                "sma-crossover",
                "crossover",
            ],
            StrategyKind::RsiReversion => &[
                "rsi-reversion",
                "rsi",
                "rsi-mean-reversion",
                "mean-reversion",
                "rsi-mr",
                "reversion",
            ],
            StrategyKind::RsiRegime => &[
                "rsi-regime",
                "rsi-filtered",
                "rsi-regime-filter",
                "regime",
                "rsi-plus-regime",
                "filtered-rsi",
            ],
            StrategyKind::BuyAndHold => &[
                "buy-and-hold",
                "buy-hold",
                "hold",
                "bh",
                "benchmark",
                "buyandhold",
            ],
        }
    }

    /// Returns `true` for the benchmark kind, which emits no signals.
    pub fn is_benchmark(self) -> bool {
        matches!(self, StrategyKind::BuyAndHold)
    }
}

impl fmt::Display for StrategyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_name())
    }
}

/// Error returned when a strategy name cannot be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrategyParseError {
    /// The original input, exactly as supplied by the user.
    pub input: String,
    /// Closest known name, if one is near enough to suggest.
    pub suggestion: Option<&'static str>,
}

impl fmt::Display for StrategyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.input.trim().is_empty() {
            write!(f, "empty strategy name; expected one of: {}", valid_names())
        } else if let Some(suggestion) = self.suggestion {
            write!(
                f,
                "unknown strategy '{}'; did you mean '{}'? valid names: {}",
                self.input,
                suggestion,
                valid_names()
            )
        } else {
            write!(
                f,
                "unknown strategy '{}'; valid names: {}",
                self.input,
                valid_names()
            )
        }
    }
}

impl std::error::Error for StrategyParseError {}

/// Returns the canonical names joined for use in error and help text.
pub fn valid_names() -> String {
    StrategyKind::ALL
        .iter()
        .map(|kind| kind.canonical_name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Normalizes raw input for alias lookup.
///
/// Trims whitespace, lowercases, and folds spaces, underscores, slashes,
/// and `+` into single hyphens, so `RSI + Regime`, `rsi_regime`, and
/// `rsi-regime` all normalize identically. Leading and trailing hyphens
/// produced by that folding are dropped.
pub fn normalize_strategy_name(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.trim().chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Parses one strategy name or alias into a [`StrategyKind`].
///
/// Matching is case-insensitive and separator-insensitive (see
/// [`normalize_strategy_name`]). On failure the error carries a suggestion
/// when a known name or alias is within a small edit distance.
///
/// # Errors
///
/// Returns [`StrategyParseError`] for empty or unrecognized input.
pub fn parse_strategy(input: &str) -> Result<StrategyKind, StrategyParseError> {
    let normalized = normalize_strategy_name(input);
    if !normalized.is_empty() {
        for kind in StrategyKind::ALL {
            if kind.aliases().contains(&normalized.as_str()) {
                return Ok(kind);
            }
        }
    }
    Err(StrategyParseError {
        input: input.to_string(),
        suggestion: suggest_strategy(&normalized),
    })
}

impl FromStr for StrategyKind {
    type Err = StrategyParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_strategy(s)
    }
}

/// Parses a comma-separated strategy list, e.g. `ma,rsi-regime,hold`.
///
/// The special entry `all` expands to every kind in canonical order.
/// Duplicates are removed, keeping first occurrence order, so a report
/// never evaluates the same family twice because it was named twice.
///
/// # Errors
///
/// Returns the [`StrategyParseError`] for the first unrecognized entry,
/// or for an empty list.
pub fn parse_strategy_list(input: &str) -> Result<Vec<StrategyKind>, StrategyParseError> {
    let mut kinds: Vec<StrategyKind> = Vec::new();
    for entry in input.split(',') {
        if normalize_strategy_name(entry) == "all" {
            for kind in StrategyKind::ALL {
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
            continue;
        }
        let kind = parse_strategy(entry)?;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    if kinds.is_empty() {
        return Err(StrategyParseError {
            input: input.to_string(),
            suggestion: None,
        });
    }
    Ok(kinds)
}

/// Suggests the closest known canonical name for a normalized typo.
///
/// Candidates are every alias; the suggestion reported is the canonical
/// name of the alias's kind. A candidate qualifies when it is a prefix of
/// the input (or vice versa) or within an edit distance scaled to its
/// length, so short names like `ma` do not attract unrelated typos.
pub fn suggest_strategy(normalized: &str) -> Option<&'static str> {
    if normalized.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &'static str)> = None;
    for kind in StrategyKind::ALL {
        for alias in kind.aliases() {
            let distance = edit_distance(normalized, alias);
            let limit = (alias.len() / 3).max(1);
            let prefix_match = alias.starts_with(normalized) || normalized.starts_with(alias);
            if distance <= limit || (prefix_match && distance <= 3) {
                let better = match best {
                    Some((best_distance, _)) => distance < best_distance,
                    None => true,
                };
                if better {
                    best = Some((distance, kind.canonical_name()));
                }
            }
        }
    }
    best.map(|(_, name)| name)
}

/// Computes the Levenshtein edit distance between two strings.
///
/// Operates on `char`s so multi-byte input cannot panic or miscount.
/// Inputs here are short CLI tokens, so the quadratic table is trivial.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b_chars.len()).collect();
    let mut current: Vec<usize> = vec![0; b_chars.len() + 1];
    for (i, a_ch) in a_chars.iter().enumerate() {
        current[0] = i + 1;
        for (j, b_ch) in b_chars.iter().enumerate() {
            let substitution = previous[j] + usize::from(a_ch != b_ch);
            let deletion = previous[j + 1] + 1;
            let insertion = current[j] + 1;
            current[j + 1] = substitution.min(deletion).min(insertion);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b_chars.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_names() {
        assert_eq!(
            parse_strategy("ma-crossover"),
            Ok(StrategyKind::MaCrossover)
        );
        assert_eq!(
            parse_strategy("rsi-reversion"),
            Ok(StrategyKind::RsiReversion)
        );
        assert_eq!(parse_strategy("rsi-regime"), Ok(StrategyKind::RsiRegime));
        assert_eq!(parse_strategy("buy-and-hold"), Ok(StrategyKind::BuyAndHold));
    }

    #[test]
    fn parses_aliases_case_and_separator_insensitively() {
        assert_eq!(parse_strategy(" MA "), Ok(StrategyKind::MaCrossover));
        assert_eq!(
            parse_strategy("Moving_Average"),
            Ok(StrategyKind::MaCrossover)
        );
        assert_eq!(parse_strategy("RSI"), Ok(StrategyKind::RsiReversion));
        assert_eq!(parse_strategy("rsi + regime"), Ok(StrategyKind::RsiRegime));
        assert_eq!(parse_strategy("Hold"), Ok(StrategyKind::BuyAndHold));
        assert_eq!(parse_strategy("benchmark"), Ok(StrategyKind::BuyAndHold));
    }

    #[test]
    fn every_alias_round_trips_to_its_kind() {
        for kind in StrategyKind::ALL {
            for alias in kind.aliases() {
                assert_eq!(parse_strategy(alias), Ok(kind), "alias {alias}");
            }
            assert_eq!(parse_strategy(kind.canonical_name()), Ok(kind));
            assert_eq!(kind.to_string(), kind.canonical_name());
        }
    }

    #[test]
    fn unknown_name_suggests_closest_match() {
        let err = parse_strategy("rsi-regim").unwrap_err();
        assert_eq!(err.suggestion, Some("rsi-regime"));
        assert!(err.to_string().contains("did you mean 'rsi-regime'"));
        let err = parse_strategy("ma-crososver").unwrap_err();
        assert_eq!(err.suggestion, Some("ma-crossover"));
    }

    #[test]
    fn unrelated_and_empty_names_have_no_suggestion() {
        let err = parse_strategy("grid-trading-xyz").unwrap_err();
        assert_eq!(err.suggestion, None);
        assert!(err.to_string().contains("ma-crossover"));
        let err = parse_strategy("   ").unwrap_err();
        assert_eq!(err.suggestion, None);
        assert!(err.to_string().contains("empty strategy name"));
    }

    #[test]
    fn list_parsing_expands_all_and_deduplicates() {
        assert_eq!(
            parse_strategy_list("ma, rsi, ma-crossover, hold"),
            Ok(vec![
                StrategyKind::MaCrossover,
                StrategyKind::RsiReversion,
                StrategyKind::BuyAndHold,
            ])
        );
        assert_eq!(parse_strategy_list("all"), Ok(StrategyKind::ALL.to_vec()));
        assert_eq!(
            parse_strategy_list("rsi-regime,all").map(|v| v.len()),
            Ok(4)
        );
    }

    #[test]
    fn list_parsing_reports_first_bad_entry() {
        let err = parse_strategy_list("ma,rsi-regim").unwrap_err();
        assert_eq!(err.suggestion, Some("rsi-regime"));
        assert!(parse_strategy_list("").is_err());
    }

    #[test]
    fn normalization_and_edit_distance_behave() {
        assert_eq!(normalize_strategy_name(" RSI + Regime "), "rsi-regime");
        assert_eq!(normalize_strategy_name("__ma__"), "ma");
        assert_eq!(edit_distance("rsi", "rsi"), 0);
        assert_eq!(edit_distance("rsi", "rs"), 1);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "ma"), 2);
    }

    #[test]
    fn metadata_is_consistent() {
        assert!(StrategyKind::BuyAndHold.is_benchmark());
        assert!(!StrategyKind::RsiRegime.is_benchmark());
        for kind in StrategyKind::ALL {
            assert!(!kind.display_name().is_empty());
            assert!(!kind.description().is_empty());
            assert_eq!(kind.aliases()[0], kind.canonical_name());
        }
        assert_eq!(
            valid_names(),
            "ma-crossover, rsi-reversion, rsi-regime, buy-and-hold"
        );
        assert_eq!(
            "rsi".parse::<StrategyKind>(),
            Ok(StrategyKind::RsiReversion)
        );
    }
}
