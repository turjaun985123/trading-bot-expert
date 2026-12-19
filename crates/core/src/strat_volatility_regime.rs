//! Volatility regime classification for market-agnostic strategy logic.
//!
//! This module turns a series of closing prices into a descriptive
//! volatility regime ([`VolatilityRegime`]) using log-return dispersion.
//! It also reports where the current volatility sits relative to its own
//! recent history (percentile rank and z-score), offers an ATR-based
//! cross-check, and provides a hysteresis tracker so a strategy does not
//! flap between regimes on a single noisy bar.
//!
//! Everything here is descriptive statistics over caller-supplied data:
//! no network access, no exchange-specific assumptions, and no claim
//! about future prices or profitability. Annualisation and thresholds
//! are configurable because the right values depend on the bar interval
//! and the market being observed.

use std::fmt;

/// A descriptive volatility regime, ordered from calmest to wildest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VolatilityRegime {
    /// Not enough valid data to classify.
    #[default]
    Unknown,
    /// Annualised volatility below the very-low threshold.
    VeryLow,
    /// Annualised volatility below the low threshold.
    Low,
    /// Annualised volatility in the ordinary band.
    Normal,
    /// Annualised volatility above the normal band.
    High,
    /// Annualised volatility above the high threshold.
    Extreme,
}

impl VolatilityRegime {
    /// Short human-readable label, e.g. for logs and GUI badges.
    pub fn label(&self) -> &'static str {
        match self {
            VolatilityRegime::Unknown => "unknown",
            VolatilityRegime::VeryLow => "very low",
            VolatilityRegime::Low => "low",
            VolatilityRegime::Normal => "normal",
            VolatilityRegime::High => "high",
            VolatilityRegime::Extreme => "extreme",
        }
    }

    /// Ordinal severity: `Unknown` is 0, `VeryLow` is 1, `Extreme` is 5.
    pub fn severity(&self) -> u8 {
        match self {
            VolatilityRegime::Unknown => 0,
            VolatilityRegime::VeryLow => 1,
            VolatilityRegime::Low => 2,
            VolatilityRegime::Normal => 3,
            VolatilityRegime::High => 4,
            VolatilityRegime::Extreme => 5,
        }
    }

    /// Whether this regime is calmer than normal.
    pub fn is_calm(&self) -> bool {
        matches!(self, VolatilityRegime::VeryLow | VolatilityRegime::Low)
    }

    /// Whether this regime is more turbulent than normal.
    pub fn is_elevated(&self) -> bool {
        matches!(self, VolatilityRegime::High | VolatilityRegime::Extreme)
    }

    /// A conservative position-size multiplier a risk layer *may* apply
    /// in this regime. This is a risk-scaling convention only; it says
    /// nothing about expected returns.
    pub fn suggested_exposure_scale(&self) -> f64 {
        match self {
            VolatilityRegime::Unknown => 0.0,
            VolatilityRegime::VeryLow => 0.8,
            VolatilityRegime::Low => 1.0,
            VolatilityRegime::Normal => 0.85,
            VolatilityRegime::High => 0.5,
            VolatilityRegime::Extreme => 0.25,
        }
    }
}

impl fmt::Display for VolatilityRegime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Thresholds and window sizes for regime classification.
///
/// Thresholds are expressed as annualised volatility fractions, so
/// `0.35` means 35% annualised volatility. The defaults suit daily bars
/// on a market that trades every day (`periods_per_year = 365`); callers
/// using hourly bars or a 252-day market should adjust both
/// `periods_per_year` and, if needed, the thresholds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeConfig {
    /// Number of recent log returns used for the headline volatility.
    pub short_window: usize,
    /// Maximum number of rolling volatility readings kept as history
    /// for the percentile rank and z-score.
    pub long_window: usize,
    /// Bars per year, used to annualise per-bar volatility.
    pub periods_per_year: f64,
    /// Annualised volatility strictly below this is `VeryLow`.
    pub very_low_max: f64,
    /// Annualised volatility strictly below this is `Low`.
    pub low_max: f64,
    /// Annualised volatility strictly below this is `Normal`.
    pub normal_max: f64,
    /// Annualised volatility strictly below this is `High`; anything
    /// at or above it is `Extreme`.
    pub high_max: f64,
}

impl Default for RegimeConfig {
    fn default() -> Self {
        RegimeConfig {
            short_window: 20,
            long_window: 120,
            periods_per_year: 365.0,
            very_low_max: 0.15,
            low_max: 0.35,
            normal_max: 0.70,
            high_max: 1.20,
        }
    }
}

impl RegimeConfig {
    /// Checks that windows, annualisation, and thresholds are usable
    /// and strictly increasing.
    pub fn validate(&self) -> Result<(), RegimeError> {
        if self.short_window < 2 {
            return Err(RegimeError::InvalidConfig("short_window must be >= 2"));
        }
        if self.long_window < self.short_window {
            return Err(RegimeError::InvalidConfig(
                "long_window must be >= short_window",
            ));
        }
        if !self.periods_per_year.is_finite() || self.periods_per_year <= 0.0 {
            return Err(RegimeError::InvalidConfig(
                "periods_per_year must be finite and > 0",
            ));
        }
        let thresholds = [
            self.very_low_max,
            self.low_max,
            self.normal_max,
            self.high_max,
        ];
        if thresholds.iter().any(|t| !t.is_finite() || *t <= 0.0) {
            return Err(RegimeError::InvalidConfig(
                "thresholds must be finite and > 0",
            ));
        }
        if !(self.very_low_max < self.low_max
            && self.low_max < self.normal_max
            && self.normal_max < self.high_max)
        {
            return Err(RegimeError::InvalidConfig(
                "thresholds must be strictly increasing",
            ));
        }
        Ok(())
    }
}

/// Why a classification could not be produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegimeError {
    /// The caller supplied no prices at all.
    EmptyInput,
    /// Too few valid prices to compute a dispersion estimate.
    InsufficientData {
        /// Minimum number of valid prices required.
        needed: usize,
        /// Number of valid prices actually supplied.
        got: usize,
    },
    /// The configuration failed [`RegimeConfig::validate`].
    InvalidConfig(&'static str),
}

impl fmt::Display for RegimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegimeError::EmptyInput => f.write_str("no prices supplied"),
            RegimeError::InsufficientData { needed, got } => {
                write!(f, "insufficient data: need {needed} prices, got {got}")
            }
            RegimeError::InvalidConfig(reason) => write!(f, "invalid regime config: {reason}"),
        }
    }
}

impl std::error::Error for RegimeError {}

/// The full result of classifying one price series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeReport {
    /// The classified regime, from annualised volatility thresholds.
    pub regime: VolatilityRegime,
    /// Sample standard deviation of the recent log returns, per bar.
    pub realized_vol_per_period: f64,
    /// `realized_vol_per_period` scaled by `sqrt(periods_per_year)`.
    pub annualized_vol: f64,
    /// Mean absolute log return over the recent window.
    pub mean_abs_log_return: f64,
    /// Largest absolute log return over the recent window.
    pub max_abs_log_return: f64,
    /// Semi-deviation from negative returns only, per bar.
    pub downside_vol_per_period: f64,
    /// Semi-deviation from positive returns only, per bar.
    pub upside_vol_per_period: f64,
    /// Where the current per-bar volatility ranks within its rolling
    /// history, 0-100, when enough history exists.
    pub percentile_rank: Option<f64>,
    /// Standard deviations the current volatility sits from the mean of
    /// its rolling history, when that history has non-zero spread.
    pub z_score: Option<f64>,
    /// Number of valid closing prices that were supplied.
    pub observations: usize,
    /// Number of log returns in the recent window actually used.
    pub returns_used: usize,
    /// Sample-size confidence in `0.0..=1.0`: 1.0 once the recent
    /// window is full. This measures data quantity, not accuracy.
    pub confidence: f64,
}

impl RegimeReport {
    /// Whether the report rests on a full recent window of returns.
    pub fn has_full_window(&self) -> bool {
        self.confidence >= 1.0
    }

    /// Whether downside dispersion dominates upside dispersion, a
    /// descriptive sign that recent moves were mostly falls.
    pub fn is_downside_dominated(&self) -> bool {
        self.downside_vol_per_period > self.upside_vol_per_period
    }
}

/// Arithmetic mean of the finite values, or `None` if there are none.
pub fn mean(values: &[f64]) -> Option<f64> {
    let mut sum = 0.0_f64;
    let mut count = 0_usize;
    for value in values {
        if value.is_finite() {
            sum += value;
            count = count.saturating_add(1);
        }
    }
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// Sample standard deviation (Bessel-corrected) of the finite values,
/// or `None` when fewer than two finite values are present.
pub fn std_dev(values: &[f64]) -> Option<f64> {
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.len() < 2 {
        return None;
    }
    let avg = mean(&finite)?;
    let squared: f64 = finite.iter().map(|v| (v - avg) * (v - avg)).sum();
    Some((squared / (finite.len() - 1) as f64).sqrt())
}

/// Log returns `ln(price[i] / price[i-1])` for consecutive pairs where
/// both prices are finite and strictly positive. Invalid pairs are
/// skipped rather than treated as zero moves.
pub fn log_returns(closes: &[f64]) -> Vec<f64> {
    let mut returns = Vec::with_capacity(closes.len().saturating_sub(1));
    for pair in closes.windows(2) {
        let (prev, next) = (pair[0], pair[1]);
        if prev.is_finite() && next.is_finite() && prev > 0.0 && next > 0.0 {
            returns.push((next / prev).ln());
        }
    }
    returns
}

/// Realised volatility per bar: the sample standard deviation of the
/// given returns, or `None` with fewer than two finite returns.
pub fn realized_volatility(returns: &[f64]) -> Option<f64> {
    std_dev(returns)
}

/// Scales per-bar volatility to an annualised figure. Returns `None`
/// for negative/non-finite volatility or a non-positive bar count.
pub fn annualize_volatility(per_period_vol: f64, periods_per_year: f64) -> Option<f64> {
    if !per_period_vol.is_finite()
        || per_period_vol < 0.0
        || !periods_per_year.is_finite()
        || periods_per_year <= 0.0
    {
        return None;
    }
    Some(per_period_vol * periods_per_year.sqrt())
}

/// Maps an annualised volatility to a regime using the config bands.
/// Non-finite or negative input classifies as `Unknown`.
pub fn classify_volatility(annualized_vol: f64, config: &RegimeConfig) -> VolatilityRegime {
    if !annualized_vol.is_finite() || annualized_vol < 0.0 {
        return VolatilityRegime::Unknown;
    }
    if annualized_vol < config.very_low_max {
        VolatilityRegime::VeryLow
    } else if annualized_vol < config.low_max {
        VolatilityRegime::Low
    } else if annualized_vol < config.normal_max {
        VolatilityRegime::Normal
    } else if annualized_vol < config.high_max {
        VolatilityRegime::High
    } else {
        VolatilityRegime::Extreme
    }
}

/// Maps a percentile rank (0-100) within a series' own volatility
/// history to a relative regime. Out-of-range values are clamped;
/// non-finite input classifies as `Unknown`.
pub fn classify_percentile(percentile: f64) -> VolatilityRegime {
    if !percentile.is_finite() {
        return VolatilityRegime::Unknown;
    }
    let p = percentile.clamp(0.0, 100.0);
    if p < 10.0 {
        VolatilityRegime::VeryLow
    } else if p < 30.0 {
        VolatilityRegime::Low
    } else if p < 70.0 {
        VolatilityRegime::Normal
    } else if p < 90.0 {
        VolatilityRegime::High
    } else {
        VolatilityRegime::Extreme
    }
}

/// Rolling per-bar realised volatility over windows of `window` log
/// returns. Returns an empty vector when `window < 2` or the series
/// does not contain enough valid returns for one full window.
pub fn rolling_volatility(closes: &[f64], window: usize) -> Vec<f64> {
    if window < 2 {
        return Vec::new();
    }
    let returns = log_returns(closes);
    if returns.len() < window {
        return Vec::new();
    }
    let mut series = Vec::with_capacity(returns.len() - window + 1);
    for chunk in returns.windows(window) {
        if let Some(vol) = std_dev(chunk) {
            series.push(vol);
        }
    }
    series
}

/// Percentage of `history` values less than or equal to `value`, in
/// `0.0..=100.0`. `None` for empty history or a non-finite value.
pub fn percentile_rank(value: f64, history: &[f64]) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let mut total = 0_usize;
    let mut at_or_below = 0_usize;
    for entry in history {
        if entry.is_finite() {
            total = total.saturating_add(1);
            if *entry <= value {
                at_or_below = at_or_below.saturating_add(1);
            }
        }
    }
    if total == 0 {
        None
    } else {
        Some(100.0 * at_or_below as f64 / total as f64)
    }
}

/// Ratio of short-window to long-window volatility. Above 1.0 means
/// volatility is expanding relative to its longer baseline. `None`
/// when either input is invalid or the baseline is zero.
pub fn volatility_ratio(short_vol: f64, long_vol: f64) -> Option<f64> {
    if !short_vol.is_finite() || !long_vol.is_finite() || short_vol < 0.0 || long_vol <= 0.0 {
        return None;
    }
    Some(short_vol / long_vol)
}

/// Classifies a closing-price series into a volatility regime.
///
/// The headline volatility uses the most recent `config.short_window`
/// log returns (fewer if the series is shorter, reflected in
/// [`RegimeReport::confidence`]). Percentile rank and z-score compare
/// that volatility against rolling readings from the same series,
/// capped at the most recent `config.long_window` readings.
///
/// Errors only on an invalid config, empty input, or fewer than two
/// usable log returns; individual invalid prices are skipped.
pub fn classify_closes(closes: &[f64], config: &RegimeConfig) -> Result<RegimeReport, RegimeError> {
    config.validate()?;
    if closes.is_empty() {
        return Err(RegimeError::EmptyInput);
    }
    let observations = closes.iter().filter(|c| c.is_finite() && **c > 0.0).count();
    let returns = log_returns(closes);
    if returns.len() < 2 {
        return Err(RegimeError::InsufficientData {
            needed: 3,
            got: observations,
        });
    }

    let recent_start = returns.len().saturating_sub(config.short_window);
    let recent = &returns[recent_start..];
    let realized = std_dev(recent).unwrap_or(0.0);
    let annualized = annualize_volatility(realized, config.periods_per_year).unwrap_or(0.0);

    let count = recent.len() as f64;
    let mean_abs = recent.iter().map(|r| r.abs()).sum::<f64>() / count;
    let max_abs = recent.iter().map(|r| r.abs()).fold(0.0_f64, f64::max);
    let downside_sq: f64 = recent
        .iter()
        .map(|r| if *r < 0.0 { r * r } else { 0.0 })
        .sum();
    let upside_sq: f64 = recent
        .iter()
        .map(|r| if *r > 0.0 { r * r } else { 0.0 })
        .sum();

    let mut history = rolling_volatility(closes, config.short_window);
    if history.len() > config.long_window {
        history = history.split_off(history.len() - config.long_window);
    }
    let percentile = percentile_rank(realized, &history);
    let z_score = match (mean(&history), std_dev(&history)) {
        (Some(avg), Some(spread)) if spread > 0.0 => Some((realized - avg) / spread),
        (Some(avg), Some(_)) if (realized - avg).abs() <= f64::EPSILON => Some(0.0),
        _ => None,
    };

    let confidence = (recent.len() as f64 / config.short_window as f64).clamp(0.0, 1.0);

    Ok(RegimeReport {
        regime: classify_volatility(annualized, config),
        realized_vol_per_period: realized,
        annualized_vol: annualized,
        mean_abs_log_return: mean_abs,
        max_abs_log_return: max_abs,
        downside_vol_per_period: (downside_sq / count).sqrt(),
        upside_vol_per_period: (upside_sq / count).sqrt(),
        percentile_rank: percentile,
        z_score,
        observations,
        returns_used: recent.len(),
        confidence,
    })
}

/// Classifies every prefix of the series, returning one regime per
/// input price. Early entries with fewer than two usable returns are
/// `Unknown`, as is every entry when the config is invalid.
pub fn classify_series(closes: &[f64], config: &RegimeConfig) -> Vec<VolatilityRegime> {
    let mut regimes = Vec::with_capacity(closes.len());
    for end in 0..closes.len() {
        let regime = match classify_closes(&closes[..=end], config) {
            Ok(report) => report.regime,
            Err(_) => VolatilityRegime::Unknown,
        };
        regimes.push(regime);
    }
    regimes
}

/// Average true range as a fraction of price over the last `window`
/// bars, a range-based cross-check on return-based volatility.
///
/// The three slices must have equal length; bars with non-finite
/// values, a non-positive close, or `high < low` are skipped.
/// Returns `None` when no usable bar remains or `window` is zero.
pub fn average_true_range_pct(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    window: usize,
) -> Option<f64> {
    if window == 0 || highs.len() != lows.len() || highs.len() != closes.len() {
        return None;
    }
    let mut ranges: Vec<f64> = Vec::new();
    for i in 1..closes.len() {
        let (high, low, close, prev_close) = (highs[i], lows[i], closes[i], closes[i - 1]);
        let valid = high.is_finite()
            && low.is_finite()
            && close.is_finite()
            && prev_close.is_finite()
            && close > 0.0
            && high >= low;
        if !valid {
            continue;
        }
        let true_range = (high - low)
            .max((high - prev_close).abs())
            .max((low - prev_close).abs());
        ranges.push(true_range / close);
    }
    if ranges.is_empty() {
        return None;
    }
    let start = ranges.len().saturating_sub(window);
    mean(&ranges[start..])
}

/// Classifies from an ATR reading: annualises `atr / price` as a
/// rough per-bar volatility proxy and applies the config bands.
/// `None` for invalid inputs.
pub fn classify_atr_ratio(atr: f64, price: f64, config: &RegimeConfig) -> Option<VolatilityRegime> {
    if !atr.is_finite() || !price.is_finite() || atr < 0.0 || price <= 0.0 {
        return None;
    }
    let annualized = annualize_volatility(atr / price, config.periods_per_year)?;
    Some(classify_volatility(annualized, config))
}

/// Counts of each regime in a classified series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RegimeSummary {
    /// Bars classified `Unknown`.
    pub unknown: usize,
    /// Bars classified `VeryLow`.
    pub very_low: usize,
    /// Bars classified `Low`.
    pub low: usize,
    /// Bars classified `Normal`.
    pub normal: usize,
    /// Bars classified `High`.
    pub high: usize,
    /// Bars classified `Extreme`.
    pub extreme: usize,
    /// Total bars summarised.
    pub total: usize,
}

impl RegimeSummary {
    /// The most frequent known regime; ties resolve to the calmer
    /// regime. Falls back to `Unknown` when only unknown bars exist,
    /// and `None` for an empty summary.
    pub fn dominant(&self) -> Option<VolatilityRegime> {
        if self.total == 0 {
            return None;
        }
        let known = [
            (VolatilityRegime::VeryLow, self.very_low),
            (VolatilityRegime::Low, self.low),
            (VolatilityRegime::Normal, self.normal),
            (VolatilityRegime::High, self.high),
            (VolatilityRegime::Extreme, self.extreme),
        ];
        let mut best: Option<(VolatilityRegime, usize)> = None;
        for (regime, count) in known {
            let better = match best {
                None => true,
                Some((_, best_count)) => count > best_count,
            };
            if count > 0 && better {
                best = Some((regime, count));
            }
        }
        match best {
            Some((regime, _)) => Some(regime),
            None => Some(VolatilityRegime::Unknown),
        }
    }

    /// Fraction of bars in an elevated (`High`/`Extreme`) regime,
    /// in `0.0..=1.0`; 0.0 for an empty summary.
    pub fn elevated_fraction(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.high + self.extreme) as f64 / self.total as f64
        }
    }
}

/// Tallies a slice of regimes into a [`RegimeSummary`].
pub fn summarize_regimes(regimes: &[VolatilityRegime]) -> RegimeSummary {
    let mut summary = RegimeSummary::default();
    for regime in regimes {
        summary.total = summary.total.saturating_add(1);
        match regime {
            VolatilityRegime::Unknown => summary.unknown = summary.unknown.saturating_add(1),
            VolatilityRegime::VeryLow => summary.very_low = summary.very_low.saturating_add(1),
            VolatilityRegime::Low => summary.low = summary.low.saturating_add(1),
            VolatilityRegime::Normal => summary.normal = summary.normal.saturating_add(1),
            VolatilityRegime::High => summary.high = summary.high.saturating_add(1),
            VolatilityRegime::Extreme => summary.extreme = summary.extreme.saturating_add(1),
        }
    }
    summary
}

/// Number of times the regime changes between consecutive entries,
/// ignoring transitions into or out of `Unknown`.
pub fn count_transitions(regimes: &[VolatilityRegime]) -> usize {
    let mut transitions = 0_usize;
    let mut previous: Option<VolatilityRegime> = None;
    for regime in regimes {
        if *regime == VolatilityRegime::Unknown {
            continue;
        }
        if let Some(prev) = previous {
            if prev != *regime {
                transitions = transitions.saturating_add(1);
            }
        }
        previous = Some(*regime);
    }
    transitions
}

/// Stateful classifier with hysteresis: a new regime must be observed
/// `confirm_bars` times in a row before it replaces the current one,
/// which keeps downstream logic from flapping on one noisy bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeTracker {
    /// Configuration used by [`RegimeTracker::update_closes`].
    pub config: RegimeConfig,
    /// Consecutive observations required to accept a regime change.
    pub confirm_bars: usize,
    /// The currently accepted regime.
    pub current: VolatilityRegime,
    /// A candidate regime awaiting confirmation, if any.
    pub pending: Option<VolatilityRegime>,
    /// Consecutive observations of the pending candidate so far.
    pub pending_count: usize,
    /// Accepted regime changes since creation or the last reset.
    pub transitions: usize,
}

impl RegimeTracker {
    /// Creates a tracker in the `Unknown` state. `confirm_bars` is
    /// clamped to at least 1.
    pub fn new(config: RegimeConfig, confirm_bars: usize) -> Self {
        RegimeTracker {
            config,
            confirm_bars: confirm_bars.max(1),
            current: VolatilityRegime::Unknown,
            pending: None,
            pending_count: 0,
            transitions: 0,
        }
    }

    /// Feeds one candidate regime and returns the accepted regime.
    ///
    /// The first known candidate is accepted immediately; later
    /// changes need `confirm_bars` consecutive observations.
    /// `Unknown` candidates are ignored.
    pub fn update_regime(&mut self, candidate: VolatilityRegime) -> VolatilityRegime {
        if candidate == VolatilityRegime::Unknown {
            return self.current;
        }
        if self.current == VolatilityRegime::Unknown {
            self.current = candidate;
            self.pending = None;
            self.pending_count = 0;
            return self.current;
        }
        if candidate == self.current {
            self.pending = None;
            self.pending_count = 0;
            return self.current;
        }
        if self.pending == Some(candidate) {
            self.pending_count = self.pending_count.saturating_add(1);
        } else {
            self.pending = Some(candidate);
            self.pending_count = 1;
        }
        if self.pending_count >= self.confirm_bars {
            self.current = candidate;
            self.pending = None;
            self.pending_count = 0;
            self.transitions = self.transitions.saturating_add(1);
        }
        self.current
    }

    /// Classifies `closes` and feeds the result through the
    /// hysteresis filter, returning the accepted regime.
    pub fn update_closes(&mut self, closes: &[f64]) -> Result<VolatilityRegime, RegimeError> {
        let report = classify_closes(closes, &self.config)?;
        Ok(self.update_regime(report.regime))
    }

    /// Returns the tracker to its initial `Unknown` state, keeping
    /// the configuration and confirmation requirement.
    pub fn reset(&mut self) {
        self.current = VolatilityRegime::Unknown;
        self.pending = None;
        self.pending_count = 0;
        self.transitions = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64, epsilon: f64) {
        assert!(
            (actual - expected).abs() <= epsilon,
            "expected {expected}, got {actual}"
        );
    }

    fn alternating(start: f64, step_pct: f64, bars: usize) -> Vec<f64> {
        let mut closes = Vec::with_capacity(bars);
        let mut price = start;
        for i in 0..bars {
            closes.push(price);
            if i % 2 == 0 {
                price *= 1.0 + step_pct;
            } else {
                price /= 1.0 + step_pct;
            }
        }
        closes
    }

    #[test]
    fn calm_series_classifies_very_low() {
        let closes = alternating(100.0, 0.001, 40);
        let report = classify_closes(&closes, &RegimeConfig::default())
            .expect("calm series should classify");
        assert_eq!(report.regime, VolatilityRegime::VeryLow);
        assert!(report.regime.is_calm());
        assert!(report.annualized_vol < 0.15);
        assert_close(report.confidence, 1.0, 1e-9);
        assert!(report.has_full_window());
        assert_eq!(report.returns_used, 20);
    }

    #[test]
    fn wild_series_classifies_extreme() {
        let closes = alternating(100.0, 0.10, 40);
        let report = classify_closes(&closes, &RegimeConfig::default())
            .expect("wild series should classify");
        assert_eq!(report.regime, VolatilityRegime::Extreme);
        assert!(report.regime.is_elevated());
        assert!(report.annualized_vol >= 1.20);
        assert_close(report.max_abs_log_return, 1.10_f64.ln(), 1e-9);
        assert_close(report.regime.suggested_exposure_scale(), 0.25, 1e-9);
    }

    #[test]
    fn empty_and_short_inputs_error_without_panicking() {
        let config = RegimeConfig::default();
        assert_eq!(classify_closes(&[], &config), Err(RegimeError::EmptyInput));
        assert!(matches!(
            classify_closes(&[100.0, 101.0], &config),
            Err(RegimeError::InsufficientData { needed: 3, got: 2 })
        ));
        assert!(matches!(
            classify_closes(&[f64::NAN, -5.0, 0.0], &config),
            Err(RegimeError::InsufficientData { .. })
        ));
        assert!(rolling_volatility(&[100.0], 20).is_empty());
        assert!(rolling_volatility(&alternating(100.0, 0.01, 30), 1).is_empty());
        assert_eq!(percentile_rank(1.0, &[]), None);
        assert_eq!(realized_volatility(&[0.01]), None);
    }

    #[test]
    fn invalid_config_is_rejected() {
        let mut config = RegimeConfig::default();
        config.low_max = config.very_low_max;
        assert!(matches!(
            config.validate(),
            Err(RegimeError::InvalidConfig(_))
        ));
        let closes = alternating(100.0, 0.01, 30);
        assert!(matches!(
            classify_closes(&closes, &config),
            Err(RegimeError::InvalidConfig(_))
        ));
        let series = classify_series(&closes, &config);
        assert!(series.iter().all(|r| *r == VolatilityRegime::Unknown));
    }

    #[test]
    fn percentile_and_z_score_reflect_recent_spike() {
        let mut closes = alternating(100.0, 0.002, 80);
        let spike = alternating(*closes.last().unwrap(), 0.08, 25);
        closes.extend_from_slice(&spike[1..]);
        let report = classify_closes(&closes, &RegimeConfig::default())
            .expect("spiked series should classify");
        let percentile = report.percentile_rank.expect("history should exist");
        assert!(percentile > 90.0, "percentile was {percentile}");
        let z = report.z_score.expect("z-score should exist");
        assert!(z > 0.0, "z-score was {z}");
        assert_eq!(classify_percentile(percentile), VolatilityRegime::Extreme);
        assert_close(
            percentile_rank(2.0, &[1.0, 2.0, 3.0, 4.0]).unwrap(),
            50.0,
            1e-9,
        );
    }

    #[test]
    fn tracker_requires_confirmation_before_switching() {
        let mut tracker = RegimeTracker::new(RegimeConfig::default(), 3);
        assert_eq!(
            tracker.update_regime(VolatilityRegime::Low),
            VolatilityRegime::Low
        );
        assert_eq!(
            tracker.update_regime(VolatilityRegime::High),
            VolatilityRegime::Low
        );
        assert_eq!(
            tracker.update_regime(VolatilityRegime::Unknown),
            VolatilityRegime::Low
        );
        assert_eq!(
            tracker.update_regime(VolatilityRegime::High),
            VolatilityRegime::Low
        );
        assert_eq!(
            tracker.update_regime(VolatilityRegime::High),
            VolatilityRegime::High
        );
        assert_eq!(tracker.transitions, 1);
        tracker.reset();
        assert_eq!(tracker.current, VolatilityRegime::Unknown);
        assert_eq!(tracker.transitions, 0);
    }

    #[test]
    fn atr_cross_check_and_summary_helpers() {
        let config = RegimeConfig::default();
        let highs = [101.0, 102.0, 101.5, 103.0];
        let lows = [99.0, 100.0, 100.5, 101.0];
        let closes = [100.0, 101.0, 101.0, 102.0];
        let atr_pct = average_true_range_pct(&highs, &lows, &closes, 3).expect("atr pct");
        assert!(atr_pct > 0.0 && atr_pct < 0.05);
        assert_eq!(average_true_range_pct(&highs, &lows, &closes[..3], 3), None);
        assert_eq!(classify_atr_ratio(-1.0, 100.0, &config), None);
        assert_eq!(
            classify_atr_ratio(0.1, 100.0, &config),
            Some(VolatilityRegime::VeryLow)
        );

        let regimes = [
            VolatilityRegime::Unknown,
            VolatilityRegime::Low,
            VolatilityRegime::Low,
            VolatilityRegime::High,
            VolatilityRegime::Extreme,
        ];
        let summary = summarize_regimes(&regimes);
        assert_eq!(summary.total, 5);
        assert_eq!(summary.dominant(), Some(VolatilityRegime::Low));
        assert_close(summary.elevated_fraction(), 0.4, 1e-9);
        assert_eq!(count_transitions(&regimes), 2);
        assert_eq!(summarize_regimes(&[]).dominant(), None);
    }

    #[test]
    fn series_classification_aligns_with_input() {
        let closes = alternating(100.0, 0.02, 30);
        let config = RegimeConfig::default();
        let series = classify_series(&closes, &config);
        assert_eq!(series.len(), closes.len());
        assert_eq!(series[0], VolatilityRegime::Unknown);
        let direct = classify_closes(&closes, &config).expect("should classify");
        assert_eq!(*series.last().unwrap(), direct.regime);
        assert_eq!(direct.regime, VolatilityRegime::Normal);
        assert!(volatility_ratio(0.04, 0.02).is_some());
        assert_eq!(volatility_ratio(0.04, 0.0), None);
    }
}
