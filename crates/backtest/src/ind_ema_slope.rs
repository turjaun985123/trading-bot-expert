//! EMA slope regime filter for the Step 5 strategy comparison.
//!
//! One regime gate on the RSI mean-reversion strategy is "EMA200
//! slope up over 96 bars" (96 fifteen-minute bars = 24 hours): is
//! the 200-period EMA higher now than a day ago? This module
//! computes that EMA, the slope `ema[i]` vs `ema[i - lookback]`
//! in basis points, and an up / down / flat classification.
//!
//! The EMA seeds with the mean of the first `period` closes,
//! then recurses with `k = 2 / (period + 1)`. Entry `i` uses
//! only closes up to bar `i` (no look-ahead); with the defaults
//! the first defined slope is at index 295. Invalid closes
//! re-seed the EMA; invalid configuration is insufficient data.
//! A regime label only: it claims nothing about profitability.

/// EMA period used by the Step 5 regime gate.
pub const DEFAULT_EMA_PERIOD: usize = 200;
/// Slope lookback in bars (96 fifteen-minute bars = 24 hours).
pub const DEFAULT_SLOPE_LOOKBACK: usize = 96;
/// Basis points in one whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Direction of an EMA slope over its lookback window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlopeRegime {
    /// Slope above the flat threshold: EMA rising over lookback.
    Up,
    /// Slope below the negative flat threshold: EMA falling.
    Down,
    /// Slope magnitude within the flat threshold (inclusive).
    Flat,
    /// Warm-up, invalid data, or invalid configuration.
    InsufficientData,
}

impl SlopeRegime {
    /// Whether this regime passes the "slope up" long gate.
    pub fn allows_long(self) -> bool {
        matches!(self, SlopeRegime::Up)
    }
}

/// One bar's reading: EMA, slope in basis points, classification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlopeReading {
    /// EMA at this bar, or `None` in warm-up / on bad data.
    pub ema: Option<f64>,
    /// Slope in basis points versus the lookback EMA, if defined.
    pub slope_bps: Option<f64>,
    /// Classification of `slope_bps` under the flat threshold.
    pub regime: SlopeRegime,
}

impl SlopeReading {
    /// Reading for a bar with no usable EMA history.
    pub const INSUFFICIENT: Self = Self {
        ema: None,
        slope_bps: None,
        regime: SlopeRegime::InsufficientData,
    };
}

/// First index where a slope can be defined (295 by default);
/// `None` for a zero period or zero lookback.
pub fn first_slope_index(period: usize, lookback: usize) -> Option<usize> {
    if period == 0 || lookback == 0 {
        return None;
    }
    (period - 1).checked_add(lookback)
}

fn valid_close(close: f64) -> bool {
    close.is_finite() && close > 0.0
}

fn valid_threshold(flat_threshold_bps: f64) -> bool {
    flat_threshold_bps.is_finite() && flat_threshold_bps >= 0.0
}

/// Incremental EMA state shared by the series and streaming APIs.
#[derive(Debug, Clone)]
struct EmaState {
    period: usize,
    seed_sum: f64,
    seed_count: usize,
    ema: Option<f64>,
}

impl EmaState {
    fn new(period: usize) -> Self {
        Self {
            period,
            seed_sum: 0.0,
            seed_count: 0,
            ema: None,
        }
    }

    fn reset(&mut self) {
        self.seed_sum = 0.0;
        self.seed_count = 0;
        self.ema = None;
    }

    fn push(&mut self, close: f64) -> Option<f64> {
        if self.period == 0 || !valid_close(close) {
            self.reset();
            return None;
        }
        match self.ema {
            Some(previous) => {
                let k = 2.0 / (self.period as f64 + 1.0);
                let next = close * k + previous * (1.0 - k);
                self.ema = Some(next);
                Some(next)
            }
            None => {
                self.seed_sum += close;
                self.seed_count += 1;
                if self.seed_count == self.period {
                    let seed = self.seed_sum / self.period as f64;
                    self.ema = Some(seed);
                    Some(seed)
                } else {
                    None
                }
            }
        }
    }
}

/// EMA series for `closes`, same length as the input: `Some` from
/// index `period - 1` until an invalid close forces a re-seed.
pub fn ema_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut state = EmaState::new(period);
    closes.iter().map(|&close| state.push(close)).collect()
}

/// Slope in basis points, `(current - past) / past * 10_000`;
/// `None` unless both values are finite and positive.
pub fn slope_bps(current_ema: f64, past_ema: f64) -> Option<f64> {
    if valid_close(current_ema) && valid_close(past_ema) {
        Some((current_ema - past_ema) / past_ema * BPS_PER_UNIT)
    } else {
        None
    }
}

/// Slope series for an EMA series: entry `i` compares `ema[i]`
/// with `ema[i - lookback]`, `None` until both exist.
pub fn slope_bps_series(ema: &[Option<f64>], lookback: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; ema.len()];
    if lookback == 0 {
        return out;
    }
    for (i, entry) in out.iter_mut().enumerate().skip(lookback) {
        if let (Some(current), Some(past)) = (ema[i], ema[i - lookback]) {
            *entry = slope_bps(current, past);
        }
    }
    out
}

/// Classifies a slope under a flat threshold (bps): strictly
/// above is `Up`, strictly below its negation `Down`, in between
/// (inclusive) `Flat`. Zero threshold is the Step 5 sign test.
pub fn classify_slope_bps(slope: Option<f64>, flat_threshold_bps: f64) -> SlopeRegime {
    match slope {
        Some(value) if value.is_finite() && valid_threshold(flat_threshold_bps) => {
            if value > flat_threshold_bps {
                SlopeRegime::Up
            } else if value < -flat_threshold_bps {
                SlopeRegime::Down
            } else {
                SlopeRegime::Flat
            }
        }
        _ => SlopeRegime::InsufficientData,
    }
}

/// EMA, slope, and regime readings for every bar; invalid
/// configuration yields [`SlopeReading::INSUFFICIENT`] throughout.
pub fn ema_slope_readings(
    closes: &[f64],
    period: usize,
    lookback: usize,
    flat_threshold_bps: f64,
) -> Vec<SlopeReading> {
    if period == 0 || lookback == 0 || !valid_threshold(flat_threshold_bps) {
        return vec![SlopeReading::INSUFFICIENT; closes.len()];
    }
    let ema = ema_series(closes, period);
    let slopes = slope_bps_series(&ema, lookback);
    ema.iter()
        .zip(slopes.iter())
        .map(|(&ema_value, &slope)| SlopeReading {
            ema: ema_value,
            slope_bps: slope,
            regime: classify_slope_bps(slope, flat_threshold_bps),
        })
        .collect()
}

/// Step 5 default readings: EMA200 slope over 96 bars, by sign.
pub fn ema200_slope_readings(closes: &[f64]) -> Vec<SlopeReading> {
    ema_slope_readings(closes, DEFAULT_EMA_PERIOD, DEFAULT_SLOPE_LOOKBACK, 0.0)
}

/// Step 5 default regimes: `Up` exactly when
/// `ema200[i] > ema200[i - 96]`, which is the gate condition.
pub fn ema200_slope_regime_series(closes: &[f64]) -> Vec<SlopeRegime> {
    ema200_slope_readings(closes)
        .into_iter()
        .map(|reading| reading.regime)
        .collect()
}

/// Streaming version of [`ema_slope_readings`], O(lookback) memory.
#[derive(Debug, Clone)]
pub struct EmaSlopeRegime {
    period: usize,
    lookback: usize,
    flat_threshold_bps: f64,
    state: EmaState,
    history: Vec<Option<f64>>,
    head: usize,
    pushes: usize,
    last: SlopeReading,
}

impl EmaSlopeRegime {
    /// Creates a tracker; `None` for zero period/lookback or an
    /// invalid flat threshold.
    pub fn new(period: usize, lookback: usize, flat_threshold_bps: f64) -> Option<Self> {
        if period == 0 || lookback == 0 || !valid_threshold(flat_threshold_bps) {
            return None;
        }
        Some(Self {
            period,
            lookback,
            flat_threshold_bps,
            state: EmaState::new(period),
            history: vec![None; lookback + 1],
            head: 0,
            pushes: 0,
            last: SlopeReading::INSUFFICIENT,
        })
    }

    /// The Step 5 default tracker: EMA200, 96-bar lookback, sign.
    pub fn step5_default() -> Self {
        Self::new(DEFAULT_EMA_PERIOD, DEFAULT_SLOPE_LOOKBACK, 0.0)
            .expect("Step 5 defaults are valid configuration")
    }

    /// The configured EMA period.
    pub fn period(&self) -> usize {
        self.period
    }

    /// The configured slope lookback in bars.
    pub fn lookback(&self) -> usize {
        self.lookback
    }

    /// Whether no close has been pushed since creation or reset.
    pub fn is_empty(&self) -> bool {
        self.pushes == 0
    }

    /// Most recent reading, or insufficient before any push.
    pub fn last(&self) -> SlopeReading {
        self.last
    }

    /// Pushes one closed bar and returns its reading, using only
    /// closes pushed so far (fill no earlier than the next bar).
    pub fn push(&mut self, close: f64) -> SlopeReading {
        let ema = self.state.push(close);
        // Slot behind the write head holds the lookback EMA.
        let past_index = (self.head + 1) % self.history.len();
        let past = if self.pushes >= self.lookback {
            self.history[past_index]
        } else {
            None
        };
        self.history[self.head] = ema;
        self.head = past_index;
        self.pushes += 1;
        let slope = match (ema, past) {
            (Some(current), Some(reference)) => slope_bps(current, reference),
            _ => None,
        };
        self.last = SlopeReading {
            ema,
            slope_bps: slope,
            regime: classify_slope_bps(slope, self.flat_threshold_bps),
        };
        self.last
    }

    /// Clears all pushed closes, keeping the configuration.
    pub fn reset(&mut self) {
        self.state.reset();
        for slot in self.history.iter_mut() {
            *slot = None;
        }
        self.head = 0;
        self.pushes = 0;
        self.last = SlopeReading::INSUFFICIENT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a defined value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn ema_seeds_with_sma_then_recurses() {
        let ema = ema_series(&[1.0, 2.0, 3.0, 4.0, 5.0], 3);
        assert_eq!((ema[0], ema[1]), (None, None));
        assert_close(ema[2], 2.0);
        assert_close(ema[3], 3.0);
        assert_close(ema[4], 4.0);
    }

    #[test]
    fn slope_bps_sign_magnitude_and_invalid() {
        assert_close(slope_bps(101.0, 100.0), 100.0);
        assert_close(slope_bps(99.0, 100.0), -100.0);
        assert_close(slope_bps(10_025.0, 10_000.0), 25.0);
        assert_eq!(slope_bps(f64::NAN, 100.0), None);
        assert_eq!(slope_bps(100.0, 0.0), None);
        assert_eq!(slope_bps(-5.0, 100.0), None);
    }

    #[test]
    fn classify_uses_threshold_inclusively() {
        assert_eq!(classify_slope_bps(Some(0.5), 0.0), SlopeRegime::Up);
        assert_eq!(classify_slope_bps(Some(-0.5), 0.0), SlopeRegime::Down);
        assert_eq!(classify_slope_bps(Some(0.0), 0.0), SlopeRegime::Flat);
        assert_eq!(classify_slope_bps(Some(10.0), 10.0), SlopeRegime::Flat);
        assert_eq!(classify_slope_bps(Some(-10.5), 10.0), SlopeRegime::Down);
        assert_eq!(classify_slope_bps(None, 0.0), SlopeRegime::InsufficientData);
        assert_eq!(
            classify_slope_bps(Some(5.0), -1.0),
            SlopeRegime::InsufficientData
        );
        assert!(SlopeRegime::Up.allows_long());
        assert!(!SlopeRegime::Flat.allows_long());
        assert!(!SlopeRegime::InsufficientData.allows_long());
    }

    #[test]
    fn step5_defaults_first_slope_at_index_295() {
        assert_eq!(
            first_slope_index(DEFAULT_EMA_PERIOD, DEFAULT_SLOPE_LOOKBACK),
            Some(295)
        );
        assert_eq!(
            (first_slope_index(0, 96), first_slope_index(200, 0)),
            (None, None)
        );
        let closes: Vec<f64> = (0..400).map(|i| 100.0 + i as f64).collect();
        let readings = ema200_slope_readings(&closes);
        assert_eq!(readings[198].ema, None);
        assert!(readings[199].ema.is_some());
        assert_eq!(readings[294].regime, SlopeRegime::InsufficientData);
        assert!(readings[295].slope_bps.expect("slope defined") > 0.0);
        assert_eq!(readings[295].regime, SlopeRegime::Up);
        assert_eq!(ema200_slope_regime_series(&closes)[399], SlopeRegime::Up);
    }

    #[test]
    fn falling_constant_and_short_series() {
        let falling: Vec<f64> = (0..400).map(|i| 500.0 - i as f64).collect();
        let readings = ema200_slope_readings(&falling);
        assert!(readings[399].slope_bps.expect("slope defined") < 0.0);
        assert_eq!(readings[399].regime, SlopeRegime::Down);
        let readings = ema200_slope_readings(&vec![42.5_f64; 400]);
        assert_close(readings[399].slope_bps, 0.0);
        assert_eq!(readings[399].regime, SlopeRegime::Flat);
        let regimes = ema200_slope_regime_series(&vec![100.0_f64; 250]);
        assert!(regimes.iter().all(|&r| r == SlopeRegime::InsufficientData));
        assert!(ema200_slope_readings(&[]).is_empty());
    }

    #[test]
    fn invalid_config_and_invalid_close_reseed() {
        let closes = [100.0, 101.0, 102.0, 103.0];
        for readings in [
            ema_slope_readings(&closes, 0, 2, 0.0),
            ema_slope_readings(&closes, 2, 0, 0.0),
            ema_slope_readings(&closes, 2, 2, f64::NAN),
        ] {
            assert!(readings.iter().all(|r| *r == SlopeReading::INSUFFICIENT));
        }
        assert!(EmaSlopeRegime::new(0, 96, 0.0).is_none());
        assert!(EmaSlopeRegime::new(200, 96, -0.5).is_none());
        let ema = ema_series(&[10.0, 10.0, f64::NAN, 20.0, 20.0], 2);
        assert_close(ema[1], 10.0);
        assert_eq!((ema[2], ema[3]), (None, None));
        assert_close(ema[4], 20.0);
        assert_eq!(ema_series(&[10.0, 0.0, 10.0], 2)[2], None);
    }

    #[test]
    fn slope_series_compares_exactly_lookback_bars() {
        let ema = vec![Some(100.0), Some(100.0), Some(101.0), Some(99.0)];
        let slopes = slope_bps_series(&ema, 2);
        assert_eq!(slopes[1], None);
        assert_close(slopes[2], 100.0);
        assert_close(slopes[3], -100.0);
        assert_eq!(
            slope_bps_series(&[None, Some(100.0), Some(101.0)], 2)[2],
            None
        );
        assert_eq!(slope_bps_series(&ema, 0), vec![None; 4]);
    }

    #[test]
    fn streaming_matches_series_and_resets() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut price = 100.0_f64;
        let closes: Vec<f64> = (0..600)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                price = (price + ((state >> 33) % 200) as f64 / 100.0 - 1.0).max(1.0);
                price
            })
            .collect();
        let series = ema_slope_readings(&closes, 50, 24, 5.0);
        let mut tracker = EmaSlopeRegime::new(50, 24, 5.0).expect("valid config");
        assert!(tracker.is_empty());
        assert_eq!((tracker.period(), tracker.lookback()), (50, 24));
        for (i, &close) in closes.iter().enumerate() {
            let reading = tracker.push(close);
            assert_eq!(reading.regime, series[i].regime, "regime at {i}");
            match (reading.slope_bps, series[i].slope_bps) {
                (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9, "slope at {i}"),
                (None, None) => {}
                other => panic!("slope mismatch at {i}: {other:?}"),
            }
        }
        assert_eq!(tracker.last().regime, series[599].regime);
        tracker.reset();
        assert!(tracker.is_empty());
        assert_eq!(tracker.last(), SlopeReading::INSUFFICIENT);
        assert_eq!(tracker.push(100.0).regime, SlopeRegime::InsufficientData);
        let mut default_tracker = EmaSlopeRegime::step5_default();
        assert_eq!(default_tracker.period(), DEFAULT_EMA_PERIOD);
        assert_eq!(default_tracker.lookback(), DEFAULT_SLOPE_LOOKBACK);
        assert_eq!(
            default_tracker.push(100.0).regime,
            SlopeRegime::InsufficientData
        );
    }
}
