//! Exponential moving average (EMA) indicator.
//!
//! An EMA weights recent observations more heavily than older ones. For a
//! period `n`, the smoothing factor is `alpha = 2 / (n + 1)` and each new
//! value is `alpha * input + (1 - alpha) * previous_ema`.
//!
//! Two seeding strategies are supported:
//!
//! * [`EmaSeed::Sma`] (the default): the first EMA value is the simple
//!   moving average of the first `period` finite inputs, so the indicator
//!   becomes ready only after that many inputs. This is the conventional
//!   definition used by most charting packages.
//! * [`EmaSeed::FirstValue`]: the first finite input is taken as the initial
//!   EMA value, so the indicator is ready immediately. This reacts sooner
//!   but is biased toward the earliest observation.
//!
//! Non-finite inputs (`NaN`, infinities) are ignored: they neither advance
//! the sample count nor change the current value. A period of zero is
//! clamped to one, which makes the EMA track the latest input exactly.
//!
//! This module is market-agnostic and performs no I/O. It makes no claim
//! about predictive accuracy; it only computes the statistic described
//! above.

/// How an [`Ema`] obtains its first value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EmaSeed {
    /// Seed with the simple moving average of the first `period` inputs.
    #[default]
    Sma,
    /// Seed with the first finite input value.
    FirstValue,
}

/// Smoothing factor `alpha = 2 / (period + 1)` for the given period.
///
/// A period of zero is clamped to one, yielding `alpha = 1.0`.
pub fn alpha_for_period(period: usize) -> f64 {
    let effective = period.max(1);
    let denominator = effective as f64 + 1.0;
    2.0 / denominator
}

/// Streaming exponential moving average.
///
/// Feed observations one at a time with [`Ema::update`]; it returns the
/// current EMA value once the indicator is seeded, or `None` while it is
/// still warming up (only possible with [`EmaSeed::Sma`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ema {
    /// Number of periods the EMA is configured for (at least one).
    pub period: usize,
    /// Smoothing factor derived from `period`; see [`alpha_for_period`].
    pub alpha: f64,
    /// Seeding strategy used before the first value is available.
    pub seed: EmaSeed,
    /// Current EMA value, or `None` while warming up.
    pub value: Option<f64>,
    /// Number of finite inputs accepted so far.
    pub count: usize,
    /// Running sum of warm-up inputs, used only for [`EmaSeed::Sma`].
    pub seed_sum: f64,
}

impl Ema {
    /// Creates an EMA for `period` using the default [`EmaSeed::Sma`]
    /// seeding. A period of zero is clamped to one.
    pub fn new(period: usize) -> Self {
        Self::with_seed(period, EmaSeed::Sma)
    }

    /// Creates an EMA for `period` with an explicit seeding strategy.
    /// A period of zero is clamped to one.
    pub fn with_seed(period: usize, seed: EmaSeed) -> Self {
        let period = period.max(1);
        Self {
            period,
            alpha: alpha_for_period(period),
            seed,
            value: None,
            count: 0,
            seed_sum: 0.0,
        }
    }

    /// Creates an EMA, returning `None` if `period` is zero instead of
    /// clamping it.
    pub fn try_new(period: usize, seed: EmaSeed) -> Option<Self> {
        if period == 0 {
            None
        } else {
            Some(Self::with_seed(period, seed))
        }
    }

    /// Feeds one observation and returns the EMA value after including it,
    /// or `None` while still warming up.
    ///
    /// Non-finite inputs are ignored and the previous value (possibly
    /// `None`) is returned unchanged.
    pub fn update(&mut self, input: f64) -> Option<f64> {
        if !input.is_finite() {
            return self.value;
        }
        self.count = self.count.saturating_add(1);
        let period = self.period.max(1);
        let next = match self.value {
            Some(previous) => self.alpha * input + (1.0 - self.alpha) * previous,
            None => match self.seed {
                EmaSeed::FirstValue => input,
                EmaSeed::Sma => {
                    self.seed_sum += input;
                    if self.count < period {
                        return None;
                    }
                    self.seed_sum / period as f64
                }
            },
        };
        self.value = Some(next);
        self.value
    }

    /// Current EMA value, or `None` while warming up.
    pub fn value(&self) -> Option<f64> {
        self.value
    }

    /// Whether the EMA has been seeded and produces values.
    pub fn is_ready(&self) -> bool {
        self.value.is_some()
    }

    /// Number of additional finite inputs needed before the EMA is ready.
    /// Zero once seeded, and always zero for [`EmaSeed::FirstValue`] after
    /// the first input.
    pub fn warmup_remaining(&self) -> usize {
        if self.is_ready() {
            0
        } else {
            self.period.max(1).saturating_sub(self.count)
        }
    }

    /// Clears all state, keeping the period, alpha, and seeding strategy.
    pub fn reset(&mut self) {
        self.value = None;
        self.count = 0;
        self.seed_sum = 0.0;
    }
}

impl Default for Ema {
    /// A 14-period EMA with [`EmaSeed::Sma`] seeding.
    fn default() -> Self {
        Self::new(14)
    }
}

/// Computes the EMA of `values` at every position.
///
/// The returned vector has the same length as `values`. Entries are `None`
/// while the indicator is warming up; a non-finite input repeats the
/// previous entry (which may itself be `None`). Empty input yields an
/// empty vector.
pub fn ema_series(values: &[f64], period: usize, seed: EmaSeed) -> Vec<Option<f64>> {
    let mut ema = Ema::with_seed(period, seed);
    values.iter().map(|&input| ema.update(input)).collect()
}

/// Computes only the final EMA value of `values`.
///
/// Returns `None` for empty input, or when fewer than `period` finite
/// inputs are present under [`EmaSeed::Sma`] seeding.
pub fn ema_last(values: &[f64], period: usize, seed: EmaSeed) -> Option<f64> {
    let mut ema = Ema::with_seed(period, seed);
    for &input in values {
        ema.update(input);
    }
    ema.value()
}

/// Difference between a fast and a slow EMA at every position
/// (`fast - slow`), a common trend-strength input.
///
/// The returned vector has the same length as `values`; entries are `None`
/// until both EMAs are ready. If `fast_period` is zero, `slow_period` is
/// zero, or `fast_period >= slow_period`, every entry is `None`, since the
/// fast/slow relationship would be meaningless.
pub fn ema_spread(
    values: &[f64],
    fast_period: usize,
    slow_period: usize,
    seed: EmaSeed,
) -> Vec<Option<f64>> {
    if fast_period == 0 || slow_period == 0 || fast_period >= slow_period {
        return vec![None; values.len()];
    }
    let fast = ema_series(values, fast_period, seed);
    let slow = ema_series(values, slow_period, seed);
    fast.iter()
        .zip(slow.iter())
        .map(|(fast_value, slow_value)| match (fast_value, slow_value) {
            (Some(fast_value), Some(slow_value)) => Some(fast_value - slow_value),
            _ => None,
        })
        .collect()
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

    fn assert_option_close(actual: Option<f64>, expected: f64) {
        match actual {
            Some(value) => assert_close(value, expected),
            None => panic!("expected Some({expected}), got None"),
        }
    }

    #[test]
    fn alpha_matches_formula_and_clamps_zero_period() {
        assert_close(alpha_for_period(1), 1.0);
        assert_close(alpha_for_period(9), 0.2);
        assert_close(alpha_for_period(19), 0.1);
        assert_close(alpha_for_period(0), 1.0);
    }

    #[test]
    fn sma_seed_warms_up_then_smooths() {
        // Period 3 => alpha 0.5; seed is mean(1, 2, 3) = 2.
        let series = ema_series(&[1.0, 2.0, 3.0, 4.0, 5.0], 3, EmaSeed::Sma);
        assert_eq!(series.len(), 5);
        assert_eq!(series[0], None);
        assert_eq!(series[1], None);
        assert_option_close(series[2], 2.0);
        assert_option_close(series[3], 3.0);
        assert_option_close(series[4], 4.0);
    }

    #[test]
    fn first_value_seed_is_ready_immediately() {
        // Period 3 => alpha 0.5; seed 10, then 0.5 * 20 + 0.5 * 10 = 15.
        let series = ema_series(&[10.0, 20.0, 20.0], 3, EmaSeed::FirstValue);
        assert_option_close(series[0], 10.0);
        assert_option_close(series[1], 15.0);
        assert_option_close(series[2], 17.5);
    }

    #[test]
    fn streaming_matches_batch_and_tracks_warmup() {
        let values = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0];
        let mut ema = Ema::new(4);
        assert!(!ema.is_ready());
        assert_eq!(ema.warmup_remaining(), 4);
        let mut last = None;
        for &input in &values {
            last = ema.update(input);
        }
        assert!(ema.is_ready());
        assert_eq!(ema.warmup_remaining(), 0);
        assert_eq!(ema.count, values.len());
        let batch = ema_last(&values, 4, EmaSeed::Sma);
        match (last, batch) {
            (Some(streamed), Some(batched)) => assert_close(streamed, batched),
            other => panic!("expected both values present, got {other:?}"),
        }
    }

    #[test]
    fn empty_short_and_non_finite_inputs_do_not_panic() {
        assert!(ema_series(&[], 5, EmaSeed::Sma).is_empty());
        assert_eq!(ema_last(&[], 5, EmaSeed::FirstValue), None);
        assert_eq!(ema_last(&[1.0, 2.0], 5, EmaSeed::Sma), None);

        let mut ema = Ema::with_seed(2, EmaSeed::FirstValue);
        assert_eq!(ema.update(f64::NAN), None);
        assert_option_close(ema.update(10.0), 10.0);
        assert_option_close(ema.update(f64::INFINITY), 10.0);
        assert_eq!(ema.count, 1);
    }

    #[test]
    fn zero_period_is_rejected_by_try_new_and_clamped_by_new() {
        assert_eq!(Ema::try_new(0, EmaSeed::Sma), None);
        assert!(Ema::try_new(3, EmaSeed::Sma).is_some());

        let mut ema = Ema::new(0);
        assert_eq!(ema.period, 1);
        assert_option_close(ema.update(7.0), 7.0);
        assert_option_close(ema.update(9.0), 9.0);
    }

    #[test]
    fn constant_input_yields_constant_ema_and_reset_clears_state() {
        let mut ema = Ema::new(3);
        for _ in 0..6 {
            ema.update(42.0);
        }
        assert_option_close(ema.value(), 42.0);

        ema.reset();
        assert_eq!(ema.value(), None);
        assert_eq!(ema.count, 0);
        assert_eq!(ema.warmup_remaining(), 3);
        assert_eq!(ema.update(1.0), None);
    }

    #[test]
    fn spread_is_none_until_both_ready_and_validates_periods() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let spread = ema_spread(&values, 2, 4, EmaSeed::Sma);
        assert_eq!(spread.len(), values.len());
        assert_eq!(spread[0], None);
        assert_eq!(spread[2], None);
        // Rising series: fast EMA sits above slow EMA once both are ready.
        match spread[5] {
            Some(value) => assert!(value > 0.0, "expected positive spread, got {value}"),
            None => panic!("expected spread to be ready at the last position"),
        }

        let invalid = ema_spread(&values, 4, 4, EmaSeed::Sma);
        assert!(invalid.iter().all(Option::is_none));
        assert!(ema_spread(&[], 2, 4, EmaSeed::Sma).is_empty());
    }
}
