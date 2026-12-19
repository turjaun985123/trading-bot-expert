//! Property-style tests for moving-average crossover events.
//!
//! This module is a self-contained, pure-logic model of the Step 3 first
//! strategy shape (fast SMA 9 crossing slow SMA 21, e.g. on 15m closes).
//! It exists to pin down two invariants that any MA-cross implementation
//! must hold, over many deterministic pseudo-random price series as well
//! as hand-built ones:
//!
//! 1. **Alternation** — cross events strictly alternate bullish, bearish,
//!    bullish, ... Two bullish crosses can never appear back to back,
//!    because the fast average must cross back below the slow average
//!    before it can cross above again.
//! 2. **Warmup** — no event is emitted before both averages exist for the
//!    current *and* previous bar, i.e. never before index `slow_period`.
//!
//! No network, file I/O, API keys, or orders live here; the module only
//! reasons about close-price series handed to it. Nothing in it claims
//! predictive accuracy or profitability.

/// Tolerance below which a fast-minus-slow difference counts as zero.
pub const DIFF_EPSILON: f64 = 1e-12;

/// Direction of a moving-average crossover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossEvent {
    /// Fast average crossed from at-or-below to above the slow average.
    Bullish,
    /// Fast average crossed from at-or-above to below the slow average.
    Bearish,
}

impl CrossEvent {
    /// The opposite event; consecutive events must be opposites.
    pub fn opposite(self) -> Self {
        match self {
            CrossEvent::Bullish => CrossEvent::Bearish,
            CrossEvent::Bearish => CrossEvent::Bullish,
        }
    }
}

/// One detected crossover, located in the input series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossSignal {
    /// Index of the bar on which the cross completed.
    pub index: usize,
    /// Direction of the cross.
    pub event: CrossEvent,
    /// Fast SMA value at `index`.
    pub fast: f64,
    /// Slow SMA value at `index`.
    pub slow: f64,
}

/// Fast/slow SMA periods for the crossover model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaCrossConfig {
    /// Fast SMA period in bars.
    pub fast_period: usize,
    /// Slow SMA period in bars.
    pub slow_period: usize,
}

impl Default for MaCrossConfig {
    /// The Step 3 owner gate: fast 9, slow 21.
    fn default() -> Self {
        MaCrossConfig {
            fast_period: 9,
            slow_period: 21,
        }
    }
}

impl MaCrossConfig {
    /// Build a config, rejecting zero periods and `fast >= slow`.
    pub fn new(fast_period: usize, slow_period: usize) -> Option<Self> {
        let config = MaCrossConfig {
            fast_period,
            slow_period,
        };
        if config.is_valid() {
            Some(config)
        } else {
            None
        }
    }

    /// True when both periods are non-zero and fast is below slow.
    pub fn is_valid(&self) -> bool {
        self.fast_period > 0 && self.slow_period > self.fast_period
    }

    /// First bar index at which a cross can possibly be reported.
    ///
    /// Both averages must exist on the previous bar too, so the earliest
    /// cross completes one bar after the slow SMA first becomes defined
    /// (at index `slow_period - 1`), i.e. at index `slow_period`.
    pub fn warmup_bars(&self) -> usize {
        self.slow_period
    }
}

/// Simple moving average of `period` closes ending at `index`.
///
/// Returns `None` for a zero period, an out-of-range index, insufficient
/// history, or any non-finite close inside the window. Never panics.
pub fn sma_at(closes: &[f64], period: usize, index: usize) -> Option<f64> {
    if period == 0 || index >= closes.len() || index + 1 < period {
        return None;
    }
    let start = index + 1 - period;
    let window = closes.get(start..=index)?;
    let mut sum = 0.0_f64;
    for value in window {
        if !value.is_finite() {
            return None;
        }
        sum += value;
    }
    let mean = sum / period as f64;
    if mean.is_finite() {
        Some(mean)
    } else {
        None
    }
}

/// Sign of a difference, treating near-zero values as exactly zero.
pub fn diff_sign(diff: f64) -> i8 {
    if !diff.is_finite() || diff.abs() <= DIFF_EPSILON {
        0
    } else if diff > 0.0 {
        1
    } else {
        -1
    }
}

/// Detect all fast/slow SMA crossovers in `closes`.
///
/// The sign of `fast - slow` is tracked across bars where both averages
/// exist; zero (within [`DIFF_EPSILON`]) readings are ignored rather
/// than treated as a side, so a touch-and-go through equality still
/// counts as exactly one cross. An event fires only when the non-zero
/// sign flips, which is what guarantees strict alternation. Invalid
/// configs and short/empty/non-finite series yield no events.
pub fn detect_crosses(closes: &[f64], config: MaCrossConfig) -> Vec<CrossSignal> {
    let mut signals = Vec::new();
    if !config.is_valid() {
        return signals;
    }
    let mut prev_sign: i8 = 0;
    for index in 0..closes.len() {
        let fast = sma_at(closes, config.fast_period, index);
        let slow = sma_at(closes, config.slow_period, index);
        let (fast, slow) = match (fast, slow) {
            (Some(fast), Some(slow)) => (fast, slow),
            _ => continue,
        };
        let sign = diff_sign(fast - slow);
        if sign == 0 {
            continue;
        }
        if prev_sign != 0 && sign != prev_sign {
            let event = if sign > 0 {
                CrossEvent::Bullish
            } else {
                CrossEvent::Bearish
            };
            signals.push(CrossSignal {
                index,
                event,
                fast,
                slow,
            });
        }
        prev_sign = sign;
    }
    signals
}

/// Property: events strictly alternate bullish/bearish.
pub fn events_alternate(signals: &[CrossSignal]) -> bool {
    signals
        .windows(2)
        .all(|pair| pair[1].event == pair[0].event.opposite())
}

/// Property: every event index is at or after the warmup boundary and
/// indices strictly increase.
pub fn respects_warmup(signals: &[CrossSignal], config: MaCrossConfig) -> bool {
    let warmup = config.warmup_bars();
    let mut prev_index: Option<usize> = None;
    for signal in signals {
        if signal.index < warmup {
            return false;
        }
        if let Some(prev) = prev_index {
            if signal.index <= prev {
                return false;
            }
        }
        prev_index = Some(signal.index);
    }
    true
}

/// Property: each signal's fast/slow values sit on the side its event
/// claims (bullish ends above, bearish ends below), within epsilon.
pub fn sides_match_events(signals: &[CrossSignal]) -> bool {
    signals.iter().all(|signal| {
        let sign = diff_sign(signal.fast - signal.slow);
        match signal.event {
            CrossEvent::Bullish => sign > 0,
            CrossEvent::Bearish => sign < 0,
        }
    })
}

/// Outcome of checking every crossover property over one series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyReport {
    /// Number of cross events detected.
    pub cross_count: usize,
    /// Events strictly alternate.
    pub alternates: bool,
    /// No event before warmup; indices strictly increase.
    pub respects_warmup: bool,
    /// Fast/slow values agree with each event's direction.
    pub sides_match: bool,
}

impl PropertyReport {
    /// True when every checked property held.
    pub fn all_hold(&self) -> bool {
        self.alternates && self.respects_warmup && self.sides_match
    }
}

/// Run detection plus all property checks over one close series.
pub fn check_properties(closes: &[f64], config: MaCrossConfig) -> PropertyReport {
    let signals = detect_crosses(closes, config);
    PropertyReport {
        cross_count: signals.len(),
        alternates: events_alternate(&signals),
        respects_warmup: respects_warmup(&signals, config),
        sides_match: sides_match_events(&signals),
    }
}

/// Deterministic linear congruential generator for property series.
///
/// Fixed seeds keep the property tests reproducible on every platform;
/// this is test-data generation, not a source of trading signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Seed the generator; a zero seed is nudged to a fixed non-zero one.
    pub fn new(seed: u64) -> Self {
        Lcg {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// Next raw 64-bit value (Knuth MMIX LCG constants).
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }

    /// Next value in `[0.0, 1.0)` built from the top 53 bits.
    pub fn next_unit(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        bits as f64 / (1_u64 << 53) as f64
    }
}

/// Generate a deterministic positive random-walk close series.
///
/// Steps are bounded to roughly +/-2% of the current price and the walk
/// is floored above zero, so every close stays finite and positive.
/// A non-finite or non-positive `start` falls back to 100.0.
pub fn generate_walk(seed: u64, len: usize, start: f64) -> Vec<f64> {
    let mut price = if start.is_finite() && start > 0.0 {
        start
    } else {
        100.0
    };
    let mut rng = Lcg::new(seed);
    let mut closes = Vec::with_capacity(len);
    for _ in 0..len {
        closes.push(price);
        let step = (rng.next_unit() - 0.5) * 0.04;
        price *= 1.0 + step;
        if !price.is_finite() || price <= 0.0 {
            price = 100.0;
        }
    }
    closes
}

/// Generate a deterministic oscillating series that forces many crosses.
///
/// A sine wave around `center` guarantees repeated fast/slow crossings
/// for the default 9/21 periods when `len` spans several cycles.
pub fn generate_wave(len: usize, center: f64, amplitude: f64, period_bars: f64) -> Vec<f64> {
    let center = if center.is_finite() && center > 0.0 {
        center
    } else {
        100.0
    };
    let amplitude = if amplitude.is_finite() && amplitude >= 0.0 {
        amplitude.min(center * 0.9)
    } else {
        0.0
    };
    let period = if period_bars.is_finite() && period_bars > 1.0 {
        period_bars
    } else {
        40.0
    };
    let mut closes = Vec::with_capacity(len);
    for i in 0..len {
        let phase = (i as f64 / period) * std::f64::consts::TAU;
        closes.push(center + amplitude * phase.sin());
    }
    closes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_fast_9_slow_21_with_warmup_21() {
        let config = MaCrossConfig::default();
        assert_eq!(config.fast_period, 9);
        assert_eq!(config.slow_period, 21);
        assert!(config.is_valid());
        assert_eq!(config.warmup_bars(), 21);
        assert!(MaCrossConfig::new(9, 21).is_some());
        assert!(MaCrossConfig::new(21, 9).is_none());
        assert!(MaCrossConfig::new(0, 21).is_none());
        assert!(MaCrossConfig::new(9, 9).is_none());
    }

    #[test]
    fn wave_series_crosses_alternate_and_respect_warmup() {
        let config = MaCrossConfig::default();
        let closes = generate_wave(400, 100.0, 10.0, 60.0);
        let signals = detect_crosses(&closes, config);
        assert!(signals.len() >= 6, "wave should cross repeatedly");
        assert!(events_alternate(&signals));
        assert!(respects_warmup(&signals, config));
        assert!(sides_match_events(&signals));
        assert!(signals[0].index >= config.warmup_bars());
        let report = check_properties(&closes, config);
        assert!(report.all_hold());
        assert_eq!(report.cross_count, signals.len());
    }

    #[test]
    fn random_walks_hold_properties_for_many_seeds() {
        let config = MaCrossConfig::default();
        let mut total_crosses = 0_usize;
        for seed in 1..=64_u64 {
            let closes = generate_walk(seed, 500, 100.0);
            assert_eq!(closes.len(), 500);
            assert!(closes.iter().all(|c| c.is_finite() && *c > 0.0));
            let report = check_properties(&closes, config);
            assert!(report.all_hold(), "seed {seed} broke a property");
            total_crosses = total_crosses.saturating_add(report.cross_count);
        }
        assert!(total_crosses > 0, "walks should produce some crosses");
    }

    #[test]
    fn no_event_before_warmup_even_with_violent_early_move() {
        let config = MaCrossConfig::default();
        // Crash then spike entirely inside the warmup window, then flat.
        let mut closes = vec![100.0; 10];
        closes.extend(vec![50.0; 5]);
        closes.extend(vec![200.0; 40]);
        let signals = detect_crosses(&closes, config);
        assert!(respects_warmup(&signals, config));
        assert!(signals.iter().all(|s| s.index >= 21));
        // A series shorter than the warmup can never cross.
        let short = generate_wave(20, 100.0, 10.0, 8.0);
        assert!(detect_crosses(&short, config).is_empty());
        let exactly_warmup = generate_wave(21, 100.0, 10.0, 8.0);
        assert!(detect_crosses(&exactly_warmup, config).is_empty());
    }

    #[test]
    fn flat_and_monotonic_series_never_cross() {
        let config = MaCrossConfig::default();
        let flat = vec![42.0; 200];
        assert!(detect_crosses(&flat, config).is_empty());
        let rising: Vec<f64> = (0..200).map(|i| 100.0 + i as f64).collect();
        assert!(detect_crosses(&rising, config).is_empty());
        let falling: Vec<f64> = (0..200).map(|i| 300.0 - i as f64).collect();
        assert!(detect_crosses(&falling, config).is_empty());
    }

    #[test]
    fn empty_short_and_malformed_inputs_never_panic() {
        let config = MaCrossConfig::default();
        assert!(detect_crosses(&[], config).is_empty());
        assert!(detect_crosses(&[1.0], config).is_empty());
        let with_nan = vec![f64::NAN; 100];
        assert!(detect_crosses(&with_nan, config).is_empty());
        let with_inf = vec![f64::INFINITY; 100];
        assert!(detect_crosses(&with_inf, config).is_empty());
        let bad = MaCrossConfig {
            fast_period: 21,
            slow_period: 9,
        };
        let closes = generate_wave(200, 100.0, 10.0, 40.0);
        assert!(detect_crosses(&closes, bad).is_empty());
        assert!(sma_at(&closes, 0, 50).is_none());
        assert!(sma_at(&closes, 9, usize::MAX).is_none());
        assert!(sma_at(&[], 9, 0).is_none());
    }

    #[test]
    fn sma_at_matches_hand_computed_window() {
        let closes: Vec<f64> = (1..=10).map(|i| i as f64).collect();
        let mean = sma_at(&closes, 3, 2).expect("window exists");
        assert!((mean - 2.0).abs() < 1e-9);
        let last = sma_at(&closes, 10, 9).expect("full window exists");
        assert!((last - 5.5).abs() < 1e-9);
        assert!(sma_at(&closes, 3, 1).is_none());
    }

    #[test]
    fn alternation_checker_rejects_repeated_direction() {
        let bullish = CrossSignal {
            index: 30,
            event: CrossEvent::Bullish,
            fast: 101.0,
            slow: 100.0,
        };
        let bullish_again = CrossSignal {
            index: 40,
            ..bullish
        };
        let bearish = CrossSignal {
            index: 50,
            event: CrossEvent::Bearish,
            fast: 99.0,
            slow: 100.0,
        };
        assert!(!events_alternate(&[bullish, bullish_again]));
        assert!(events_alternate(&[bullish, bearish]));
        assert!(events_alternate(&[]));
        assert!(events_alternate(&[bullish]));
        assert_eq!(CrossEvent::Bullish.opposite(), CrossEvent::Bearish);
        // Warmup checker rejects an early index and non-increasing ones.
        let config = MaCrossConfig::default();
        let early = CrossSignal {
            index: 5,
            ..bullish
        };
        assert!(!respects_warmup(&[early], config));
        assert!(!respects_warmup(&[bearish, bullish], config));
        assert!(respects_warmup(&[bullish, bearish], config));
    }

    #[test]
    fn smaller_periods_also_alternate_over_walks_and_waves() {
        for (fast, slow) in [(2_usize, 3_usize), (3, 5), (5, 13), (9, 21), (12, 26)] {
            let config = MaCrossConfig::new(fast, slow).expect("valid periods");
            for seed in 1..=16_u64 {
                let closes = generate_walk(seed * 7 + fast as u64, 300, 250.0);
                let report = check_properties(&closes, config);
                assert!(report.all_hold(), "fast {fast} slow {slow} seed {seed}");
            }
            let wave = generate_wave(300, 100.0, 15.0, 36.0);
            let signals = detect_crosses(&wave, config);
            assert!(!signals.is_empty());
            assert!(events_alternate(&signals));
            assert!(signals[0].index >= slow);
        }
    }

    #[test]
    fn generators_are_deterministic() {
        let a = generate_walk(42, 128, 100.0);
        let b = generate_walk(42, 128, 100.0);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b.iter()) {
            assert!((x - y).abs() < 1e-12);
        }
        let wave = generate_wave(0, 100.0, 10.0, 40.0);
        assert!(wave.is_empty());
        let clamped = generate_wave(10, -5.0, f64::NAN, 0.0);
        assert!(clamped.iter().all(|c| c.is_finite() && *c > 0.0));
    }
}
