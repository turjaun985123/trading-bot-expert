//! Tick types and tick-to-candle aggregation.
//!
//! A [`Tick`] is a single observed trade (or trade-like print): when it
//! happened, at what price, and how much changed hands. A [`Candle`] is the
//! OHLCV summary of every tick that fell inside one fixed time bucket.
//!
//! This module is deliberately market-agnostic: it knows nothing about any
//! exchange, symbol, or transport. Callers feed ticks in, in arrival order,
//! and receive completed candles out. Two entry points are provided:
//!
//! * [`TickAggregator`] for streaming use — push ticks one at a time and get
//!   a completed candle back whenever a tick opens a later bucket.
//! * [`aggregate_ticks`] for batch use — sort a slice of ticks by timestamp
//!   and fold it into candles in one call.
//!
//! Aggregation rules, stated once so every caller agrees on them:
//!
//! * Buckets are aligned to the Unix epoch: a tick at `timestamp_ms` belongs
//!   to the bucket starting at `floor(timestamp_ms / interval_ms) *
//!   interval_ms` (see [`bucket_start_ms`]).
//! * Empty buckets produce no candle. A gap in the feed is a gap in the
//!   candle series, never a fabricated flat candle.
//! * Within a bucket, open is the first tick to arrive and close is the
//!   last; high and low are the extremes; volume sums quantities.
//! * Invalid ticks (non-finite or non-positive price, negative quantity or
//!   timestamp) and ticks belonging to an already-closed bucket are dropped
//!   and counted, never panicked on.

/// Default candle interval: one minute, in milliseconds.
pub const DEFAULT_INTERVAL_MS: i64 = 60_000;

/// Tolerance used when classifying a candle as bullish, bearish, or doji.
pub const PRICE_EPSILON: f64 = 1e-12;

/// Which side of the book initiated a tick, when the feed reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TickSide {
    /// The feed did not say, or the print was not side-attributed.
    #[default]
    Unknown,
    /// A buyer lifted the offer.
    Buy,
    /// A seller hit the bid.
    Sell,
}

impl TickSide {
    /// Sign convention for order-flow sums: buy `+1.0`, sell `-1.0`,
    /// unknown `0.0` (contributes to volume but not to signed flow).
    pub fn sign(self) -> f64 {
        match self {
            TickSide::Unknown => 0.0,
            TickSide::Buy => 1.0,
            TickSide::Sell => -1.0,
        }
    }

    /// True when this tick was buyer-initiated.
    pub fn is_buy(self) -> bool {
        matches!(self, TickSide::Buy)
    }

    /// True when this tick was seller-initiated.
    pub fn is_sell(self) -> bool {
        matches!(self, TickSide::Sell)
    }
}

/// A single trade print.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    /// Event time in milliseconds since the Unix epoch.
    pub timestamp_ms: i64,
    /// Trade price in quote currency per unit of base asset.
    pub price: f64,
    /// Traded quantity in base asset units. Zero is allowed (a price-only
    /// print); negative is not.
    pub quantity: f64,
    /// Initiating side, if known.
    pub side: TickSide,
}

impl Tick {
    /// Create a tick with unknown side.
    pub fn new(timestamp_ms: i64, price: f64, quantity: f64) -> Self {
        Self {
            timestamp_ms,
            price,
            quantity,
            side: TickSide::Unknown,
        }
    }

    /// Create a tick with a known initiating side.
    pub fn with_side(timestamp_ms: i64, price: f64, quantity: f64, side: TickSide) -> Self {
        Self {
            timestamp_ms,
            price,
            quantity,
            side,
        }
    }

    /// A tick is usable when its timestamp is non-negative, its price is
    /// finite and positive, and its quantity is finite and non-negative.
    pub fn is_valid(&self) -> bool {
        self.timestamp_ms >= 0
            && self.price.is_finite()
            && self.price > 0.0
            && self.quantity.is_finite()
            && self.quantity >= 0.0
    }

    /// Quote-currency value of the trade (`price * quantity`), or `None`
    /// when the tick is invalid or the product is not finite.
    pub fn notional(&self) -> Option<f64> {
        if !self.is_valid() {
            return None;
        }
        let value = self.price * self.quantity;
        if value.is_finite() {
            Some(value)
        } else {
            None
        }
    }

    /// Quantity signed by initiating side, for order-flow imbalance sums.
    /// Unknown-side ticks contribute `0.0`.
    pub fn signed_quantity(&self) -> f64 {
        self.quantity * self.side.sign()
    }

    /// Start of the candle bucket this tick belongs to for `interval_ms`,
    /// or `None` for a non-positive interval or on arithmetic overflow.
    pub fn bucket_start(&self, interval_ms: i64) -> Option<i64> {
        bucket_start_ms(self.timestamp_ms, interval_ms)
    }
}

/// Start of the epoch-aligned bucket containing `timestamp_ms`.
///
/// Uses Euclidean division, so negative timestamps floor toward negative
/// infinity rather than truncating toward zero: `-1` with a 1000 ms interval
/// lands in the bucket starting at `-1000`. Returns `None` when
/// `interval_ms` is not positive or the bucket start would overflow `i64`.
pub fn bucket_start_ms(timestamp_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    timestamp_ms
        .div_euclid(interval_ms)
        .checked_mul(interval_ms)
}

/// OHLCV summary of all ticks inside one time bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Bucket start in milliseconds since the Unix epoch.
    pub start_ms: i64,
    /// Bucket width in milliseconds.
    pub interval_ms: i64,
    /// Price of the first tick to arrive in the bucket.
    pub open: f64,
    /// Highest tick price in the bucket.
    pub high: f64,
    /// Lowest tick price in the bucket.
    pub low: f64,
    /// Price of the last tick to arrive in the bucket.
    pub close: f64,
    /// Sum of tick quantities (base asset units).
    pub volume: f64,
    /// Sum of tick notionals (quote currency units).
    pub quote_volume: f64,
    /// Volume from buyer-initiated ticks.
    pub buy_volume: f64,
    /// Volume from seller-initiated ticks.
    pub sell_volume: f64,
    /// Number of ticks folded into this candle.
    pub tick_count: u64,
    /// Earliest tick timestamp seen in the bucket.
    pub first_timestamp_ms: i64,
    /// Latest tick timestamp seen in the bucket.
    pub last_timestamp_ms: i64,
}

impl Candle {
    /// Exclusive bucket end (`start_ms + interval_ms`), or `None` on
    /// overflow.
    pub fn end_ms(&self) -> Option<i64> {
        self.start_ms.checked_add(self.interval_ms)
    }

    /// `(high + low + close) / 3`.
    pub fn typical_price(&self) -> f64 {
        (self.high + self.low + self.close) / 3.0
    }

    /// Full high-to-low span.
    pub fn range(&self) -> f64 {
        self.high - self.low
    }

    /// Absolute open-to-close span.
    pub fn body(&self) -> f64 {
        (self.close - self.open).abs()
    }

    /// Close above open by more than [`PRICE_EPSILON`].
    pub fn is_bullish(&self) -> bool {
        self.close > self.open + PRICE_EPSILON
    }

    /// Close below open by more than [`PRICE_EPSILON`].
    pub fn is_bearish(&self) -> bool {
        self.close < self.open - PRICE_EPSILON
    }

    /// Open and close within [`PRICE_EPSILON`] of each other.
    pub fn is_doji(&self) -> bool {
        (self.close - self.open).abs() <= PRICE_EPSILON
    }

    /// Signed close-minus-open move.
    pub fn change(&self) -> f64 {
        self.close - self.open
    }

    /// Percentage move from open to close, or `None` when open is not a
    /// usable divisor or the result is not finite.
    pub fn change_pct(&self) -> Option<f64> {
        if !self.open.is_finite() || self.open.abs() <= PRICE_EPSILON {
            return None;
        }
        let pct = (self.close - self.open) / self.open * 100.0;
        if pct.is_finite() {
            Some(pct)
        } else {
            None
        }
    }

    /// Volume-weighted average price (`quote_volume / volume`), or `None`
    /// when the bucket traded no quantity.
    pub fn vwap(&self) -> Option<f64> {
        if !self.volume.is_finite() || self.volume <= 0.0 {
            return None;
        }
        let value = self.quote_volume / self.volume;
        if value.is_finite() {
            Some(value)
        } else {
            None
        }
    }

    /// Share of side-attributed volume that was buyer-initiated, in
    /// `0.0..=1.0`, or `None` when no tick carried a side.
    pub fn buy_ratio(&self) -> Option<f64> {
        let attributed = self.buy_volume + self.sell_volume;
        if !attributed.is_finite() || attributed <= 0.0 {
            return None;
        }
        let ratio = self.buy_volume / attributed;
        if ratio.is_finite() {
            Some(ratio)
        } else {
            None
        }
    }

    /// Structural sanity: positive interval, finite positive prices,
    /// high/low bracketing open/close, non-negative finite volumes, at
    /// least one tick, and ordered first/last timestamps.
    pub fn is_valid(&self) -> bool {
        let prices_ok = [self.open, self.high, self.low, self.close]
            .iter()
            .all(|price| price.is_finite() && *price > 0.0);
        let volumes_ok = [
            self.volume,
            self.quote_volume,
            self.buy_volume,
            self.sell_volume,
        ]
        .iter()
        .all(|volume| volume.is_finite() && *volume >= 0.0);
        prices_ok
            && volumes_ok
            && self.interval_ms > 0
            && self.tick_count > 0
            && self.high + PRICE_EPSILON >= self.open.max(self.close)
            && self.low <= self.open.min(self.close) + PRICE_EPSILON
            && self.high + PRICE_EPSILON >= self.low
            && self.first_timestamp_ms <= self.last_timestamp_ms
    }
}

/// Accumulates ticks for one bucket into a [`Candle`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleBuilder {
    /// The candle under construction.
    pub candle: Candle,
}

impl CandleBuilder {
    /// Start a bucket from its first tick. Returns `None` when the tick is
    /// invalid, the interval is not positive, or the tick's notional is not
    /// finite.
    pub fn new(first: Tick, interval_ms: i64) -> Option<Self> {
        if !first.is_valid() {
            return None;
        }
        let start_ms = first.bucket_start(interval_ms)?;
        let quote_volume = first.notional()?;
        let (buy_volume, sell_volume) = match first.side {
            TickSide::Buy => (first.quantity, 0.0),
            TickSide::Sell => (0.0, first.quantity),
            TickSide::Unknown => (0.0, 0.0),
        };
        Some(Self {
            candle: Candle {
                start_ms,
                interval_ms,
                open: first.price,
                high: first.price,
                low: first.price,
                close: first.price,
                volume: first.quantity,
                quote_volume,
                buy_volume,
                sell_volume,
                tick_count: 1,
                first_timestamp_ms: first.timestamp_ms,
                last_timestamp_ms: first.timestamp_ms,
            },
        })
    }

    /// Fold one more tick into the bucket. Returns `false` — leaving the
    /// candle untouched — when the tick is invalid, belongs to a different
    /// bucket, or would overflow a volume sum or the tick count.
    pub fn add_tick(&mut self, tick: Tick) -> bool {
        if !tick.is_valid() {
            return false;
        }
        match tick.bucket_start(self.candle.interval_ms) {
            Some(start) if start == self.candle.start_ms => {}
            _ => return false,
        }
        let notional = match tick.notional() {
            Some(value) => value,
            None => return false,
        };
        let volume = self.candle.volume + tick.quantity;
        let quote_volume = self.candle.quote_volume + notional;
        let buy_volume = if tick.side.is_buy() {
            self.candle.buy_volume + tick.quantity
        } else {
            self.candle.buy_volume
        };
        let sell_volume = if tick.side.is_sell() {
            self.candle.sell_volume + tick.quantity
        } else {
            self.candle.sell_volume
        };
        let tick_count = match self.candle.tick_count.checked_add(1) {
            Some(count) => count,
            None => return false,
        };
        if !volume.is_finite()
            || !quote_volume.is_finite()
            || !buy_volume.is_finite()
            || !sell_volume.is_finite()
        {
            return false;
        }
        self.candle.high = self.candle.high.max(tick.price);
        self.candle.low = self.candle.low.min(tick.price);
        self.candle.close = tick.price;
        self.candle.volume = volume;
        self.candle.quote_volume = quote_volume;
        self.candle.buy_volume = buy_volume;
        self.candle.sell_volume = sell_volume;
        self.candle.tick_count = tick_count;
        self.candle.first_timestamp_ms = self.candle.first_timestamp_ms.min(tick.timestamp_ms);
        self.candle.last_timestamp_ms = self.candle.last_timestamp_ms.max(tick.timestamp_ms);
        true
    }

    /// Snapshot of the candle as it currently stands.
    pub fn as_candle(&self) -> Candle {
        self.candle
    }

    /// Consume the builder and return the finished candle.
    pub fn finish(self) -> Candle {
        self.candle
    }
}

/// Streaming tick-to-candle aggregator.
///
/// Push ticks in arrival order. [`TickAggregator::push`] returns the
/// completed candle when a tick opens a later bucket, and `None` otherwise.
/// Call [`TickAggregator::finish`] at end of stream to flush the bucket
/// still under construction.
#[derive(Debug, Clone, PartialEq)]
pub struct TickAggregator {
    /// Bucket width in milliseconds.
    pub interval_ms: i64,
    /// Bucket currently under construction, if any tick has been accepted
    /// since the last flush.
    pub current: Option<CandleBuilder>,
    /// Ticks folded into candles so far.
    pub accepted: u64,
    /// Ticks dropped for failing [`Tick::is_valid`] or overflowing.
    pub dropped_invalid: u64,
    /// Ticks dropped because their bucket had already closed.
    pub dropped_out_of_order: u64,
}

impl Default for TickAggregator {
    fn default() -> Self {
        Self {
            interval_ms: DEFAULT_INTERVAL_MS,
            current: None,
            accepted: 0,
            dropped_invalid: 0,
            dropped_out_of_order: 0,
        }
    }
}

impl TickAggregator {
    /// Create an aggregator for `interval_ms` buckets, or `None` when the
    /// interval is not positive.
    pub fn new(interval_ms: i64) -> Option<Self> {
        if interval_ms <= 0 {
            return None;
        }
        Some(Self {
            interval_ms,
            current: None,
            accepted: 0,
            dropped_invalid: 0,
            dropped_out_of_order: 0,
        })
    }

    /// True when no bucket is under construction.
    pub fn is_empty(&self) -> bool {
        self.current.is_none()
    }

    /// Snapshot of the in-progress candle, if any.
    pub fn current_candle(&self) -> Option<Candle> {
        self.current.map(|builder| builder.as_candle())
    }

    /// Feed one tick. Returns the candle that this tick closed, if any.
    ///
    /// A tick in the current bucket updates it in place. A tick in a later
    /// bucket closes the current candle (returned to the caller) and opens
    /// a new bucket at its own aligned start — intervening empty buckets
    /// emit nothing. A tick in an earlier bucket, or an invalid tick, is
    /// dropped and counted in `dropped_out_of_order` / `dropped_invalid`.
    pub fn push(&mut self, tick: Tick) -> Option<Candle> {
        if !tick.is_valid() {
            self.dropped_invalid = self.dropped_invalid.saturating_add(1);
            return None;
        }
        let bucket = match tick.bucket_start(self.interval_ms) {
            Some(start) => start,
            None => {
                self.dropped_invalid = self.dropped_invalid.saturating_add(1);
                return None;
            }
        };
        let current_start = self.current.map(|builder| builder.candle.start_ms);
        match current_start {
            None => {
                self.open_bucket(tick);
                None
            }
            Some(start) if bucket == start => {
                let added = match self.current.as_mut() {
                    Some(builder) => builder.add_tick(tick),
                    None => false,
                };
                if added {
                    self.accepted = self.accepted.saturating_add(1);
                } else {
                    self.dropped_invalid = self.dropped_invalid.saturating_add(1);
                }
                None
            }
            Some(start) if bucket > start => {
                let completed = self.current.take().map(|builder| builder.finish());
                self.open_bucket(tick);
                completed
            }
            Some(_) => {
                self.dropped_out_of_order = self.dropped_out_of_order.saturating_add(1);
                None
            }
        }
    }

    /// Flush and return the in-progress candle, if any. Counters are kept.
    pub fn finish(&mut self) -> Option<Candle> {
        self.current.take().map(|builder| builder.finish())
    }

    /// Drop the in-progress candle and zero all counters.
    pub fn reset(&mut self) {
        self.current = None;
        self.accepted = 0;
        self.dropped_invalid = 0;
        self.dropped_out_of_order = 0;
    }

    /// Open a fresh bucket from `tick`, accounting for it either way.
    /// Callers normally reach this through [`TickAggregator::push`].
    pub fn open_bucket(&mut self, tick: Tick) {
        match CandleBuilder::new(tick, self.interval_ms) {
            Some(builder) => {
                self.current = Some(builder);
                self.accepted = self.accepted.saturating_add(1);
            }
            None => {
                self.dropped_invalid = self.dropped_invalid.saturating_add(1);
            }
        }
    }
}

/// Aggregate a slice of ticks into candles, sorting a copy by timestamp
/// first (stable, so same-timestamp ticks keep their input order). Invalid
/// ticks are skipped. Returns an empty vector for empty input or a
/// non-positive interval.
pub fn aggregate_ticks(ticks: &[Tick], interval_ms: i64) -> Vec<Candle> {
    let mut sorted: Vec<Tick> = ticks.to_vec();
    sorted.sort_by_key(|tick| tick.timestamp_ms);
    aggregate_ticks_in_order(&sorted, interval_ms)
}

/// Aggregate ticks in the order given, without sorting. Ticks belonging to
/// an already-closed bucket are dropped, matching streaming behaviour.
/// Returns an empty vector for empty input or a non-positive interval.
pub fn aggregate_ticks_in_order(ticks: &[Tick], interval_ms: i64) -> Vec<Candle> {
    let mut aggregator = match TickAggregator::new(interval_ms) {
        Some(aggregator) => aggregator,
        None => return Vec::new(),
    };
    let mut candles = Vec::new();
    for tick in ticks {
        if let Some(candle) = aggregator.push(*tick) {
            candles.push(candle);
        }
    }
    if let Some(candle) = aggregator.finish() {
        candles.push(candle);
    }
    candles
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

    #[test]
    fn bucket_start_aligns_to_epoch() {
        assert_eq!(bucket_start_ms(0, 60_000), Some(0));
        assert_eq!(bucket_start_ms(59_999, 60_000), Some(0));
        assert_eq!(bucket_start_ms(60_000, 60_000), Some(60_000));
        assert_eq!(bucket_start_ms(125_000, 60_000), Some(120_000));
        // Euclidean flooring for negative timestamps.
        assert_eq!(bucket_start_ms(-1, 1_000), Some(-1_000));
        assert_eq!(bucket_start_ms(1_000, 0), None);
        assert_eq!(bucket_start_ms(1_000, -5), None);
    }

    #[test]
    fn aggregates_ohlcv_vwap_and_side_volume() {
        let ticks = [
            Tick::with_side(1_000, 100.0, 1.0, TickSide::Buy),
            Tick::with_side(2_000, 110.0, 2.0, TickSide::Sell),
            Tick::with_side(3_000, 90.0, 1.0, TickSide::Buy),
            Tick::with_side(4_000, 105.0, 2.0, TickSide::Unknown),
        ];
        let candles = aggregate_ticks(&ticks, 60_000);
        assert_eq!(candles.len(), 1);
        let candle = candles[0];
        assert_eq!(candle.start_ms, 0);
        assert_eq!(candle.end_ms(), Some(60_000));
        assert_close(candle.open, 100.0);
        assert_close(candle.high, 110.0);
        assert_close(candle.low, 90.0);
        assert_close(candle.close, 105.0);
        assert_close(candle.volume, 6.0);
        assert_close(candle.quote_volume, 620.0);
        assert_close(candle.buy_volume, 2.0);
        assert_close(candle.sell_volume, 2.0);
        assert_eq!(candle.tick_count, 4);
        assert_eq!(candle.first_timestamp_ms, 1_000);
        assert_eq!(candle.last_timestamp_ms, 4_000);
        assert!(candle.is_valid());
        assert!(candle.is_bullish());
        assert!(!candle.is_bearish());
        assert_close(candle.vwap().unwrap_or(0.0), 620.0 / 6.0);
        assert_close(candle.buy_ratio().unwrap_or(0.0), 0.5);
        assert_close(candle.change_pct().unwrap_or(0.0), 5.0);
        assert_close(candle.range(), 20.0);
        assert_close(candle.body(), 5.0);
    }

    #[test]
    fn streaming_emits_on_boundary_and_skips_gaps() {
        let mut aggregator = TickAggregator::new(1_000).expect("positive interval");
        assert!(aggregator.is_empty());
        assert_eq!(aggregator.push(Tick::new(100, 10.0, 1.0)), None);
        assert_eq!(aggregator.push(Tick::new(900, 12.0, 1.0)), None);
        // Tick three buckets later closes the first candle; the two empty
        // buckets in between emit nothing.
        let closed = aggregator
            .push(Tick::new(3_100, 20.0, 1.0))
            .expect("boundary tick closes prior candle");
        assert_eq!(closed.start_ms, 0);
        assert_close(closed.close, 12.0);
        let current = aggregator.current_candle().expect("new bucket open");
        assert_eq!(current.start_ms, 3_000);
        let last = aggregator.finish().expect("flush last candle");
        assert_eq!(last.start_ms, 3_000);
        assert_eq!(aggregator.finish(), None);
        assert_eq!(aggregator.accepted, 3);
    }

    #[test]
    fn invalid_and_out_of_order_ticks_are_dropped_and_counted() {
        let mut aggregator = TickAggregator::new(1_000).expect("positive interval");
        assert_eq!(aggregator.push(Tick::new(1_500, 10.0, 1.0)), None);
        // Earlier bucket than the open one.
        assert_eq!(aggregator.push(Tick::new(500, 99.0, 1.0)), None);
        // Invalid price, quantity, and timestamp.
        assert_eq!(aggregator.push(Tick::new(1_600, f64::NAN, 1.0)), None);
        assert_eq!(aggregator.push(Tick::new(1_700, 10.0, -1.0)), None);
        assert_eq!(aggregator.push(Tick::new(-1, 10.0, 1.0)), None);
        assert_eq!(aggregator.accepted, 1);
        assert_eq!(aggregator.dropped_out_of_order, 1);
        assert_eq!(aggregator.dropped_invalid, 3);
        let candle = aggregator.finish().expect("one good tick remains");
        assert_close(candle.open, 10.0);
        assert_eq!(candle.tick_count, 1);
    }

    #[test]
    fn batch_sorts_unsorted_input_but_in_order_drops_late_ticks() {
        let ticks = [
            Tick::new(2_500, 30.0, 1.0),
            Tick::new(500, 10.0, 1.0),
            Tick::new(1_500, 20.0, 1.0),
        ];
        let sorted = aggregate_ticks(&ticks, 1_000);
        assert_eq!(sorted.len(), 3);
        assert_eq!(sorted[0].start_ms, 0);
        assert_eq!(sorted[1].start_ms, 1_000);
        assert_eq!(sorted[2].start_ms, 2_000);

        let in_order = aggregate_ticks_in_order(&ticks, 1_000);
        assert_eq!(in_order.len(), 1);
        assert_eq!(in_order[0].start_ms, 2_000);
    }

    #[test]
    fn empty_input_and_bad_interval_are_safe() {
        assert!(aggregate_ticks(&[], 60_000).is_empty());
        assert!(aggregate_ticks_in_order(&[], 60_000).is_empty());
        assert!(aggregate_ticks(&[Tick::new(0, 1.0, 1.0)], 0).is_empty());
        assert!(TickAggregator::new(0).is_none());
        assert!(TickAggregator::new(-60_000).is_none());
        let mut aggregator = TickAggregator::default();
        assert_eq!(aggregator.interval_ms, DEFAULT_INTERVAL_MS);
        assert_eq!(aggregator.finish(), None);
    }

    #[test]
    fn zero_quantity_print_has_no_vwap_and_reads_as_doji() {
        let candles = aggregate_ticks(&[Tick::new(0, 42.0, 0.0)], 60_000);
        assert_eq!(candles.len(), 1);
        let candle = candles[0];
        assert_eq!(candle.vwap(), None);
        assert_eq!(candle.buy_ratio(), None);
        assert!(candle.is_doji());
        assert!(!candle.is_bullish());
        assert_close(candle.typical_price(), 42.0);
        assert_close(candle.change(), 0.0);
    }

    #[test]
    fn tick_helpers_and_builder_reject_foreign_bucket() {
        let tick = Tick::with_side(61_000, 50.0, 2.0, TickSide::Sell);
        assert!(tick.is_valid());
        assert_close(tick.notional().unwrap_or(0.0), 100.0);
        assert_close(tick.signed_quantity(), -2.0);
        assert_eq!(tick.bucket_start(60_000), Some(60_000));

        let mut builder = CandleBuilder::new(tick, 60_000).expect("valid first tick");
        assert!(!builder.add_tick(Tick::new(1_000, 51.0, 1.0)));
        assert!(builder.add_tick(Tick::new(62_000, 51.0, 1.0)));
        let candle = builder.finish();
        assert_eq!(candle.tick_count, 2);
        assert_close(candle.close, 51.0);
        assert!(CandleBuilder::new(Tick::new(0, -1.0, 1.0), 60_000).is_none());
    }
}
