//! ATR volatility gate for the RSI + regime-filter strategy variant.
//!
//! The gate is open when `atr(period) / close <= threshold_bps / 10_000`.
//! The Step 5 regime variant uses ATR14 with a ratio of `0.004`, i.e.
//! 40 bps, which is the default here. ATR uses Wilder smoothing: the
//! first value is the mean of the first `period` true ranges at index
//! `period - 1` (bar 0's true range is `high - low`), then
//! `atr = (atr * (period - 1) + tr) / period`.
//!
//! Output index `i` only uses bars up to and including `i` (fill at the
//! next open or later). Warm-up is `None` /
//! [`GateState::InsufficientData`], never a partial estimate; the gate
//! is fail-closed, and an invalid bar resets ATR to warm-up.
//!
//! Percentile helpers describe or calibrate a threshold from ATR-in-bps
//! values. A percentile over a whole series leaks future information if
//! applied inside that series: calibrate on a training slice only, or
//! use the trailing rank, which only looks backwards. This module makes
//! no claim that gating improves returns; it implements the filter.

use std::cmp::Ordering;

/// Default ATR period for the Step 5 regime variant.
pub const DEFAULT_ATR_PERIOD: usize = 14;
/// Default threshold in basis points: 40 bps = a ratio of `0.004`.
pub const DEFAULT_THRESHOLD_BPS: f64 = 40.0;
/// Basis points in a unit ratio (`1.0` = 10,000 bps).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// One closed bar, reduced to the fields ATR needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OhlcBar {
    /// Highest traded price of the bar.
    pub high: f64,
    /// Lowest traded price of the bar.
    pub low: f64,
    /// Closing price of the bar.
    pub close: f64,
}

impl OhlcBar {
    /// Creates a bar from its high, low, and close.
    pub fn new(high: f64, low: f64, close: f64) -> Self {
        Self { high, low, close }
    }
}

/// True range: the largest of `high - low`, `|high - prev_close|`, and
/// `|low - prev_close|`, so inter-bar gaps count as range. With no
/// previous close it is just `high - low`. Returns `None` for
/// non-finite inputs, `high < low`, or any non-positive price.
pub fn true_range(high: f64, low: f64, prev_close: Option<f64>) -> Option<f64> {
    if !high.is_finite() || !low.is_finite() || high < low || low <= 0.0 {
        return None;
    }
    match prev_close {
        None => Some(high - low),
        Some(prev) if prev.is_finite() && prev > 0.0 => Some(
            (high - low)
                .max((high - prev).abs())
                .max((low - prev).abs()),
        ),
        Some(_) => None,
    }
}

/// Wilder ATR series over `bars`; same length as `bars`. Entry `i` is
/// `Some(atr)` once `period` consecutive valid true ranges have been
/// seen, otherwise `None`. A `period` of zero yields `None` everywhere.
pub fn atr_series(bars: &[OhlcBar], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; bars.len()];
    if period == 0 {
        return out;
    }
    let mut seed_sum = 0.0_f64;
    let mut seed_count = 0_usize;
    let mut current: Option<f64> = None;
    for (i, bar) in bars.iter().enumerate() {
        let prev_close = if i == 0 {
            None
        } else {
            Some(bars[i - 1].close)
        };
        match true_range(bar.high, bar.low, prev_close) {
            None => {
                seed_sum = 0.0;
                seed_count = 0;
                current = None;
            }
            Some(tr) => match current {
                Some(prev_atr) => {
                    let p = period as f64;
                    current = Some((prev_atr * (p - 1.0) + tr) / p);
                }
                None => {
                    seed_sum += tr;
                    seed_count += 1;
                    if seed_count == period {
                        current = Some(seed_sum / period as f64);
                    }
                }
            },
        }
        out[i] = current;
    }
    out
}

/// `atr / close` as a unit ratio, or `None` if `atr` is negative or
/// non-finite, or `close` is non-positive or non-finite.
pub fn atr_ratio(atr: f64, close: f64) -> Option<f64> {
    if atr.is_finite() && atr >= 0.0 && close.is_finite() && close > 0.0 {
        Some(atr / close)
    } else {
        None
    }
}

/// `atr / close` in basis points; see [`atr_ratio`]. `0.004` is 40 bps.
pub fn atr_bps(atr: f64, close: f64) -> Option<f64> {
    atr_ratio(atr, close).map(|ratio| ratio * BPS_PER_UNIT)
}

/// ATR as a ratio of close for every bar; `None` during warm-up.
pub fn atr_ratio_series(bars: &[OhlcBar], period: usize) -> Vec<Option<f64>> {
    atr_series(bars, period)
        .iter()
        .zip(bars.iter())
        .map(|(atr, bar)| atr.and_then(|value| atr_ratio(value, bar.close)))
        .collect()
}

/// ATR in basis points of close for every bar; see [`atr_ratio_series`].
pub fn atr_bps_series(bars: &[OhlcBar], period: usize) -> Vec<Option<f64>> {
    atr_series(bars, period)
        .iter()
        .zip(bars.iter())
        .map(|(atr, bar)| atr.and_then(|value| atr_bps(value, bar.close)))
        .collect()
}

/// State of the volatility gate at one bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateState {
    /// `atr / close <= threshold`: the filter allows trading.
    Open,
    /// Volatility is above the threshold: the filter blocks it.
    Closed,
    /// ATR is still warming up (or was reset by an invalid bar).
    InsufficientData,
    /// Threshold, ATR, or close was not usable (negative/non-finite
    /// threshold, negative ATR, non-positive/non-finite close).
    InvalidInput,
}

/// Classifies one bar against `threshold_bps`. Inclusive: ATR exactly
/// at the threshold is [`GateState::Open`].
pub fn classify_gate(atr: Option<f64>, close: f64, threshold_bps: f64) -> GateState {
    if !threshold_bps.is_finite() || threshold_bps < 0.0 {
        return GateState::InvalidInput;
    }
    match atr {
        None => GateState::InsufficientData,
        Some(value) => match atr_bps(value, close) {
            Some(bps) if bps <= threshold_bps => GateState::Open,
            Some(_) => GateState::Closed,
            None => GateState::InvalidInput,
        },
    }
}

/// Fail-closed boolean form of [`classify_gate`].
pub fn gate_open(atr: Option<f64>, close: f64, threshold_bps: f64) -> bool {
    classify_gate(atr, close, threshold_bps) == GateState::Open
}

/// Validated gate configuration: ATR period and threshold in bps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtrGateConfig {
    period: usize,
    threshold_bps: f64,
}

impl AtrGateConfig {
    /// Creates a config, or `None` for `period == 0` / bad threshold.
    pub fn new(period: usize, threshold_bps: f64) -> Option<Self> {
        if period == 0 || !threshold_bps.is_finite() || threshold_bps < 0.0 {
            None
        } else {
            Some(Self {
                period,
                threshold_bps,
            })
        }
    }

    /// Creates a config from a unit-ratio threshold, e.g. `0.004`.
    pub fn from_ratio(period: usize, threshold_ratio: f64) -> Option<Self> {
        Self::new(period, threshold_ratio * BPS_PER_UNIT)
    }

    /// The ATR period.
    pub fn period(&self) -> usize {
        self.period
    }

    /// The gate threshold in basis points.
    pub fn threshold_bps(&self) -> f64 {
        self.threshold_bps
    }

    /// The gate threshold as a unit ratio (`0.004` for 40 bps).
    pub fn threshold_ratio(&self) -> f64 {
        self.threshold_bps / BPS_PER_UNIT
    }
}

impl Default for AtrGateConfig {
    /// ATR14 with a 40 bps (0.004 ratio) threshold.
    fn default() -> Self {
        Self {
            period: DEFAULT_ATR_PERIOD,
            threshold_bps: DEFAULT_THRESHOLD_BPS,
        }
    }
}

/// Gate state for every bar under `config` (closed-bar convention:
/// entry `i` uses only bars up to and including `i`).
pub fn atr_gate_series(bars: &[OhlcBar], config: AtrGateConfig) -> Vec<GateState> {
    atr_series(bars, config.period())
        .iter()
        .zip(bars.iter())
        .map(|(&atr, bar)| classify_gate(atr, bar.close, config.threshold_bps()))
        .collect()
}

/// The `p`-th percentile of `values` (`p` in `0.0..=100.0`), linear
/// interpolation between closest ranks ("type 7"). Non-finite values
/// are ignored; `None` if none remain or `p` is out of range.
pub fn percentile(values: &[f64], p: f64) -> Option<f64> {
    if !p.is_finite() || !(0.0..=100.0).contains(&p) {
        return None;
    }
    let mut finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return None;
    }
    finite.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    if finite.len() == 1 {
        return Some(finite[0]);
    }
    let rank = p / 100.0 * (finite.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    Some(finite[lower] + (rank - lower as f64) * (finite[upper] - finite[lower]))
}

/// Percentile rank of `value`: percentage of finite values less than
/// or equal to it, in `0.0..=100.0`. `None` if `value` is non-finite
/// or no finite values remain.
pub fn percentile_rank(values: &[f64], value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let mut total = 0_usize;
    let mut at_or_below = 0_usize;
    for &candidate in values {
        if candidate.is_finite() {
            total += 1;
            if candidate <= value {
                at_or_below += 1;
            }
        }
    }
    if total == 0 {
        None
    } else {
        Some(at_or_below as f64 / total as f64 * 100.0)
    }
}

/// The `p`-th percentile of ATR-in-bps over `bars`, as a candidate
/// threshold in bps; warm-up bars excluded. Calibrate on a training
/// slice only — a percentile applied to the bars it came from leaks.
pub fn atr_bps_percentile_threshold(bars: &[OhlcBar], period: usize, p: f64) -> Option<f64> {
    let ready: Vec<f64> = atr_bps_series(bars, period).into_iter().flatten().collect();
    percentile(&ready, p)
}

/// Percentile rank of each bar's ATR-in-bps within the trailing
/// `lookback` bars including itself (only past bars; low = calm).
/// `None` until a full ready window exists; `lookback == 0` is all `None`.
pub fn trailing_atr_bps_percentile_rank(
    bars: &[OhlcBar],
    period: usize,
    lookback: usize,
) -> Vec<Option<f64>> {
    let bps = atr_bps_series(bars, period);
    let mut out = vec![None; bars.len()];
    if lookback == 0 {
        return out;
    }
    for (i, entry) in out.iter_mut().enumerate() {
        if i + 1 < lookback {
            continue;
        }
        if let Some(current) = bps[i] {
            let window = &bps[i + 1 - lookback..=i];
            let ready: Vec<f64> = window.iter().copied().flatten().collect();
            if ready.len() == lookback {
                *entry = percentile_rank(&ready, current);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_some_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a ready value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    /// Bars centred on close 100 with the given full range each, so
    /// ATR(1) in bps is `range * 100`.
    fn centred_bars(ranges: &[f64]) -> Vec<OhlcBar> {
        ranges
            .iter()
            .map(|&range| OhlcBar::new(100.0 + range / 2.0, 100.0 - range / 2.0, 100.0))
            .collect()
    }

    #[test]
    fn true_range_counts_gaps_and_rejects_invalid() {
        assert_some_close(true_range(101.0, 99.0, None), 2.0);
        assert_some_close(true_range(101.0, 99.0, Some(100.0)), 2.0);
        assert_some_close(true_range(110.0, 108.0, Some(100.0)), 10.0); // gap up
        assert_some_close(true_range(92.0, 90.0, Some(100.0)), 10.0); // gap down
        assert_eq!(true_range(99.0, 101.0, None), None);
        assert_eq!(true_range(f64::NAN, 99.0, None), None);
        assert_eq!(true_range(101.0, 0.0, None), None);
        assert_eq!(true_range(101.0, 99.0, Some(f64::INFINITY)), None);
    }

    #[test]
    fn atr_seeds_with_mean_then_wilder_smooths() {
        let bars = vec![
            OhlcBar::new(101.0, 99.0, 100.0),  // TR 2
            OhlcBar::new(101.0, 99.0, 100.0),  // TR 2, seed ATR 2
            OhlcBar::new(106.0, 100.0, 105.0), // TR 6, ATR (2 + 6) / 2
            OhlcBar::new(106.0, 104.0, 105.0), // TR 2, ATR (4 + 2) / 2
        ];
        let atr = atr_series(&bars, 2);
        assert_eq!(atr[0], None);
        assert_some_close(atr[1], 2.0);
        assert_some_close(atr[2], 4.0);
        assert_some_close(atr[3], 3.0);
        assert_some_close(atr_series(&bars, 1)[0], 2.0); // period 1 = TR
        assert_eq!(atr_series(&bars, 0), vec![None; 4]);
        assert!(atr_series(&[], 14).is_empty());
    }

    #[test]
    fn invalid_bar_resets_atr_to_warm_up() {
        let mut bars = centred_bars(&[2.0, 2.0, 2.0, 2.0, 2.0]);
        bars[2] = OhlcBar::new(f64::NAN, 99.0, 100.0);
        let atr = atr_series(&bars, 2);
        assert_some_close(atr[1], 2.0);
        assert_eq!(atr[2], None);
        assert_eq!(atr[3], None); // re-seeding from bar 3's true range
        assert_some_close(atr[4], 2.0);
    }

    #[test]
    fn ratio_and_bps_agree_with_step5_threshold() {
        assert_some_close(atr_ratio(0.4, 100.0), 0.004);
        assert_some_close(atr_bps(0.4, 100.0), DEFAULT_THRESHOLD_BPS);
        assert_eq!(atr_ratio(-1.0, 100.0), None);
        assert_eq!(atr_bps(0.4, 0.0), None);
        assert_eq!(atr_bps(f64::NAN, 100.0), None);
        let config = AtrGateConfig::default();
        assert_eq!(config.period(), DEFAULT_ATR_PERIOD);
        assert!((config.threshold_ratio() - 0.004).abs() < 1e-12);
        assert_eq!(AtrGateConfig::from_ratio(14, 0.004), Some(config));
        assert_eq!(AtrGateConfig::new(0, 40.0), None);
        assert_eq!(AtrGateConfig::new(14, -1.0), None);
    }

    #[test]
    fn gate_is_inclusive_and_fail_closed() {
        assert_eq!(classify_gate(Some(0.4), 100.0, 40.0), GateState::Open);
        assert_eq!(classify_gate(Some(0.41), 100.0, 40.0), GateState::Closed);
        assert_eq!(
            classify_gate(None, 100.0, 40.0),
            GateState::InsufficientData
        );
        assert_eq!(
            classify_gate(Some(0.4), 100.0, -1.0),
            GateState::InvalidInput
        );
        assert_eq!(classify_gate(Some(0.4), 0.0, 40.0), GateState::InvalidInput);
        assert!(gate_open(Some(0.4), 100.0, 40.0));
        assert!(!gate_open(None, 100.0, 40.0));
        assert!(!gate_open(Some(2.0), 100.0, 40.0));
    }

    #[test]
    fn gate_series_opens_and_closes() {
        let bars = centred_bars(&[0.2, 0.4, 0.8, 0.2]); // 20/40/80/20 bps
        let config = AtrGateConfig::new(1, 40.0).expect("valid config");
        let states = atr_gate_series(&bars, config);
        assert_eq!(
            states,
            vec![
                GateState::InsufficientData,
                GateState::Open,
                GateState::Closed,
                GateState::Open
            ]
        );
        // Default ATR14 never readies on four bars.
        let warm = atr_gate_series(&bars, AtrGateConfig::default());
        assert!(warm.iter().all(|s| *s == GateState::InsufficientData));
    }

    #[test]
    fn percentile_interpolates_and_validates() {
        let values = [0.0, 10.0, 20.0, 30.0];
        assert_some_close(percentile(&values, 0.0), 0.0);
        assert_some_close(percentile(&values, 25.0), 7.5);
        assert_some_close(percentile(&values, 50.0), 15.0);
        assert_some_close(percentile(&values, 100.0), 30.0);
        assert_some_close(percentile(&[30.0, f64::NAN, 0.0, 20.0, 10.0], 50.0), 15.0);
        assert_some_close(percentile(&[5.0], 90.0), 5.0);
        assert_eq!(percentile(&values, -1.0), None);
        assert_eq!(percentile(&values, 101.0), None);
        assert_eq!(percentile(&[], 50.0), None);
        assert_eq!(percentile(&[f64::NAN], 50.0), None);
    }

    #[test]
    fn percentile_rank_counts_at_or_below() {
        let values = [10.0, 20.0, 20.0, 30.0];
        assert_some_close(percentile_rank(&values, 5.0), 0.0);
        assert_some_close(percentile_rank(&values, 20.0), 75.0);
        assert_some_close(percentile_rank(&values, 40.0), 100.0);
        assert_eq!(percentile_rank(&values, f64::NAN), None);
        assert_eq!(percentile_rank(&[], 20.0), None);
    }

    #[test]
    fn atr_bps_percentile_threshold_uses_ready_bars() {
        let bars = centred_bars(&[0.2, 0.4, 0.8, 0.2]); // 20/40/80/20 bps
        assert_some_close(atr_bps_percentile_threshold(&bars, 1, 50.0), 30.0);
        assert_some_close(atr_bps_percentile_threshold(&bars, 1, 100.0), 80.0);
        assert_eq!(atr_bps_percentile_threshold(&bars, 14, 50.0), None);
        assert_some_close(atr_bps_series(&bars, 1)[2], 80.0);
        assert_some_close(atr_ratio_series(&bars, 1)[2], 0.008);
    }

    #[test]
    fn trailing_rank_looks_backwards_only() {
        let bars = centred_bars(&[2.0, 4.0, 6.0, 4.0]); // 200/400/600/400 bps
        let ranks = trailing_atr_bps_percentile_rank(&bars, 1, 3);
        assert_eq!(ranks[0], None);
        assert_eq!(ranks[1], None);
        assert_some_close(ranks[2], 100.0);
        assert_some_close(ranks[3], 200.0 / 3.0); // window [400, 600, 400]
        assert_eq!(trailing_atr_bps_percentile_rank(&bars, 1, 0), vec![None; 4]);
    }
}
