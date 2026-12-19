//! Realized volatility per window and low/normal/high regime buckets.
//!
//! Realized volatility is the population standard deviation of per-bar
//! log returns `ln(close[i] / close[i - 1])` over a window, reported
//! per bar unless [`annualized_volatility`] is applied. For BTCUSDT
//! 15-minute bars, [`DEFAULT_WINDOW`] returns are one day and
//! [`BARS_PER_YEAR_15M`] annualizes a per-bar value.
//!
//! [`RegimeThresholds`] buckets a volatility into low, normal, or high.
//! Tercile thresholds describe the sample they came from; deriving them
//! from the data then bucketed leaks future information if used as a
//! signal, so walk-forward work must derive them on training data only.
//! This module is descriptive only: no forecast, no profitability claim.
//!
//! Invalid closes (non-finite or non-positive) never panic: they yield
//! `None` returns and poison any window containing them. A zero window
//! yields no values.

/// Default window, in log returns: one day of 15-minute bars.
pub const DEFAULT_WINDOW: usize = 96;
/// Bars in a 365-day year of 15-minute bars (continuous market).
pub const BARS_PER_YEAR_15M: f64 = 35_040.0;
/// Default inclusive upper bound of the low regime, per bar. A
/// descriptive default, not a tuned or validated cutoff.
pub const DEFAULT_LOW_MAX: f64 = 0.002;
/// Default inclusive lower bound of the high regime, per bar. A
/// descriptive default, not a tuned or validated cutoff.
pub const DEFAULT_HIGH_MIN: f64 = 0.005;
/// Volatility regime bucket for one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VolRegime {
    Low,
    Normal,
    High,
}

impl VolRegime {
    /// Short lowercase label: `"low"`, `"normal"`, or `"high"`.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }
}

/// Cutoffs separating low, normal, and high regimes: at or below
/// `low_max` is low, at or above `high_min` is high, else normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeThresholds {
    pub low_max: f64,
    pub high_min: f64,
}

impl Default for RegimeThresholds {
    fn default() -> Self {
        Self {
            low_max: DEFAULT_LOW_MAX,
            high_min: DEFAULT_HIGH_MIN,
        }
    }
}

impl RegimeThresholds {
    /// Creates thresholds, or `None` unless finite and
    /// `0.0 <= low_max < high_min`.
    pub fn new(low_max: f64, high_min: f64) -> Option<Self> {
        let ok = low_max.is_finite() && high_min.is_finite();
        if ok && low_max >= 0.0 && low_max < high_min {
            Some(Self { low_max, high_min })
        } else {
            None
        }
    }
    /// Thresholds from the terciles of `volatilities`, ignoring invalid
    /// entries. `None` with fewer than three valid values or when the
    /// terciles give no strict split (e.g. a constant series).
    pub fn from_terciles(volatilities: &[f64]) -> Option<Self> {
        let mut valid: Vec<f64> = volatilities
            .iter()
            .copied()
            .filter(|v| is_valid_volatility(*v))
            .collect();
        if valid.len() < 3 {
            return None;
        }
        valid.sort_by(|a, b| a.total_cmp(b));
        let low_max = quantile_sorted(&valid, 1.0 / 3.0)?;
        let high_min = quantile_sorted(&valid, 2.0 / 3.0)?;
        Self::new(low_max, high_min)
    }
    /// Buckets one volatility, or `None` when invalid.
    pub fn classify(&self, volatility: f64) -> Option<VolRegime> {
        if !is_valid_volatility(volatility) {
            None
        } else if volatility <= self.low_max {
            Some(VolRegime::Low)
        } else if volatility >= self.high_min {
            Some(VolRegime::High)
        } else {
            Some(VolRegime::Normal)
        }
    }
}

/// Whether `volatility` is usable: finite and non-negative.
pub fn is_valid_volatility(volatility: f64) -> bool {
    volatility.is_finite() && volatility >= 0.0
}

/// Whether `close` is usable: finite and strictly positive.
pub fn is_valid_close(close: f64) -> bool {
    close.is_finite() && close > 0.0
}

/// Log return `ln(current / previous)`, or `None` if either close is
/// invalid.
pub fn log_return(previous: f64, current: f64) -> Option<f64> {
    if is_valid_close(previous) && is_valid_close(current) {
        let value = (current / previous).ln();
        value.is_finite().then_some(value)
    } else {
        None
    }
}

/// Log returns aligned with `closes`: index `i` is the return into bar
/// `i`, so index 0 and returns touching an invalid close are `None`.
pub fn log_returns(closes: &[f64]) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(closes.len());
    let mut previous: Option<f64> = None;
    for &close in closes {
        out.push(previous.and_then(|prev| log_return(prev, close)));
        previous = Some(close);
    }
    out
}

/// Realized volatility of log returns: population standard deviation.
/// `None` for empty input or any non-finite return; one return is 0.0.
pub fn realized_volatility_of_returns(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() || returns.iter().any(|r| !r.is_finite()) {
        return None;
    }
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let variance = returns.iter().map(|r| (r - mean) * (r - mean)).sum::<f64>() / n;
    let volatility = variance.max(0.0).sqrt();
    volatility.is_finite().then_some(volatility)
}

/// Realized volatility over a whole close series, or `None` with fewer
/// than two closes or any invalid close.
pub fn realized_volatility(closes: &[f64]) -> Option<f64> {
    if closes.len() < 2 {
        return None;
    }
    let returns: Option<Vec<f64>> = log_returns(closes).into_iter().skip(1).collect();
    realized_volatility_of_returns(&returns?)
}

/// Annualizes per-bar volatility: `volatility * sqrt(bars_per_year)`.
/// A scaling convention assuming independent returns, not a prediction.
pub fn annualized_volatility(volatility: f64, bars_per_year: f64) -> Option<f64> {
    if is_valid_volatility(volatility) && bars_per_year.is_finite() && bars_per_year > 0.0 {
        let value = volatility * bars_per_year.sqrt();
        value.is_finite().then_some(value)
    } else {
        None
    }
}

/// Rolling realized volatility aligned with `closes`: index `i` covers
/// the `window` returns ending at bar `i` (first value at `window`).
/// Windows containing an invalid close, and all positions when
/// `window == 0`, are `None`.
pub fn rolling_realized_volatility(closes: &[f64], window: usize) -> Vec<Option<f64>> {
    let returns = log_returns(closes);
    let mut out = vec![None; closes.len()];
    if window == 0 || closes.len() <= window {
        return out;
    }
    let (mut sum, mut sum_sq, mut invalid) = (0.0_f64, 0.0_f64, 0_usize);
    for (index, value) in returns.iter().enumerate().skip(1) {
        match value {
            Some(r) => {
                sum += r;
                sum_sq += r * r;
            }
            None => invalid = invalid.saturating_add(1),
        }
        if index > window {
            match returns.get(index - window) {
                Some(Some(r)) => {
                    sum -= r;
                    sum_sq -= r * r;
                }
                _ => invalid = invalid.saturating_sub(1),
            }
        }
        if index >= window && invalid == 0 {
            let n = window as f64;
            let mean = sum / n;
            let volatility = (sum_sq / n - mean * mean).max(0.0).sqrt();
            if volatility.is_finite() {
                if let Some(slot) = out.get_mut(index) {
                    *slot = Some(volatility);
                }
            }
        }
    }
    out
}

/// One non-overlapping window of log returns and its volatility.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowVolatility {
    pub start_index: usize,
    pub end_index: usize,
    pub return_count: usize,
    pub volatility: Option<f64>,
}

impl WindowVolatility {
    /// Regime of this window under `thresholds`, if it has a volatility.
    pub fn regime(&self, thresholds: RegimeThresholds) -> Option<VolRegime> {
        self.volatility.and_then(|v| thresholds.classify(v))
    }
}

/// Splits log returns into consecutive non-overlapping windows of
/// `window` returns, reporting each window's volatility. Only full
/// windows are returned; a trailing partial window is dropped.
pub fn window_volatilities(closes: &[f64], window: usize) -> Vec<WindowVolatility> {
    if window == 0 || closes.len() <= window {
        return Vec::new();
    }
    let returns = log_returns(closes);
    let mut out = Vec::with_capacity(closes.len() / window);
    let mut start = 1_usize;
    while start + window - 1 < returns.len() {
        let end = start + window - 1;
        let slice: Option<Vec<f64>> = returns
            .get(start..=end)
            .and_then(|part| part.iter().copied().collect());
        out.push(WindowVolatility {
            start_index: start,
            end_index: end,
            return_count: window,
            volatility: slice.and_then(|v| realized_volatility_of_returns(&v)),
        });
        start += window;
    }
    out
}

/// Buckets each volatility under `thresholds`, preserving alignment.
pub fn classify_volatilities(
    volatilities: &[Option<f64>],
    thresholds: RegimeThresholds,
) -> Vec<Option<VolRegime>> {
    volatilities
        .iter()
        .map(|v| v.and_then(|x| thresholds.classify(x)))
        .collect()
}

/// How many windows fell into each regime bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RegimeCounts {
    pub low: usize,
    pub normal: usize,
    pub high: usize,
    pub unclassified: usize,
}

impl RegimeCounts {
    /// Total windows seen, classified and unclassified.
    pub fn total(&self) -> usize {
        self.classified().saturating_add(self.unclassified)
    }
    /// Windows that received a regime.
    pub fn classified(&self) -> usize {
        self.low
            .saturating_add(self.normal)
            .saturating_add(self.high)
    }
    /// Count for one regime.
    pub fn count(&self, regime: VolRegime) -> usize {
        match regime {
            VolRegime::Low => self.low,
            VolRegime::Normal => self.normal,
            VolRegime::High => self.high,
        }
    }
    /// Fraction of classified windows in `regime`, or `None` when
    /// nothing was classified.
    pub fn fraction(&self, regime: VolRegime) -> Option<f64> {
        let classified = self.classified();
        (classified > 0).then(|| self.count(regime) as f64 / classified as f64)
    }
}

/// Counts regimes over `volatilities` under `thresholds`.
pub fn count_regimes(volatilities: &[Option<f64>], thresholds: RegimeThresholds) -> RegimeCounts {
    let mut counts = RegimeCounts::default();
    for value in volatilities {
        match value.and_then(|v| thresholds.classify(v)) {
            Some(VolRegime::Low) => counts.low = counts.low.saturating_add(1),
            Some(VolRegime::Normal) => counts.normal = counts.normal.saturating_add(1),
            Some(VolRegime::High) => counts.high = counts.high.saturating_add(1),
            None => counts.unclassified = counts.unclassified.saturating_add(1),
        }
    }
    counts
}

/// Linearly interpolated quantile of an ascending-sorted slice; `q` is
/// clamped to `0.0..=1.0`, empty input gives `None`.
fn quantile_sorted(sorted: &[f64], q: f64) -> Option<f64> {
    let first = *sorted.first()?;
    if sorted.len() == 1 {
        return Some(first);
    }
    let position = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    let lower_value = *sorted.get(lower)?;
    let upper_value = *sorted.get(upper)?;
    Some(lower_value + (upper_value - lower_value) * (position - lower as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn approx(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }
    #[test]
    fn log_returns_align_and_skip_invalid() {
        let returns = log_returns(&[100.0, 110.0, 99.0]);
        assert!(returns[0].is_none());
        approx(returns[1], 1.1_f64.ln());
        approx(returns[2], 0.9_f64.ln());
        assert!(log_return(0.0, 100.0).is_none());
        assert!(log_return(100.0, f64::NAN).is_none());
        let gap = log_returns(&[100.0, f64::NAN, 110.0, 121.0]);
        assert!(gap[1].is_none() && gap[2].is_none());
        approx(gap[3], 1.1_f64.ln());
    }
    #[test]
    fn realized_volatility_is_population_stdev() {
        approx(
            realized_volatility_of_returns(&[0.01, -0.01, 0.01, -0.01]),
            0.01,
        );
        approx(realized_volatility(&[100.0, 110.0, 121.0, 133.1]), 0.0);
        approx(realized_volatility(&[50.0, 50.0, 50.0]), 0.0);
        assert!(realized_volatility_of_returns(&[]).is_none());
        assert!(realized_volatility_of_returns(&[0.01, f64::NAN]).is_none());
        assert!(realized_volatility(&[100.0]).is_none());
        assert!(realized_volatility(&[100.0, 0.0, 110.0]).is_none());
    }
    #[test]
    fn rolling_matches_batch_and_recovers_after_invalid() {
        let closes = [100.0, 102.0, 101.0, 105.0, 103.0, 108.0];
        let rolling = rolling_realized_volatility(&closes, 3);
        assert!(rolling[..3].iter().all(|v| v.is_none()));
        let returns: Vec<f64> = log_returns(&closes)
            .into_iter()
            .skip(1)
            .collect::<Option<Vec<f64>>>()
            .expect("all valid");
        approx(
            rolling[3],
            realized_volatility_of_returns(&returns[0..3]).expect("v"),
        );
        approx(
            rolling[5],
            realized_volatility_of_returns(&returns[2..5]).expect("v"),
        );
        assert!(rolling_realized_volatility(&closes, 0)
            .iter()
            .all(|v| v.is_none()));
        assert!(rolling_realized_volatility(&[], 3).is_empty());
        let bad = [100.0, 101.0, f64::NAN, 102.0, 103.0, 104.0, 105.0];
        let rolling = rolling_realized_volatility(&bad, 2);
        assert!(rolling[2].is_none() && rolling[3].is_none() && rolling[4].is_none());
        assert!(rolling[5].is_some() && rolling[6].is_some());
    }
    #[test]
    fn thresholds_validate_and_classify_boundaries() {
        let t = RegimeThresholds::new(0.002, 0.005).expect("valid");
        assert_eq!(t.classify(0.002), Some(VolRegime::Low));
        assert_eq!(t.classify(0.003), Some(VolRegime::Normal));
        assert_eq!(t.classify(0.005), Some(VolRegime::High));
        assert_eq!(t.classify(-0.001), None);
        assert_eq!(t.classify(f64::NAN), None);
        assert!(RegimeThresholds::new(0.005, 0.002).is_none());
        assert!(RegimeThresholds::new(0.003, 0.003).is_none());
        assert!(RegimeThresholds::new(-0.001, 0.005).is_none());
        assert_eq!(VolRegime::Low.label(), "low");
        approx(Some(RegimeThresholds::default().low_max), DEFAULT_LOW_MAX);
    }
    #[test]
    fn tercile_thresholds_split_sample() {
        let vols = [0.001, 0.002, 0.003, 0.004, 0.005, 0.006];
        let t = RegimeThresholds::from_terciles(&vols).expect("split");
        approx(Some(t.low_max), 0.002 + 0.001 * (2.0 / 3.0));
        approx(Some(t.high_min), 0.004 + 0.001 * (1.0 / 3.0));
        assert_eq!(t.classify(0.001), Some(VolRegime::Low));
        assert_eq!(t.classify(0.006), Some(VolRegime::High));
        assert!(RegimeThresholds::from_terciles(&[0.003, 0.003, 0.003]).is_none());
        assert!(RegimeThresholds::from_terciles(&[0.001, 0.009]).is_none());
        assert!(RegimeThresholds::from_terciles(&[f64::NAN, 0.001, 0.003, 0.007]).is_some());
    }
    #[test]
    fn non_overlapping_windows_drop_partial_tail() {
        let closes = [100.0, 101.0, 99.0, 102.0, 98.0, 103.0, 97.0, 104.0, 96.0];
        let windows = window_volatilities(&closes, 3);
        assert_eq!(windows.len(), 2);
        assert_eq!((windows[0].start_index, windows[0].end_index), (1, 3));
        assert_eq!((windows[1].start_index, windows[1].end_index), (4, 6));
        assert!(windows[0].volatility.is_some());
        assert!(windows[0].regime(RegimeThresholds::default()).is_some());
        assert!(window_volatilities(&closes, 0).is_empty());
        assert!(window_volatilities(&closes, 20).is_empty());
    }
    #[test]
    fn counts_and_fractions() {
        let t = RegimeThresholds::new(0.002, 0.005).expect("valid");
        let vols = [
            Some(0.001),
            Some(0.003),
            Some(0.004),
            Some(0.009),
            None,
            Some(f64::NAN),
        ];
        assert_eq!(
            classify_volatilities(&vols, t),
            vec![
                Some(VolRegime::Low),
                Some(VolRegime::Normal),
                Some(VolRegime::Normal),
                Some(VolRegime::High),
                None,
                None
            ]
        );
        let counts = count_regimes(&vols, t);
        assert_eq!(
            (counts.low, counts.normal, counts.high, counts.unclassified),
            (1, 2, 1, 2)
        );
        assert_eq!(counts.total(), 6);
        approx(counts.fraction(VolRegime::Normal), 0.5);
        assert_eq!(RegimeCounts::default().fraction(VolRegime::Low), None);
    }
    #[test]
    fn annualized_scaling() {
        approx(annualized_volatility(0.01, 10_000.0), 1.0);
        approx(
            annualized_volatility(0.002, BARS_PER_YEAR_15M),
            0.002 * BARS_PER_YEAR_15M.sqrt(),
        );
        assert!(annualized_volatility(-0.01, 100.0).is_none());
        assert!(annualized_volatility(0.01, 0.0).is_none());
    }
}
