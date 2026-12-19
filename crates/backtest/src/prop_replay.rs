//! Property-style tests for replay cursor and fill timing invariants.
//!
//! This module is pure logic with no I/O. It provides a small deterministic
//! generator (a linear congruential generator, no external crates), a replay
//! cursor over a bar series, a next-bar-open fill simulator, and invariant
//! checkers that can be run over many generated cases. The invariants under
//! test are the ones a backtest must never break:
//!
//! * The replay cursor only moves forward, visits every bar exactly once in
//!   order, peeking never advances it, and exhaustion is stable.
//! * A signal produced on bar `i` can only fill on bar `i + 1` or later,
//!   never on the same bar (no look-ahead), and a signal on the final bar
//!   never fills.
//! * A fill's price and timestamp come from the fill bar itself, and fills
//!   stay in bar order.
//! * Causality: truncating the series cannot change fills that already
//!   happened inside the retained prefix.
//!
//! Generated candles are synthetic and labelled as such; nothing here talks
//! to any exchange, holds credentials, or places orders.

/// Tolerance used for all floating-point comparisons in this module.
pub const EPSILON: f64 = 1e-9;

/// Fifteen minutes in milliseconds, the Step 3 strategy timeframe.
pub const FIFTEEN_MINUTES_MS: i64 = 900_000;

/// Direction of a signal or fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Open or increase a long position.
    Buy,
    /// Close or decrease a long position.
    Sell,
}

/// One synthetic OHLC bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Bar open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price inside the bar.
    pub high: f64,
    /// Lowest traded price inside the bar.
    pub low: f64,
    /// Closing price.
    pub close: f64,
}

impl Candle {
    /// Returns `true` when prices are finite, positive, and OHLC-consistent.
    pub fn is_valid(&self) -> bool {
        let finite = self.open.is_finite()
            && self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite();
        let positive = self.open > 0.0 && self.high > 0.0 && self.low > 0.0 && self.close > 0.0;
        let body_high = self.open.max(self.close);
        let body_low = self.open.min(self.close);
        finite
            && positive
            && self.low <= body_low
            && self.high >= body_high
            && self.low <= self.high
    }
}

/// A strategy decision made after seeing bar `bar_index` close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signal {
    /// Index of the bar whose close produced this signal.
    pub bar_index: usize,
    /// Requested direction.
    pub side: Side,
}

/// An executed fill resulting from a signal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Index of the bar that produced the signal.
    pub signal_bar: usize,
    /// Index of the bar on which the fill executed.
    pub fill_bar: usize,
    /// Direction that was filled.
    pub side: Side,
    /// Execution price.
    pub price: f64,
    /// Timestamp of the fill bar's open, in milliseconds.
    pub fill_time_ms: i64,
}

/// Deterministic linear congruential generator for property cases.
///
/// The same seed always produces the same sequence on every platform, which
/// keeps property failures reproducible in CI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Creates a generator from `seed`. A zero seed is remapped so the
    /// sequence does not degenerate.
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    /// Advances the generator and returns the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Xorshift the high bits down so small moduli are not patterned.
        let mut value = self.state;
        value ^= value >> 33;
        value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
        value ^= value >> 33;
        value
    }

    /// Returns a value in `0..bound`, or `0` when `bound` is zero.
    pub fn next_below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        let bound_u64 = u64::try_from(bound).unwrap_or(u64::MAX);
        let drawn = self.next_u64() % bound_u64;
        usize::try_from(drawn).unwrap_or(0)
    }

    /// Returns a value in the half-open interval `[0.0, 1.0)`.
    pub fn next_unit(&mut self) -> f64 {
        let drawn = self.next_u64() >> 11;
        let scaled = f64::from(u32::try_from(drawn >> 21).unwrap_or(u32::MAX));
        scaled / (f64::from(u32::MAX) + 1.0)
    }

    /// Returns `true` with probability `permille / 1000`, clamped to 1000.
    pub fn next_bool_permille(&mut self, permille: u32) -> bool {
        let clamped = permille.min(1000);
        self.next_below(1000) < usize::try_from(clamped).unwrap_or(1000)
    }
}

/// A forward-only cursor replaying a series of `len` bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayCursor {
    /// Total number of bars in the series.
    pub len: usize,
    /// Index of the next bar to visit; equals `len` when exhausted.
    pub position: usize,
}

impl ReplayCursor {
    /// Creates a cursor positioned before the first of `len` bars.
    pub fn new(len: usize) -> Self {
        Self { len, position: 0 }
    }

    /// Total number of bars in the series.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when the series has no bars at all.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Index of the next bar to visit.
    pub fn position(&self) -> usize {
        self.position.min(self.len)
    }

    /// Number of bars not yet visited.
    pub fn remaining(&self) -> usize {
        self.len.saturating_sub(self.position)
    }

    /// Returns `true` once every bar has been visited.
    pub fn is_exhausted(&self) -> bool {
        self.position >= self.len
    }

    /// Returns the index of the next bar without advancing the cursor.
    pub fn peek_index(&self) -> Option<usize> {
        if self.is_exhausted() {
            None
        } else {
            Some(self.position)
        }
    }

    /// Visits the next bar and advances, or returns `None` when exhausted.
    /// Calling this after exhaustion keeps returning `None`.
    pub fn advance(&mut self) -> Option<usize> {
        let index = self.peek_index()?;
        self.position = self.position.saturating_add(1).min(self.len);
        Some(index)
    }

    /// Advances by up to `count` bars, stopping at exhaustion, and returns
    /// how many bars were actually skipped over.
    pub fn advance_by(&mut self, count: usize) -> usize {
        let step = count.min(self.remaining());
        self.position = self.position.saturating_add(step).min(self.len);
        step
    }

    /// Moves forward to `target`, clamped to the series length. Seeking to
    /// an earlier position is a no-op: the cursor never moves backwards.
    /// Returns the resulting position.
    pub fn seek_forward(&mut self, target: usize) -> usize {
        let clamped = target.min(self.len);
        if clamped > self.position {
            self.position = clamped;
        }
        self.position()
    }

    /// Restarts replay from the first bar.
    pub fn reset(&mut self) {
        self.position = 0;
    }
}

/// Accumulates invariant check results for one property run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvariantReport {
    /// Number of individual checks performed.
    pub checks_run: usize,
    /// Human-readable descriptions of every violated invariant.
    pub violations: Vec<String>,
}

impl InvariantReport {
    /// Creates an empty report.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one check; a `false` condition appends a violation.
    pub fn check(&mut self, condition: bool, message: &str) {
        self.checks_run = self.checks_run.saturating_add(1);
        if !condition {
            self.violations.push(message.to_owned());
        }
    }

    /// Returns `true` when no invariant was violated.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of violated invariants.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// Merges another report into this one.
    pub fn absorb(&mut self, other: InvariantReport) {
        self.checks_run = self.checks_run.saturating_add(other.checks_run);
        self.violations.extend(other.violations);
    }
}

/// Aggregate result of running many generated property cases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuiteReport {
    /// Number of generated cases executed.
    pub cases_run: usize,
    /// Total invariant checks performed across all cases.
    pub checks_run: usize,
    /// Every violation found, prefixed with its case number.
    pub violations: Vec<String>,
}

impl SuiteReport {
    /// Returns `true` when every case satisfied every invariant.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of violated invariants across the suite.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }
}

/// Returns `true` when two prices agree within [`EPSILON`].
pub fn approx_eq(left: f64, right: f64) -> bool {
    left.is_finite() && right.is_finite() && (left - right).abs() <= EPSILON
}

/// Generates `count` synthetic, OHLC-valid candles from `seed`.
///
/// Bar open times start at `start_ms` and step by `interval_ms` (clamped to
/// at least one millisecond). Prices follow a deterministic random walk and
/// stay strictly positive. An empty series is returned for `count == 0`.
pub fn generate_candles(seed: u64, count: usize, start_ms: i64, interval_ms: i64) -> Vec<Candle> {
    let interval = interval_ms.max(1);
    let mut rng = Lcg::new(seed);
    let mut candles = Vec::with_capacity(count);
    let mut previous_close = 100.0_f64;
    for index in 0..count {
        let open = previous_close;
        let drift = (rng.next_unit() - 0.48) * 2.0;
        let close = (open + drift).max(0.01);
        let high = open.max(close) + rng.next_unit() * 0.5;
        let low = (open.min(close) - rng.next_unit() * 0.5).max(0.01);
        let step = i64::try_from(index).unwrap_or(i64::MAX);
        let open_time_ms = start_ms.saturating_add(step.saturating_mul(interval));
        candles.push(Candle {
            open_time_ms,
            open,
            high,
            low,
            close,
        });
        previous_close = close;
    }
    candles
}

/// Generates signals over `bar_count` bars from `seed`.
///
/// Each bar independently produces a signal with probability
/// `density_permille / 1000` (clamped). Signals come out in ascending bar
/// order with at most one signal per bar.
pub fn generate_signals(seed: u64, bar_count: usize, density_permille: u32) -> Vec<Signal> {
    let mut rng = Lcg::new(seed);
    let mut signals = Vec::new();
    for bar_index in 0..bar_count {
        if rng.next_bool_permille(density_permille) {
            let side = if rng.next_bool_permille(500) {
                Side::Buy
            } else {
                Side::Sell
            };
            signals.push(Signal { bar_index, side });
        }
    }
    signals
}

/// Simulates fills for `signals` over `candles` using next-bar-open rules.
///
/// A signal on bar `i` fills at the open of bar `i + 1`. Signals on the
/// final bar, or pointing outside the series, never fill. Fill order
/// follows signal order.
pub fn simulate_fills(candles: &[Candle], signals: &[Signal]) -> Vec<Fill> {
    let mut fills = Vec::new();
    for signal in signals {
        let Some(fill_bar) = signal.bar_index.checked_add(1) else {
            continue;
        };
        let Some(bar) = candles.get(fill_bar) else {
            continue;
        };
        fills.push(Fill {
            signal_bar: signal.bar_index,
            fill_bar,
            side: signal.side,
            price: bar.open,
            fill_time_ms: bar.open_time_ms,
        });
    }
    fills
}

/// Checks every replay-cursor invariant for a series of `len` bars.
pub fn check_cursor_invariants(len: usize) -> InvariantReport {
    let mut report = InvariantReport::new();
    let mut cursor = ReplayCursor::new(len);
    report.check(cursor.position() == 0, "cursor starts at position zero");
    report.check(cursor.remaining() == len, "remaining equals len at start");
    report.check(cursor.is_empty() == (len == 0), "is_empty matches len");
    report.check(
        cursor.is_exhausted() == (len == 0),
        "only an empty series starts exhausted",
    );

    let mut expected = 0_usize;
    let mut previous_position = 0_usize;
    while let Some(index) = cursor.advance() {
        report.check(index == expected, "advance visits bars in order");
        report.check(
            cursor.position() >= previous_position,
            "position never moves backwards",
        );
        report.check(
            cursor.position().saturating_add(cursor.remaining()) == len,
            "position plus remaining equals len",
        );
        previous_position = cursor.position();
        expected = expected.saturating_add(1);
        // Peeking must be a pure observation.
        let before = cursor.position();
        let peeked = cursor.peek_index();
        report.check(cursor.position() == before, "peek does not advance");
        report.check(peeked == cursor.peek_index(), "repeated peek is stable");
    }
    report.check(expected == len, "every bar visited exactly once");
    report.check(cursor.is_exhausted(), "cursor exhausted after last bar");
    report.check(cursor.peek_index().is_none(), "no peek past the end");
    report.check(cursor.advance().is_none(), "advance past end is None");
    report.check(
        cursor.advance().is_none() && cursor.position() == len,
        "exhaustion is stable and position stays at len",
    );

    cursor.reset();
    report.check(cursor.position() == 0, "reset returns to the first bar");
    report.check(cursor.remaining() == len, "reset restores remaining");
    report
}

/// Checks that a candle series is valid and evenly spaced in time.
pub fn check_candle_series(candles: &[Candle], interval_ms: i64) -> InvariantReport {
    let mut report = InvariantReport::new();
    for candle in candles {
        report.check(candle.is_valid(), "generated candle is OHLC-valid");
    }
    for pair in candles.windows(2) {
        let gap = pair[1].open_time_ms.saturating_sub(pair[0].open_time_ms);
        report.check(gap > 0, "open times strictly increase");
        if interval_ms > 0 {
            report.check(gap == interval_ms, "open times step by the interval");
        }
    }
    report
}

/// Checks fill timing invariants for `fills` produced from `signals`.
///
/// Assumes signals are in ascending bar order, as [`generate_signals`]
/// produces. Every fill must execute exactly on the bar after its signal,
/// at that bar's open price and open time, inside that bar's range, and
/// fills must stay in bar order. No fill may exist without a signal.
pub fn check_fill_timing(
    candles: &[Candle],
    signals: &[Signal],
    fills: &[Fill],
) -> InvariantReport {
    let mut report = InvariantReport::new();
    report.check(
        fills.len() <= signals.len(),
        "never more fills than signals",
    );
    let fillable = signals
        .iter()
        .filter(|signal| signal.bar_index.saturating_add(1) < candles.len())
        .count();
    report.check(
        fills.len() == fillable,
        "every signal before the last bar fills exactly once",
    );

    let mut previous_fill_bar: Option<usize> = None;
    for fill in fills {
        report.check(
            fill.fill_bar > fill.signal_bar,
            "fill bar is strictly after signal bar",
        );
        report.check(
            fill.fill_bar == fill.signal_bar.saturating_add(1),
            "fill executes on the next bar, not later",
        );
        report.check(
            fill.fill_bar < candles.len(),
            "fill bar is inside the series",
        );
        let matched = signals
            .iter()
            .any(|s| s.bar_index == fill.signal_bar && s.side == fill.side);
        report.check(matched, "every fill matches a signal and its side");
        if let Some(previous) = previous_fill_bar {
            report.check(fill.fill_bar >= previous, "fills stay in bar order");
        }
        previous_fill_bar = Some(fill.fill_bar);

        if let Some(bar) = candles.get(fill.fill_bar) {
            report.check(
                approx_eq(fill.price, bar.open),
                "fill price equals fill bar open",
            );
            report.check(
                fill.price >= bar.low - EPSILON && fill.price <= bar.high + EPSILON,
                "fill price lies inside fill bar range",
            );
            report.check(
                fill.fill_time_ms == bar.open_time_ms,
                "fill time equals fill bar open time",
            );
        }
        if let Some(signal_bar) = candles.get(fill.signal_bar) {
            report.check(
                fill.fill_time_ms > signal_bar.open_time_ms,
                "fill time is after signal bar open time",
            );
        }
    }
    report
}

/// Checks causality: fills inside a truncated prefix must be identical to
/// the corresponding fills from the full series. If a fill depended on bars
/// after its own fill bar, some prefix would expose the difference.
pub fn check_no_lookahead(candles: &[Candle], signals: &[Signal]) -> InvariantReport {
    let mut report = InvariantReport::new();
    let full = simulate_fills(candles, signals);
    for fill in &full {
        report.check(
            fill.fill_bar > fill.signal_bar,
            "no fill on or before its signal bar",
        );
    }
    for prefix_len in 0..=candles.len() {
        let prefix = &candles[..prefix_len];
        let prefix_fills = simulate_fills(prefix, signals);
        let expected: Vec<&Fill> = full
            .iter()
            .filter(|fill| fill.fill_bar < prefix_len)
            .collect();
        report.check(
            prefix_fills.len() == expected.len(),
            "prefix keeps exactly the fills inside it",
        );
        for (actual, wanted) in prefix_fills.iter().zip(expected.iter()) {
            let same = actual.signal_bar == wanted.signal_bar
                && actual.fill_bar == wanted.fill_bar
                && actual.side == wanted.side
                && actual.fill_time_ms == wanted.fill_time_ms
                && approx_eq(actual.price, wanted.price);
            report.check(same, "prefix fill matches full-series fill");
        }
    }
    report
}

/// Runs `cases` generated property cases derived from `seed`.
///
/// Case shapes vary deterministically: empty and short series, sparse and
/// dense signals, and both one-minute and fifteen-minute bar spacing. Each
/// case checks cursor, candle-series, fill-timing, no-lookahead, and
/// generator-determinism invariants.
pub fn run_property_suite(seed: u64, cases: usize) -> SuiteReport {
    let mut suite = SuiteReport::default();
    for case in 0..cases {
        let case_offset = u64::try_from(case).unwrap_or(u64::MAX);
        let case_seed = seed.wrapping_add(case_offset.wrapping_mul(0x2545_F491));
        let mut shape = Lcg::new(case_seed);
        let bar_count = shape.next_below(65);
        let density = u32::try_from(shape.next_below(501)).unwrap_or(0);
        let interval = if shape.next_bool_permille(500) {
            FIFTEEN_MINUTES_MS
        } else {
            60_000
        };
        let start_ms = 1_700_000_000_000_i64;
        let candles = generate_candles(case_seed, bar_count, start_ms, interval);
        let signals = generate_signals(case_seed ^ 0xA5A5_A5A5, bar_count, density);
        let fills = simulate_fills(&candles, &signals);

        let mut report = InvariantReport::new();
        report.absorb(check_cursor_invariants(bar_count));
        report.absorb(check_candle_series(&candles, interval));
        report.absorb(check_fill_timing(&candles, &signals, &fills));
        report.absorb(check_no_lookahead(&candles, &signals));

        // Determinism: regenerating from the same seed reproduces the case.
        let regenerated = generate_candles(case_seed, bar_count, start_ms, interval);
        report.check(
            regenerated.len() == candles.len(),
            "regeneration keeps the same length",
        );
        for (first, second) in candles.iter().zip(regenerated.iter()) {
            let same = first.open_time_ms == second.open_time_ms
                && approx_eq(first.open, second.open)
                && approx_eq(first.high, second.high)
                && approx_eq(first.low, second.low)
                && approx_eq(first.close, second.close);
            report.check(same, "regeneration reproduces identical candles");
        }

        suite.cases_run = suite.cases_run.saturating_add(1);
        suite.checks_run = suite.checks_run.saturating_add(report.checks_run);
        for violation in report.violations {
            suite.violations.push(format!("case {case}: {violation}"));
        }
    }
    suite
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_visits_every_bar_once_in_order() {
        let mut cursor = ReplayCursor::new(5);
        let mut visited = Vec::new();
        while let Some(index) = cursor.advance() {
            visited.push(index);
        }
        assert_eq!(visited, vec![0, 1, 2, 3, 4]);
        assert!(cursor.is_exhausted());
        assert_eq!(cursor.remaining(), 0);
        assert_eq!(cursor.advance(), None);
        assert_eq!(cursor.advance(), None);
        assert_eq!(cursor.position(), 5);
    }

    #[test]
    fn cursor_peek_seek_and_reset_never_go_backwards() {
        let mut cursor = ReplayCursor::new(10);
        assert_eq!(cursor.peek_index(), Some(0));
        assert_eq!(cursor.peek_index(), Some(0));
        assert_eq!(cursor.position(), 0);
        assert_eq!(cursor.seek_forward(4), 4);
        assert_eq!(cursor.seek_forward(2), 4);
        assert_eq!(cursor.seek_forward(usize::MAX), 10);
        assert!(cursor.is_exhausted());
        cursor.reset();
        assert_eq!(cursor.advance_by(3), 3);
        assert_eq!(cursor.position(), 3);
        assert_eq!(cursor.remaining(), 7);
        assert_eq!(cursor.advance_by(usize::MAX), 7);
        assert_eq!(cursor.advance_by(1), 0);
    }

    #[test]
    fn empty_cursor_is_immediately_and_stably_exhausted() {
        let mut cursor = ReplayCursor::new(0);
        assert!(cursor.is_empty());
        assert!(cursor.is_exhausted());
        assert_eq!(cursor.peek_index(), None);
        assert_eq!(cursor.advance(), None);
        assert_eq!(cursor.seek_forward(5), 0);
        assert!(check_cursor_invariants(0).is_clean());
        assert!(check_cursor_invariants(1).is_clean());
        assert!(check_cursor_invariants(257).is_clean());
    }

    #[test]
    fn generated_candles_are_valid_spaced_and_deterministic() {
        let candles = generate_candles(42, 96, 1_700_000_000_000, FIFTEEN_MINUTES_MS);
        assert_eq!(candles.len(), 96);
        assert!(check_candle_series(&candles, FIFTEEN_MINUTES_MS).is_clean());
        let again = generate_candles(42, 96, 1_700_000_000_000, FIFTEEN_MINUTES_MS);
        for (first, second) in candles.iter().zip(again.iter()) {
            assert_eq!(first.open_time_ms, second.open_time_ms);
            assert!(approx_eq(first.close, second.close));
        }
        let other = generate_candles(43, 96, 1_700_000_000_000, FIFTEEN_MINUTES_MS);
        let differs = candles
            .iter()
            .zip(other.iter())
            .any(|(first, second)| !approx_eq(first.close, second.close));
        assert!(differs);
        assert!(generate_candles(42, 0, 0, FIFTEEN_MINUTES_MS).is_empty());
    }

    #[test]
    fn fills_execute_at_next_bar_open_never_same_bar() {
        let candles = generate_candles(7, 20, 0, FIFTEEN_MINUTES_MS);
        let signals = vec![
            Signal {
                bar_index: 0,
                side: Side::Buy,
            },
            Signal {
                bar_index: 9,
                side: Side::Sell,
            },
            Signal {
                bar_index: 19,
                side: Side::Buy,
            },
        ];
        let fills = simulate_fills(&candles, &signals);
        // The final-bar signal has no next bar and must not fill.
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].fill_bar, 1);
        assert!(approx_eq(fills[0].price, candles[1].open));
        assert_eq!(fills[0].fill_time_ms, candles[1].open_time_ms);
        assert_eq!(fills[1].fill_bar, 10);
        assert!(check_fill_timing(&candles, &signals, &fills).is_clean());
    }

    #[test]
    fn fill_timing_checker_catches_same_bar_and_late_fills() {
        let candles = generate_candles(11, 10, 0, FIFTEEN_MINUTES_MS);
        let signals = vec![Signal {
            bar_index: 3,
            side: Side::Buy,
        }];
        let same_bar = vec![Fill {
            signal_bar: 3,
            fill_bar: 3,
            side: Side::Buy,
            price: candles[3].close,
            fill_time_ms: candles[3].open_time_ms,
        }];
        assert!(!check_fill_timing(&candles, &signals, &same_bar).is_clean());
        let late = vec![Fill {
            signal_bar: 3,
            fill_bar: 6,
            side: Side::Buy,
            price: candles[6].open,
            fill_time_ms: candles[6].open_time_ms,
        }];
        assert!(!check_fill_timing(&candles, &signals, &late).is_clean());
        let wrong_price = vec![Fill {
            signal_bar: 3,
            fill_bar: 4,
            side: Side::Buy,
            price: candles[4].open + 10.0,
            fill_time_ms: candles[4].open_time_ms,
        }];
        assert!(!check_fill_timing(&candles, &signals, &wrong_price).is_clean());
    }

    #[test]
    fn no_lookahead_prefix_property_holds_across_seeds() {
        for seed in 0..40_u64 {
            let candles = generate_candles(seed, 48, 0, FIFTEEN_MINUTES_MS);
            let signals = generate_signals(seed.wrapping_mul(31), 48, 300);
            let report = check_no_lookahead(&candles, &signals);
            assert!(report.is_clean(), "seed {seed}: {:?}", report.violations);
            let fills = simulate_fills(&candles, &signals);
            assert!(check_fill_timing(&candles, &signals, &fills).is_clean());
        }
    }

    #[test]
    fn property_suite_is_clean_and_counts_cases() {
        let suite = run_property_suite(0xC0FFEE, 120);
        assert_eq!(suite.cases_run, 120);
        assert!(suite.checks_run > 120);
        assert!(suite.is_clean(), "violations: {:?}", suite.violations);
        let empty = run_property_suite(1, 0);
        assert_eq!(empty.cases_run, 0);
        assert!(empty.is_clean());
    }

    #[test]
    fn malformed_inputs_never_panic() {
        let mut rng = Lcg::new(0);
        assert_eq!(rng.next_below(0), 0);
        assert!(rng.next_bool_permille(u32::MAX));
        let unit = rng.next_unit();
        assert!((0.0..1.0).contains(&unit));

        // Zero or negative intervals clamp instead of dividing or panicking.
        let candles = generate_candles(3, 4, i64::MAX - 10, 0);
        assert_eq!(candles.len(), 4);
        assert!(candles.iter().all(|candle| candle.is_valid()));

        // Out-of-range and overflowing signal indices simply never fill.
        let signals = vec![
            Signal {
                bar_index: usize::MAX,
                side: Side::Buy,
            },
            Signal {
                bar_index: 999,
                side: Side::Sell,
            },
        ];
        assert!(simulate_fills(&candles, &signals).is_empty());
        assert!(simulate_fills(&[], &signals).is_empty());
        assert!(generate_signals(5, 0, 1000).is_empty());
        assert_eq!(generate_signals(5, 8, u32::MAX).len(), 8);
    }
}
