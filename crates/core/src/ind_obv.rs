//! On-Balance Volume (OBV) indicator.
//!
//! OBV is a cumulative volume indicator originally described by Joseph
//! Granville. It adds a bar's volume when the close rises versus the
//! previous close, subtracts it when the close falls, and leaves the
//! running total unchanged when the close is flat:
//!
//! ```text
//! if close > prev_close:  obv += volume
//! if close < prev_close:  obv -= volume
//! if close == prev_close: obv unchanged
//! ```
//!
//! The first bar has no previous close, so its (sanitized) volume seeds
//! the series, matching the convention used by common libraries such as
//! TA-Lib. Only changes in OBV carry meaning; the absolute level depends
//! on where the series starts.
//!
//! This module is fully standalone (std only, no project imports) and
//! market-agnostic: it operates on plain close/volume slices, so it works
//! for any instrument or venue. It makes no claim about predictive power.
//!
//! Input handling is defensive and never panics:
//! - Empty inputs produce empty/`None` results.
//! - Mismatched close/volume lengths use the shorter length.
//! - Non-finite closes are skipped (the running total is carried forward
//!   and the previous valid close is kept for the next comparison).
//! - Negative or non-finite volumes are treated as zero.

/// Sanitizes a raw volume value.
///
/// Negative, NaN, and infinite volumes become `0.0`; finite non-negative
/// volumes pass through unchanged.
pub fn sanitized_volume(volume: f64) -> f64 {
    if volume.is_finite() && volume > 0.0 {
        volume
    } else {
        0.0
    }
}

/// Computes the full OBV series for aligned `closes` and `volumes`.
///
/// The returned vector has one entry per usable bar, i.e. its length is
/// `min(closes.len(), volumes.len())`. The first entry is the sanitized
/// volume of the first bar (or `0.0` if the first close is non-finite).
/// Later entries follow the add/subtract/hold rule described in the
/// module documentation; bars with a non-finite close carry the previous
/// OBV value forward.
pub fn obv_series(closes: &[f64], volumes: &[f64]) -> Vec<f64> {
    let bars = closes.len().min(volumes.len());
    let mut series = Vec::with_capacity(bars);
    let mut state = Obv::new();
    for index in 0..bars {
        series.push(state.update(closes[index], volumes[index]));
    }
    series
}

/// Returns the final OBV value for `closes`/`volumes`, or `None` when
/// there is no usable bar (either slice is empty).
pub fn obv_last(closes: &[f64], volumes: &[f64]) -> Option<f64> {
    obv_series(closes, volumes).last().copied()
}

/// Direction of an OBV series over a lookback window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObvTrend {
    /// OBV ended the window materially higher than it started.
    Rising,
    /// OBV ended the window materially lower than it started.
    Falling,
    /// OBV ended the window essentially where it started.
    Flat,
}

/// Classifies the OBV trend over the last `lookback` steps.
///
/// Compares the final value with the value `lookback` entries earlier.
/// Differences within a small relative epsilon count as
/// [`ObvTrend::Flat`]. Returns `None` when `lookback` is zero, the series
/// is too short, or either compared value is non-finite.
pub fn obv_trend(series: &[f64], lookback: usize) -> Option<ObvTrend> {
    if lookback == 0 || series.len() <= lookback {
        return None;
    }
    let last = series[series.len() - 1];
    let earlier = series[series.len() - 1 - lookback];
    if !last.is_finite() || !earlier.is_finite() {
        return None;
    }
    let diff = last - earlier;
    let scale = last.abs().max(earlier.abs()).max(1.0);
    if diff.abs() <= 1e-9 * scale {
        Some(ObvTrend::Flat)
    } else if diff > 0.0 {
        Some(ObvTrend::Rising)
    } else {
        Some(ObvTrend::Falling)
    }
}

/// Simple moving average of an OBV series, often used as a signal line.
///
/// Returns one entry per input value: `None` until `period` values are
/// available (and for windows containing a non-finite value), otherwise
/// the mean of the trailing `period` values. A `period` of zero yields
/// all `None`.
pub fn obv_sma(series: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(series.len());
    for index in 0..series.len() {
        if period == 0 || index + 1 < period {
            out.push(None);
            continue;
        }
        let window = &series[index + 1 - period..=index];
        let sum: f64 = window.iter().sum();
        if sum.is_finite() {
            out.push(Some(sum / period as f64));
        } else {
            out.push(None);
        }
    }
    out
}

/// Immutable snapshot of an [`Obv`] accumulator's state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObvSnapshot {
    /// Current cumulative OBV value.
    pub value: f64,
    /// Last valid close seen, if any.
    pub prev_close: Option<f64>,
    /// Number of bars fed to the accumulator (including skipped ones).
    pub bars_seen: usize,
}

/// Streaming OBV accumulator.
///
/// Feed bars one at a time with [`Obv::update`]; the sequence of returned
/// values matches [`obv_series`] for the same inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obv {
    /// Current cumulative OBV value.
    pub value: f64,
    /// Last valid close seen, if any.
    pub prev_close: Option<f64>,
    /// Number of bars fed so far (including skipped ones).
    pub bars_seen: usize,
}

impl Obv {
    /// Creates an accumulator with OBV at zero and no previous close.
    pub fn new() -> Self {
        Self {
            value: 0.0,
            prev_close: None,
            bars_seen: 0,
        }
    }

    /// Feeds one bar and returns the updated OBV value.
    ///
    /// The first valid bar seeds OBV with its sanitized volume. Later
    /// bars add the volume on an up close, subtract it on a down close,
    /// and hold on a flat close. A non-finite close is skipped: the
    /// value and previous close are left untouched.
    pub fn update(&mut self, close: f64, volume: f64) -> f64 {
        self.bars_seen = self.bars_seen.saturating_add(1);
        if !close.is_finite() {
            return self.value;
        }
        let volume = sanitized_volume(volume);
        match self.prev_close {
            None => {
                self.value = volume;
            }
            Some(prev) if close > prev => {
                self.value += volume;
            }
            Some(prev) if close < prev => {
                self.value -= volume;
            }
            Some(_) => {}
        }
        self.prev_close = Some(close);
        self.value
    }

    /// Returns the current cumulative OBV value.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// Returns the last valid close seen, if any.
    pub fn prev_close(&self) -> Option<f64> {
        self.prev_close
    }

    /// Returns how many bars have been fed, including skipped ones.
    pub fn bars_seen(&self) -> usize {
        self.bars_seen
    }

    /// Captures the current state as an [`ObvSnapshot`].
    pub fn snapshot(&self) -> ObvSnapshot {
        ObvSnapshot {
            value: self.value,
            prev_close: self.prev_close,
            bars_seen: self.bars_seen,
        }
    }

    /// Resets the accumulator to its freshly constructed state.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

impl Default for Obv {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_series_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected.iter()) {
            assert_close(*a, *e);
        }
    }

    #[test]
    fn series_adds_subtracts_and_holds() {
        let closes = [10.0, 11.0, 10.5, 10.5, 12.0];
        let volumes = [100.0, 200.0, 150.0, 50.0, 300.0];
        // Seed 100, +200 up, -150 down, hold flat, +300 up.
        let expected = [100.0, 300.0, 150.0, 150.0, 450.0];
        assert_series_close(&obv_series(&closes, &volumes), &expected);
        assert_close(obv_last(&closes, &volumes).unwrap(), 450.0);
    }

    #[test]
    fn empty_and_mismatched_inputs_do_not_panic() {
        assert!(obv_series(&[], &[]).is_empty());
        assert_eq!(obv_last(&[], &[1.0]), None);
        assert_eq!(obv_last(&[1.0], &[]), None);
        // Shorter slice wins.
        let series = obv_series(&[10.0, 11.0, 12.0], &[100.0, 200.0]);
        assert_series_close(&series, &[100.0, 300.0]);
        // Single bar seeds with its volume.
        assert_series_close(&obv_series(&[10.0], &[42.0]), &[42.0]);
    }

    #[test]
    fn streaming_matches_series_and_resets() {
        let closes = [10.0, 9.0, 9.5, 9.5, 8.0];
        let volumes = [100.0, 200.0, 150.0, 50.0, 300.0];
        let mut obv = Obv::new();
        let streamed: Vec<f64> = closes
            .iter()
            .zip(volumes.iter())
            .map(|(close, volume)| obv.update(*close, *volume))
            .collect();
        assert_series_close(&streamed, &obv_series(&closes, &volumes));
        assert_close(obv.value(), -300.0);
        assert_eq!(obv.bars_seen(), 5);
        assert_close(obv.prev_close().unwrap(), 8.0);
        let snap = obv.snapshot();
        assert_close(snap.value, -300.0);
        assert_eq!(snap.bars_seen, 5);

        obv.reset();
        assert_close(obv.value(), 0.0);
        assert_eq!(obv.prev_close(), None);
        assert_eq!(obv.bars_seen(), 0);
        assert_close(Obv::default().value(), Obv::new().value());
    }

    #[test]
    fn invalid_inputs_are_sanitized() {
        assert_close(sanitized_volume(-5.0), 0.0);
        assert_close(sanitized_volume(f64::NAN), 0.0);
        assert_close(sanitized_volume(f64::INFINITY), 0.0);
        assert_close(sanitized_volume(12.5), 12.5);

        let mut obv = Obv::new();
        assert_close(obv.update(10.0, 100.0), 100.0);
        // Non-finite close is skipped; prev close stays 10.0.
        assert_close(obv.update(f64::NAN, 999.0), 100.0);
        assert_close(obv.prev_close().unwrap(), 10.0);
        // Negative volume contributes nothing on an up close.
        assert_close(obv.update(11.0, -50.0), 100.0);
        // Down close with real volume subtracts.
        assert_close(obv.update(10.0, 40.0), 60.0);
        assert_eq!(obv.bars_seen(), 4);
    }

    #[test]
    fn sma_and_trend() {
        let series = [100.0, 300.0, 150.0, 150.0, 450.0];
        let sma = obv_sma(&series, 2);
        assert_eq!(sma.len(), series.len());
        assert_eq!(sma[0], None);
        assert_close(sma[1].unwrap(), 200.0);
        assert_close(sma[2].unwrap(), 225.0);
        assert_close(sma[3].unwrap(), 150.0);
        assert_close(sma[4].unwrap(), 300.0);
        assert!(obv_sma(&series, 0).iter().all(|v| v.is_none()));
        assert!(obv_sma(&[], 3).is_empty());

        assert_eq!(obv_trend(&series, 2), Some(ObvTrend::Rising));
        assert_eq!(
            obv_trend(&[450.0, 300.0, 100.0], 2),
            Some(ObvTrend::Falling)
        );
        assert_eq!(obv_trend(&[100.0, 500.0, 100.0], 2), Some(ObvTrend::Flat));
        assert_eq!(obv_trend(&series, 0), None);
        assert_eq!(obv_trend(&series, 5), None);
        assert_eq!(obv_trend(&[], 1), None);
    }
}
