//! Wilder's Relative Strength Index (RSI) series.
//!
//! Step 5 compares RSI mean-reversion (periods 7 and 14) against the
//! MA-crossover grid and buy-and-hold under the same walk-forward
//! protocol. This module supplies only the indicator; it makes no
//! claim that any RSI rule is profitable, and a strategy using it
//! still has to clear the out-of-sample, after-cost pass gate.
//!
//! Definition (Wilder, 1978), for `period = p` over closing prices:
//!
//! - Each bar after the first contributes a change
//!   `close[i] - close[i - 1]`, split into a gain `max(change, 0)`
//!   and a loss `max(-change, 0)`.
//! - The seed at index `p` averages the first `p` gains and losses
//!   with a plain simple moving average.
//! - Every later bar applies Wilder smoothing:
//!   `avg = (avg * (p - 1) + current) / p`, separately for gains
//!   and losses. This is an exponential average with
//!   `alpha = 1 / p`, not the `2 / (p + 1)` of a standard EMA, and
//!   not a fresh SMA of the last `p` changes (that variant is
//!   Cutler's RSI and gives different values).
//! - `RSI = 100 - 100 / (1 + avg_gain / avg_loss)`, in `[0, 100]`.
//!
//! Semantics shared by every function in this module:
//!
//! - Output index `i` uses only closes up to and including `i`, so a
//!   signal read at the close of bar `i` can be filled at the open
//!   of bar `i + 1` without look-ahead.
//! - Indices `0..p` are `None` (warm-up): the first value appears at
//!   index `p`, after `p` changes from `p + 1` closes. Warm-up is
//!   never filled with a partial-window estimate.
//! - A period of zero is invalid and yields `None` everywhere.
//! - Flat seed (average gain and loss both zero) yields `50.0`, the
//!   neutral midpoint, rather than dividing zero by zero. Gains with
//!   no losses yield `100.0`; losses with no gains yield `0.0`.
//! - A non-finite close (NaN or infinite) yields `None` and resets
//!   the state: the next finite close starts a fresh seed, so a bad
//!   bar cannot poison the recursive averages for the rest of the
//!   series. Callers feeding clean recorded data never hit this.

/// Computes RSI from smoothed average gain and loss.
///
/// Returns `None` when either input is negative or non-finite.
/// Both-zero averages return the neutral `50.0`; a zero average loss
/// with positive average gain returns `100.0`, and a zero average
/// gain with positive average loss returns `0.0`.
pub fn rsi_from_averages(avg_gain: f64, avg_loss: f64) -> Option<f64> {
    if !avg_gain.is_finite() || !avg_loss.is_finite() || avg_gain < 0.0 || avg_loss < 0.0 {
        return None;
    }
    if avg_loss == 0.0 {
        return Some(if avg_gain == 0.0 { 50.0 } else { 100.0 });
    }
    if avg_gain == 0.0 {
        return Some(0.0);
    }
    let relative_strength = avg_gain / avg_loss;
    Some((100.0 - 100.0 / (1.0 + relative_strength)).clamp(0.0, 100.0))
}

/// Computes the Wilder RSI series for `closes` with the given
/// `period` in O(n) time and O(n) output space.
///
/// The returned vector has the same length as `closes`. Entry `i`
/// is `Some(rsi)` for `i >= period` once a full seed of `period`
/// changes has been seen since the last non-finite close, and
/// `None` during warm-up or for a zero period.
pub fn rsi_wilder_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; closes.len()];
    let Some(mut state) = WilderRsi::new(period) else {
        return out;
    };
    for (slot, &close) in out.iter_mut().zip(closes.iter()) {
        *slot = state.push(close);
    }
    out
}

/// Returns the RSI at the last close, or `None` if the series is
/// still warming up (or `period` is zero). Equivalent to the last
/// entry of [`rsi_wilder_series`] without keeping the whole vector.
pub fn last_rsi_wilder(closes: &[f64], period: usize) -> Option<f64> {
    let mut state = WilderRsi::new(period)?;
    let mut current = None;
    for &close in closes {
        current = state.push(close);
    }
    current
}

/// Whether RSI crossed down through `level` between two bars:
/// previous value at or above `level`, current value below it.
///
/// This is the entry shape of the Step 5 mean-reversion grid (buy
/// cross below 25/30/35). Warm-up (`None`), non-finite values, and
/// a non-finite level never count as a cross.
pub fn rsi_crossed_below(previous: Option<f64>, current: Option<f64>, level: f64) -> bool {
    match (previous, current) {
        (Some(prev), Some(curr)) => {
            prev.is_finite()
                && curr.is_finite()
                && level.is_finite()
                && prev >= level
                && curr < level
        }
        _ => false,
    }
}

/// Whether RSI crossed up to `level` between two bars: previous
/// value below `level`, current value at or above it.
///
/// This is the exit shape of the Step 5 grid (exit at RSI >= 50/60).
/// Warm-up (`None`), non-finite values, and a non-finite level
/// never count as a cross.
pub fn rsi_crossed_above(previous: Option<f64>, current: Option<f64>, level: f64) -> bool {
    match (previous, current) {
        (Some(prev), Some(curr)) => {
            prev.is_finite()
                && curr.is_finite()
                && level.is_finite()
                && prev < level
                && curr >= level
        }
        _ => false,
    }
}

/// Incremental Wilder RSI for streaming closed bars: equivalent to
/// [`rsi_wilder_series`] on the prefix pushed so far, but O(1) time
/// and memory per push.
#[derive(Debug, Clone)]
pub struct WilderRsi {
    period: usize,
    prev_close: Option<f64>,
    seed_gain_sum: f64,
    seed_loss_sum: f64,
    seed_count: usize,
    avg_gain: Option<f64>,
    avg_loss: Option<f64>,
    current: Option<f64>,
}

impl WilderRsi {
    /// Creates an RSI state for `period`; returns `None` if
    /// `period == 0`.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            prev_close: None,
            seed_gain_sum: 0.0,
            seed_loss_sum: 0.0,
            seed_count: 0,
            avg_gain: None,
            avg_loss: None,
            current: None,
        })
    }

    /// The configured RSI period.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Whether the seed is complete and a value is available (see
    /// [`WilderRsi::current`]).
    pub fn is_ready(&self) -> bool {
        self.current.is_some()
    }

    /// Current RSI, or `None` during warm-up.
    pub fn current(&self) -> Option<f64> {
        self.current
    }

    /// Smoothed average gain, or `None` before the seed completes.
    /// Exposed so callers and tests can audit the Wilder recursion
    /// instead of trusting the final RSI alone.
    pub fn avg_gain(&self) -> Option<f64> {
        self.avg_gain
    }

    /// Smoothed average loss, or `None` before the seed completes.
    pub fn avg_loss(&self) -> Option<f64> {
        self.avg_loss
    }

    /// Pushes one closed-bar close and returns the updated RSI.
    ///
    /// A non-finite close returns `None` and resets the state, so
    /// the following finite close starts a fresh seed.
    pub fn push(&mut self, close: f64) -> Option<f64> {
        if !close.is_finite() {
            self.reset();
            return None;
        }
        let Some(prev_close) = self.prev_close else {
            self.prev_close = Some(close);
            self.current = None;
            return None;
        };
        let change = close - prev_close;
        if !change.is_finite() {
            // Finite closes of opposite huge magnitude can still
            // overflow the subtraction; treat it like a bad bar.
            self.reset();
            return None;
        }
        self.prev_close = Some(close);
        let gain = change.max(0.0);
        let loss = (-change).max(0.0);
        match (self.avg_gain, self.avg_loss) {
            (Some(avg_gain), Some(avg_loss)) => {
                let weight = (self.period - 1) as f64;
                let divisor = self.period as f64;
                self.avg_gain = Some((avg_gain * weight + gain) / divisor);
                self.avg_loss = Some((avg_loss * weight + loss) / divisor);
            }
            _ => {
                self.seed_gain_sum += gain;
                self.seed_loss_sum += loss;
                self.seed_count += 1;
                if self.seed_count == self.period {
                    self.avg_gain = Some(self.seed_gain_sum / self.period as f64);
                    self.avg_loss = Some(self.seed_loss_sum / self.period as f64);
                }
            }
        }
        self.current = match (self.avg_gain, self.avg_loss) {
            (Some(avg_gain), Some(avg_loss)) => rsi_from_averages(avg_gain, avg_loss),
            _ => None,
        };
        self.current
    }

    /// Clears all pushed closes, keeping the configured period.
    pub fn reset(&mut self) {
        self.prev_close = None;
        self.seed_gain_sum = 0.0;
        self.seed_loss_sum = 0.0;
        self.seed_count = 0;
        self.avg_gain = None;
        self.avg_loss = None;
        self.current = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a ready RSI value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn seed_is_sma_of_first_period_changes() {
        // Changes +1, -1, +2: avg gain = 3/3 = 1, avg loss = 1/3,
        // RS = 3, RSI = 100 - 100/4 = 75 at index 3 (= period).
        let series = rsi_wilder_series(&[10.0, 11.0, 10.0, 12.0], 3);
        assert_eq!(series.len(), 4);
        assert_eq!(series[0], None);
        assert_eq!(series[1], None);
        assert_eq!(series[2], None);
        assert_close(series[3], 75.0);
    }

    #[test]
    fn later_bars_use_wilder_smoothing_not_fresh_sma() {
        // Continuing the seed example with a -1 change:
        // avg gain = (1*2 + 0)/3 = 2/3,
        // avg loss = ((1/3)*2 + 1)/3 = 5/9, RS = 1.2,
        // RSI = 100 - 100/2.2 = 54.5454...
        // A fresh 3-change SMA would give RS = 2 and RSI = 66.67,
        // so this pins the Wilder recursion specifically.
        let series = rsi_wilder_series(&[10.0, 11.0, 10.0, 12.0, 11.0], 3);
        assert_close(series[4], 100.0 - 100.0 / 2.2);
    }

    #[test]
    fn warmup_length_matches_step5_periods() {
        // Period 14 needs 15 closes; period 7 needs 8.
        let closes: Vec<f64> = (0..20).map(|i| 100.0 + (i % 3) as f64).collect();
        let rsi14 = rsi_wilder_series(&closes, 14);
        assert!(rsi14[..14].iter().all(Option::is_none));
        assert!(rsi14[14].is_some());
        let rsi7 = rsi_wilder_series(&closes, 7);
        assert!(rsi7[..7].iter().all(Option::is_none));
        assert!(rsi7[7].is_some());
        // Exactly period closes is one short of a seed.
        assert!(rsi_wilder_series(&closes[..14], 14)
            .iter()
            .all(Option::is_none));
        assert!(rsi_wilder_series(&[], 14).is_empty());
    }

    #[test]
    fn monotonic_and_flat_series_hit_the_edges() {
        let rising: Vec<f64> = (0..30).map(|i| 100.0 + i as f64).collect();
        assert_close(last_rsi_wilder(&rising, 14), 100.0);
        let falling: Vec<f64> = (0..30).map(|i| 200.0 - i as f64).collect();
        assert_close(last_rsi_wilder(&falling, 14), 0.0);
        let flat = vec![42.5_f64; 30];
        assert_close(last_rsi_wilder(&flat, 14), 50.0);
    }

    #[test]
    fn zero_period_is_all_none() {
        assert_eq!(rsi_wilder_series(&[1.0, 2.0, 3.0], 0), vec![None; 3]);
        assert!(WilderRsi::new(0).is_none());
        assert_eq!(last_rsi_wilder(&[1.0, 2.0], 0), None);
    }

    #[test]
    fn period_one_tracks_each_change() {
        // Seed and smoothing both reduce to the single latest
        // change: up = 100, down = 0, flat = 50.
        let series = rsi_wilder_series(&[10.0, 11.0, 11.0, 9.0], 1);
        assert_eq!(series[0], None);
        assert_close(series[1], 100.0);
        assert_close(series[2], 50.0);
        assert_close(series[3], 0.0);
    }

    #[test]
    fn streaming_matches_series_and_resets() {
        let closes = [10.0, 11.0, 10.0, 12.0, 11.0, 13.0, 12.5, 14.0];
        let series = rsi_wilder_series(&closes, 3);
        let mut state = WilderRsi::new(3).expect("non-zero period");
        assert_eq!(state.period(), 3);
        assert!(!state.is_ready());
        assert_eq!(state.avg_gain(), None);
        for (i, &close) in closes.iter().enumerate() {
            let current = state.push(close);
            match (current, series[i]) {
                (Some(a), Some(b)) => assert!((a - b).abs() < 1e-12),
                (None, None) => {}
                other => panic!("mismatch at {i}: {other:?}"),
            }
            assert_eq!(state.current(), current);
        }
        assert!(state.is_ready());
        assert!(state.avg_gain().is_some());
        assert!(state.avg_loss().is_some());
        state.reset();
        assert!(!state.is_ready());
        assert_eq!(state.current(), None);
        assert_eq!(state.push(10.0), None);
    }

    #[test]
    fn non_finite_close_resets_and_reseeds() {
        // After the NaN the state must re-seed from scratch:
        // closes 10, 11, 10, 12 reproduce the seed example (75).
        let closes = [10.0, 11.0, 10.0, 12.0, f64::NAN, 10.0, 11.0, 10.0, 12.0];
        let series = rsi_wilder_series(&closes, 3);
        assert_close(series[3], 75.0);
        assert_eq!(series[4], None);
        assert_eq!(series[5], None);
        assert_eq!(series[6], None);
        assert_eq!(series[7], None);
        assert_close(series[8], 75.0);
        let with_inf = rsi_wilder_series(&[1.0, f64::INFINITY, 2.0], 1);
        assert_eq!(with_inf, vec![None, None, None]);
    }

    #[test]
    fn values_stay_within_zero_and_hundred() {
        // Deterministic pseudo-random walk; no external crates.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut price = 100.0_f64;
        let closes: Vec<f64> = (0..5_000)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let step = ((state >> 33) % 400) as f64 / 100.0 - 2.0;
                price = (price + step).max(1.0);
                price
            })
            .collect();
        for period in [7_usize, 14] {
            let series = rsi_wilder_series(&closes, period);
            for (i, entry) in series.iter().enumerate() {
                if i < period {
                    assert_eq!(*entry, None);
                } else {
                    let value = entry.expect("ready after warm-up");
                    assert!((0.0..=100.0).contains(&value), "RSI {value} out of range");
                }
            }
            assert_eq!(last_rsi_wilder(&closes, period), series[closes.len() - 1]);
        }
    }

    #[test]
    fn averages_helper_rejects_invalid_inputs() {
        assert_close(rsi_from_averages(1.0, 1.0), 50.0);
        assert_close(rsi_from_averages(3.0, 1.0), 75.0);
        assert_close(rsi_from_averages(0.0, 0.0), 50.0);
        assert_close(rsi_from_averages(1.0, 0.0), 100.0);
        assert_close(rsi_from_averages(0.0, 1.0), 0.0);
        assert_eq!(rsi_from_averages(-1.0, 1.0), None);
        assert_eq!(rsi_from_averages(1.0, -1.0), None);
        assert_eq!(rsi_from_averages(f64::NAN, 1.0), None);
        assert_eq!(rsi_from_averages(1.0, f64::INFINITY), None);
    }

    #[test]
    fn cross_helpers_match_grid_entry_and_exit_shapes() {
        // Entry: cross below 30 needs prev >= 30 and curr < 30.
        assert!(rsi_crossed_below(Some(31.0), Some(29.0), 30.0));
        assert!(rsi_crossed_below(Some(30.0), Some(29.999), 30.0));
        assert!(!rsi_crossed_below(Some(29.0), Some(28.0), 30.0));
        assert!(!rsi_crossed_below(Some(31.0), Some(30.0), 30.0));
        assert!(!rsi_crossed_below(None, Some(29.0), 30.0));
        assert!(!rsi_crossed_below(Some(31.0), None, 30.0));
        // Exit: cross up to 50 needs prev < 50 and curr >= 50.
        assert!(rsi_crossed_above(Some(49.0), Some(50.0), 50.0));
        assert!(rsi_crossed_above(Some(49.999), Some(60.0), 50.0));
        assert!(!rsi_crossed_above(Some(50.0), Some(55.0), 50.0));
        assert!(!rsi_crossed_above(Some(49.0), Some(49.5), 50.0));
        assert!(!rsi_crossed_above(None, Some(60.0), 50.0));
        assert!(!rsi_crossed_above(Some(49.0), Some(f64::NAN), 50.0));
        assert!(!rsi_crossed_below(Some(31.0), Some(29.0), f64::NAN));
    }
}
