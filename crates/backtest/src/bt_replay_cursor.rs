//! Deterministic replay cursor over a fixed sequence of candles.
//!
//! A backtest must see candles in exactly one order, exactly once per pass,
//! with no look-ahead: at any moment the strategy may inspect the candles
//! already consumed (its history) and the single next candle it is about to
//! process, but the cursor never reorders, repeats, or skips data on its own.
//! [`ReplayCursor`] provides that contract with four core operations:
//!
//! * `next` (via [`Iterator`], or [`ReplayCursor::advance`]) yields the next
//!   candle and moves the cursor forward by one;
//! * [`ReplayCursor::peek`] inspects the next candle without moving;
//! * [`ReplayCursor::index`] reports how many candles have been consumed,
//!   which is also the position of the next candle;
//! * [`ReplayCursor::reset`] rewinds to the start so the same sequence can
//!   be replayed identically, for example for a second strategy pass.
//!
//! The module is pure logic: no I/O, no network, no clock, and no randomness,
//! so replaying the same candles always produces the same sequence. Empty
//! input is valid; every operation on an exhausted cursor is a safe no-op
//! that returns `None` or zero rather than panicking.

/// A single OHLCV candle, the unit the cursor replays.
///
/// Prices and volume are plain `f64` values as delivered by a market-data
/// source. The cursor itself never inspects them; [`Candle::is_well_formed`]
/// is offered so callers can reject malformed input before replaying it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price during the candle.
    pub high: f64,
    /// Lowest traded price during the candle.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume during the candle.
    pub volume: f64,
}

impl Candle {
    /// Creates a candle from its raw fields. No validation is performed;
    /// use [`Candle::is_well_formed`] to check the values.
    pub fn new(open_time_ms: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
        }
    }

    /// Returns `true` when every field is finite, volume is non-negative,
    /// and the high/low bracket both the open and the close.
    pub fn is_well_formed(&self) -> bool {
        let finite = self.open.is_finite()
            && self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
            && self.volume.is_finite();
        finite
            && self.volume >= 0.0
            && self.high >= self.low
            && self.high >= self.open.max(self.close)
            && self.low <= self.open.min(self.close)
    }

    /// Returns the high-low range of the candle, saturating at zero for a
    /// malformed candle whose high is below its low.
    pub fn range(&self) -> f64 {
        (self.high - self.low).max(0.0)
    }

    /// Returns `true` when the candle closed above its open.
    pub fn is_bullish(&self) -> bool {
        self.close > self.open
    }

    /// Returns `true` when the candle closed below its open.
    pub fn is_bearish(&self) -> bool {
        self.close < self.open
    }
}

/// A forward-only, deterministic cursor over an owned sequence of candles.
///
/// The cursor owns its candles so a replay cannot be disturbed by the
/// caller mutating the source data mid-pass. `index` always points at the
/// next candle to be yielded: it starts at zero, increases by one per
/// consumed candle, and equals [`ReplayCursor::len`] once exhausted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayCursor {
    candles: Vec<Candle>,
    index: usize,
}

impl ReplayCursor {
    /// Creates a cursor positioned before the first candle.
    pub fn new(candles: Vec<Candle>) -> Self {
        Self { candles, index: 0 }
    }

    /// Creates a cursor by copying candles from a slice.
    pub fn from_slice(candles: &[Candle]) -> Self {
        Self::new(candles.to_vec())
    }

    /// Creates an empty cursor, which is exhausted from the start.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Returns the total number of candles in the replay.
    pub fn len(&self) -> usize {
        self.candles.len()
    }

    /// Returns `true` when the replay contains no candles at all.
    pub fn is_empty(&self) -> bool {
        self.candles.is_empty()
    }

    /// Returns the index of the next candle to be yielded, which is also
    /// the number of candles consumed so far. Equals [`ReplayCursor::len`]
    /// when the cursor is exhausted.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Returns the index of the most recently consumed candle, or `None`
    /// before the first candle has been consumed.
    pub fn last_index(&self) -> Option<usize> {
        self.index.checked_sub(1)
    }

    /// Returns how many candles remain to be yielded, including the next.
    pub fn remaining(&self) -> usize {
        self.candles.len().saturating_sub(self.index)
    }

    /// Returns `true` when at least one candle remains to be yielded.
    pub fn has_next(&self) -> bool {
        self.index < self.candles.len()
    }

    /// Returns `true` when every candle has been consumed.
    pub fn is_exhausted(&self) -> bool {
        !self.has_next()
    }

    /// Returns replay progress as a fraction in `0.0..=1.0`. An empty
    /// replay reports `1.0`, since there is nothing left to consume.
    pub fn progress(&self) -> f64 {
        if self.candles.is_empty() {
            return 1.0;
        }
        self.index as f64 / self.candles.len() as f64
    }

    /// Returns the next candle without advancing the cursor, or `None`
    /// when exhausted. Repeated peeks return the same candle.
    pub fn peek(&self) -> Option<&Candle> {
        self.candles.get(self.index)
    }

    /// Returns the candle `offset` positions ahead of the next candle
    /// without advancing: `peek_ahead(0)` is [`ReplayCursor::peek`].
    /// Returns `None` past the end; huge offsets cannot overflow.
    pub fn peek_ahead(&self, offset: usize) -> Option<&Candle> {
        self.index
            .checked_add(offset)
            .and_then(|position| self.candles.get(position))
    }

    /// Returns the most recently consumed candle, or `None` before the
    /// first candle has been consumed.
    pub fn previous(&self) -> Option<&Candle> {
        self.last_index()
            .and_then(|position| self.candles.get(position))
    }

    /// Yields the next candle and advances by one, or returns `None` when
    /// exhausted. This is the inherent-method form of [`Iterator::next`];
    /// both drive the same cursor.
    pub fn advance(&mut self) -> Option<Candle> {
        let candle = self.candles.get(self.index).copied()?;
        self.index = self.index.saturating_add(1);
        Some(candle)
    }

    /// Advances past up to `count` candles without yielding them and
    /// returns how many were actually skipped. Skipping past the end
    /// simply exhausts the cursor.
    pub fn skip_bars(&mut self, count: usize) -> usize {
        let skipped = count.min(self.remaining());
        self.index = self.index.saturating_add(skipped);
        skipped
    }

    /// Moves the cursor back by up to `count` candles and returns how many
    /// positions it actually moved. Rewound candles will be yielded again,
    /// in their original order.
    pub fn rewind(&mut self, count: usize) -> usize {
        let moved = count.min(self.index);
        self.index -= moved;
        moved
    }

    /// Rewinds the cursor to before the first candle so the identical
    /// sequence can be replayed again. The candles are kept.
    pub fn reset(&mut self) {
        self.index = 0;
    }

    /// Moves the cursor so the next candle yielded is at `index`. Valid
    /// targets are `0..=len`; seeking to `len` exhausts the cursor.
    /// Returns `false` and leaves the cursor unchanged for larger targets.
    pub fn seek(&mut self, index: usize) -> bool {
        if index > self.candles.len() {
            return false;
        }
        self.index = index;
        true
    }

    /// Like [`ReplayCursor::seek`], but clamps an out-of-range target to
    /// the end instead of failing. Returns the resulting index.
    pub fn seek_clamped(&mut self, index: usize) -> usize {
        self.index = index.min(self.candles.len());
        self.index
    }

    /// Returns every candle in the replay, consumed or not.
    pub fn candles(&self) -> &[Candle] {
        &self.candles
    }

    /// Returns the candles consumed so far, in replay order. This is the
    /// history a strategy may legitimately look at: it never includes the
    /// next candle or anything after it.
    pub fn consumed(&self) -> &[Candle] {
        &self.candles[..self.index.min(self.candles.len())]
    }

    /// Returns the candles not yet consumed, starting with the next one.
    pub fn remaining_candles(&self) -> &[Candle] {
        &self.candles[self.index.min(self.candles.len())..]
    }

    /// Returns up to the last `count` consumed candles, oldest first, for
    /// indicator windows such as a moving average. Fewer are returned when
    /// not enough history has been consumed yet.
    pub fn history(&self, count: usize) -> &[Candle] {
        let consumed = self.consumed();
        let start = consumed.len().saturating_sub(count);
        &consumed[start..]
    }

    /// Consumes the cursor and returns the owned candles.
    pub fn into_candles(self) -> Vec<Candle> {
        self.candles
    }
}

impl Iterator for ReplayCursor {
    type Item = Candle;

    fn next(&mut self) -> Option<Self::Item> {
        self.advance()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.remaining();
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for ReplayCursor {
    fn len(&self) -> usize {
        self.remaining()
    }
}

/// Once exhausted the cursor stays exhausted until explicitly reset or
/// rewound, so it is safe to poll `next` repeatedly.
impl std::iter::FusedIterator for ReplayCursor {}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(open_time_ms: i64, close: f64) -> Candle {
        Candle::new(open_time_ms, close, close + 1.0, close - 1.0, close, 10.0)
    }

    fn sample() -> ReplayCursor {
        ReplayCursor::new(vec![
            candle(0, 100.0),
            candle(900_000, 101.0),
            candle(1_800_000, 99.0),
            candle(2_700_000, 102.0),
        ])
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn next_yields_candles_in_order_and_tracks_index() {
        let mut cursor = sample();
        assert_eq!(cursor.len(), 4);
        assert!(!cursor.is_empty());
        assert_eq!(cursor.index(), 0);
        assert_eq!(cursor.last_index(), None);
        assert_eq!(cursor.previous(), None);

        let first = cursor.next().expect("first candle");
        assert_eq!(first.open_time_ms, 0);
        assert_close(first.close, 100.0);
        assert_eq!(cursor.index(), 1);
        assert_eq!(cursor.last_index(), Some(0));
        assert_eq!(cursor.remaining(), 3);
        assert!(cursor.has_next());
        assert!(!cursor.is_exhausted());
        assert_close(cursor.progress(), 0.25);

        let rest: Vec<i64> = cursor.by_ref().map(|c| c.open_time_ms).collect();
        assert_eq!(rest, vec![900_000, 1_800_000, 2_700_000]);
        assert_eq!(cursor.index(), 4);
        assert_eq!(cursor.remaining(), 0);
        assert!(cursor.is_exhausted());
        assert_close(cursor.progress(), 1.0);
    }

    #[test]
    fn peek_inspects_without_advancing() {
        let mut cursor = sample();
        assert_eq!(cursor.peek().map(|c| c.open_time_ms), Some(0));
        assert_eq!(cursor.peek().map(|c| c.open_time_ms), Some(0));
        assert_eq!(cursor.index(), 0);

        assert_eq!(cursor.peek_ahead(0).map(|c| c.open_time_ms), Some(0));
        assert_eq!(
            cursor.peek_ahead(2).map(|c| c.open_time_ms),
            Some(1_800_000)
        );
        assert_eq!(cursor.peek_ahead(4), None);
        assert_eq!(cursor.peek_ahead(usize::MAX), None);
        assert_eq!(cursor.index(), 0);

        cursor.advance();
        assert_eq!(cursor.peek().map(|c| c.open_time_ms), Some(900_000));
        assert_eq!(cursor.previous().map(|c| c.open_time_ms), Some(0));
    }

    #[test]
    fn reset_replays_the_identical_sequence() {
        let mut cursor = sample();
        let first_pass: Vec<i64> = cursor.by_ref().map(|c| c.open_time_ms).collect();
        assert!(cursor.is_exhausted());

        cursor.reset();
        assert_eq!(cursor.index(), 0);
        assert_eq!(cursor.remaining(), 4);
        assert_close(cursor.progress(), 0.0);

        let second_pass: Vec<i64> = cursor.by_ref().map(|c| c.open_time_ms).collect();
        assert_eq!(first_pass, second_pass);
        assert_eq!(first_pass, vec![0, 900_000, 1_800_000, 2_700_000]);
    }

    #[test]
    fn empty_cursor_is_safely_exhausted() {
        let mut cursor = ReplayCursor::empty();
        assert!(cursor.is_empty());
        assert_eq!(cursor.len(), 0);
        assert_eq!(cursor.index(), 0);
        assert_eq!(cursor.peek(), None);
        assert_eq!(cursor.next(), None);
        assert_eq!(cursor.next(), None);
        assert_eq!(cursor.skip_bars(10), 0);
        assert_eq!(cursor.rewind(10), 0);
        assert!(cursor.seek(0));
        assert!(!cursor.seek(1));
        assert_close(cursor.progress(), 1.0);
        assert!(cursor.consumed().is_empty());
        assert!(cursor.remaining_candles().is_empty());
        assert!(cursor.history(5).is_empty());

        let default_cursor = ReplayCursor::default();
        assert!(default_cursor.is_exhausted());
    }

    #[test]
    fn exhausted_cursor_stays_exhausted_until_reset() {
        let mut cursor = ReplayCursor::from_slice(&[candle(0, 100.0)]);
        assert_eq!(cursor.next().map(|c| c.open_time_ms), Some(0));
        for _ in 0..3 {
            assert_eq!(cursor.next(), None);
            assert_eq!(cursor.peek(), None);
            assert_eq!(cursor.index(), 1);
        }
        cursor.reset();
        assert_eq!(cursor.next().map(|c| c.open_time_ms), Some(0));
    }

    #[test]
    fn skip_rewind_and_seek_are_bounded() {
        let mut cursor = sample();
        assert_eq!(cursor.skip_bars(2), 2);
        assert_eq!(cursor.index(), 2);
        assert_eq!(cursor.peek().map(|c| c.open_time_ms), Some(1_800_000));

        assert_eq!(cursor.rewind(1), 1);
        assert_eq!(cursor.next().map(|c| c.open_time_ms), Some(900_000));

        assert_eq!(cursor.skip_bars(usize::MAX), 2);
        assert!(cursor.is_exhausted());
        assert_eq!(cursor.rewind(usize::MAX), 4);
        assert_eq!(cursor.index(), 0);

        assert!(cursor.seek(4));
        assert!(cursor.is_exhausted());
        assert!(!cursor.seek(5));
        assert_eq!(cursor.index(), 4);
        assert_eq!(cursor.seek_clamped(99), 4);
        assert_eq!(cursor.seek_clamped(1), 1);
        assert_eq!(cursor.peek().map(|c| c.open_time_ms), Some(900_000));
    }

    #[test]
    fn consumed_remaining_and_history_never_look_ahead() {
        let mut cursor = sample();
        cursor.advance();
        cursor.advance();
        cursor.advance();

        let consumed: Vec<i64> = cursor.consumed().iter().map(|c| c.open_time_ms).collect();
        assert_eq!(consumed, vec![0, 900_000, 1_800_000]);
        let remaining: Vec<i64> = cursor
            .remaining_candles()
            .iter()
            .map(|c| c.open_time_ms)
            .collect();
        assert_eq!(remaining, vec![2_700_000]);
        assert_eq!(cursor.candles().len(), 4);

        let history: Vec<i64> = cursor.history(2).iter().map(|c| c.open_time_ms).collect();
        assert_eq!(history, vec![900_000, 1_800_000]);
        assert_eq!(cursor.history(99).len(), 3);
        assert!(cursor.history(0).is_empty());
    }

    #[test]
    fn iterator_reports_exact_remaining_length() {
        let mut cursor = sample();
        assert_eq!(ExactSizeIterator::len(&cursor), 4);
        assert_eq!(cursor.size_hint(), (4, Some(4)));
        cursor.advance();
        assert_eq!(ExactSizeIterator::len(&cursor), 3);
        assert_eq!(cursor.size_hint(), (3, Some(3)));
    }

    #[test]
    fn candle_validation_and_shape_helpers() {
        let good = Candle::new(0, 100.0, 105.0, 99.0, 104.0, 12.5);
        assert!(good.is_well_formed());
        assert!(good.is_bullish());
        assert!(!good.is_bearish());
        assert_close(good.range(), 6.0);

        let bearish = Candle::new(0, 104.0, 105.0, 99.0, 100.0, 1.0);
        assert!(bearish.is_well_formed());
        assert!(bearish.is_bearish());

        assert!(!Candle::new(0, 100.0, 99.0, 101.0, 100.0, 1.0).is_well_formed());
        assert!(!Candle::new(0, 100.0, 101.0, 99.0, 102.0, 1.0).is_well_formed());
        assert!(!Candle::new(0, 100.0, 101.0, 99.0, 100.0, -1.0).is_well_formed());
        assert!(!Candle::new(0, f64::NAN, 101.0, 99.0, 100.0, 1.0).is_well_formed());
        assert!(!Candle::new(0, 100.0, f64::INFINITY, 99.0, 100.0, 1.0).is_well_formed());
        assert_close(Candle::new(0, 100.0, 99.0, 101.0, 100.0, 1.0).range(), 0.0);
    }

    #[test]
    fn into_candles_returns_the_owned_sequence() {
        let mut cursor = sample();
        cursor.advance();
        let candles = cursor.into_candles();
        assert_eq!(candles.len(), 4);
        assert_eq!(candles[0].open_time_ms, 0);
        assert_eq!(candles[3].open_time_ms, 2_700_000);
    }
}
