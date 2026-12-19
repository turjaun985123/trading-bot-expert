//! Property-style tests for chart price scaling in Trading Bot Expert.
//!
//! The one property this module exists to pin down is simple and load
//! bearing for the GUI: **a chart scale built from a set of prices must
//! contain every one of those prices**. If it did not, candles would be
//! drawn outside the plot area (or silently clipped) and the BTCUSDT 15m
//! chart would misrepresent the data behind the MA crossover strategy.
//!
//! The module is pure logic with no network or file I/O. It provides:
//!
//! * [`ChartScale`], a finite `min < max` price axis with padding,
//!   containment checks, price-to-fraction mapping and its inverse, and
//!   evenly spaced axis ticks.
//! * [`Candle`], a minimal OHLC record whose extremes must also be
//!   contained, even if the candle itself is malformed.
//! * A deterministic [`SeededRng`] plus synthetic series generators
//!   ([`generate_prices`], [`generate_candles`]) covering random walks,
//!   flat lines, spikes, monotonic runs, and tiny/huge magnitudes. The
//!   series are synthetic and labelled as such; they are shaped like
//!   testnet prices but are not market data.
//! * Property checkers ([`check_scale_contains_all`],
//!   [`check_candles_contained`], [`run_property_sweep`]) that count
//!   violations instead of panicking, so a sweep over many seeds,
//!   lengths, series kinds, and paddings reports one clean verdict.
//!
//! Non-finite prices (`NaN`, infinities) are ignored when building a
//! scale: the property is that every *finite* input price is contained.
//! Empty or all-non-finite input yields no scale at all rather than a
//! fabricated axis.

/// Default padding applied on each side of the data range, as a
/// fraction of the data span.
pub const DEFAULT_PAD_FRACTION: f64 = 0.05;

/// Largest accepted padding fraction; larger requests are clamped.
pub const MAX_PAD_FRACTION: f64 = 0.5;

/// Smallest span a scale is ever given, so flat series still render.
pub const MIN_SPAN: f64 = 1e-9;

/// Tolerance used when checking containment and round-trips.
pub const EPSILON: f64 = 1e-9;

/// Longest synthetic series the generators will produce.
pub const MAX_SERIES_LEN: usize = 10_000;

/// Largest number of axis ticks [`ChartScale::ticks`] will produce.
pub const MAX_TICKS: usize = 1_000;

/// Sanitizes a requested padding fraction.
///
/// Non-finite requests fall back to [`DEFAULT_PAD_FRACTION`]; finite
/// requests are clamped into `0.0..=MAX_PAD_FRACTION`.
pub fn sanitize_pad_fraction(pad_fraction: f64) -> f64 {
    if pad_fraction.is_finite() {
        pad_fraction.clamp(0.0, MAX_PAD_FRACTION)
    } else {
        DEFAULT_PAD_FRACTION
    }
}

/// A minimal OHLC candle, as drawn on the price chart.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Candle {
    /// Opening price of the interval.
    pub open: f64,
    /// Highest price of the interval.
    pub high: f64,
    /// Lowest price of the interval.
    pub low: f64,
    /// Closing price of the interval.
    pub close: f64,
}

impl Candle {
    /// Creates a candle from raw OHLC values, stored as given.
    ///
    /// Malformed values are not repaired here; [`Candle::is_valid`]
    /// reports them and the scale builders still contain every finite
    /// extreme so nothing is drawn off-chart.
    pub fn new(open: f64, high: f64, low: f64, close: f64) -> Self {
        Self {
            open,
            high,
            low,
            close,
        }
    }

    /// Returns the four OHLC values in open, high, low, close order.
    pub fn values(self) -> [f64; 4] {
        [self.open, self.high, self.low, self.close]
    }

    /// Returns `true` when every value is finite and the high/low
    /// bracket the open and close.
    pub fn is_valid(self) -> bool {
        let all_finite = self.values().iter().all(|value| value.is_finite());
        if !all_finite {
            return false;
        }
        let body_low = self.open.min(self.close);
        let body_high = self.open.max(self.close);
        self.low <= body_low && self.high >= body_high
    }

    /// Returns the smallest finite OHLC value, if any value is finite.
    pub fn min_price(self) -> Option<f64> {
        finite_extreme(&self.values(), true)
    }

    /// Returns the largest finite OHLC value, if any value is finite.
    pub fn max_price(self) -> Option<f64> {
        finite_extreme(&self.values(), false)
    }
}

/// Returns the smallest (`want_min`) or largest finite value in `values`.
pub fn finite_extreme(values: &[f64], want_min: bool) -> Option<f64> {
    let mut best: Option<f64> = None;
    for value in values.iter().copied().filter(|value| value.is_finite()) {
        best = Some(match best {
            None => value,
            Some(current) => {
                if want_min {
                    current.min(value)
                } else {
                    current.max(value)
                }
            }
        });
    }
    best
}

/// A finite price axis with `min < max` that contains its source data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartScale {
    /// Lower bound of the axis (bottom of the plot).
    pub min: f64,
    /// Upper bound of the axis (top of the plot).
    pub max: f64,
}

impl Default for ChartScale {
    fn default() -> Self {
        Self { min: 0.0, max: 1.0 }
    }
}

impl ChartScale {
    /// Creates a scale from explicit bounds.
    ///
    /// Returns `None` unless both bounds are finite and `min < max`, so
    /// a constructed scale is always renderable.
    pub fn new(min: f64, max: f64) -> Option<Self> {
        if min.is_finite() && max.is_finite() && min < max {
            Some(Self { min, max })
        } else {
            None
        }
    }

    /// Builds a scale containing every finite price in `prices`, padded
    /// on each side by `pad_fraction` of the data span.
    ///
    /// Returns `None` when there is no finite price to contain. A flat
    /// series (all finite prices equal) is expanded symmetrically by at
    /// least a small amount so the axis still has a positive span, even
    /// when the requested padding is zero.
    pub fn from_prices(prices: &[f64], pad_fraction: f64) -> Option<Self> {
        let data_min = finite_extreme(prices, true)?;
        let data_max = finite_extreme(prices, false)?;
        Some(Self::from_range(data_min, data_max, pad_fraction))
    }

    /// Builds a scale with [`DEFAULT_PAD_FRACTION`] padding.
    pub fn from_prices_default(prices: &[f64]) -> Option<Self> {
        Self::from_prices(prices, DEFAULT_PAD_FRACTION)
    }

    /// Builds a scale containing every finite OHLC value of every
    /// candle in `candles`, padded like [`ChartScale::from_prices`].
    ///
    /// Malformed candles are not dropped: their finite extremes are
    /// contained too, so a bad candle is visible rather than clipped.
    pub fn from_candles(candles: &[Candle], pad_fraction: f64) -> Option<Self> {
        let mut data_min: Option<f64> = None;
        let mut data_max: Option<f64> = None;
        for candle in candles {
            if let Some(low) = candle.min_price() {
                data_min = Some(match data_min {
                    None => low,
                    Some(current) => current.min(low),
                });
            }
            if let Some(high) = candle.max_price() {
                data_max = Some(match data_max {
                    None => high,
                    Some(current) => current.max(high),
                });
            }
        }
        match (data_min, data_max) {
            (Some(low), Some(high)) => Some(Self::from_range(low, high, pad_fraction)),
            _ => None,
        }
    }

    /// Builds a padded scale around a known finite `low <= high` range.
    pub fn from_range(low: f64, high: f64, pad_fraction: f64) -> Self {
        let pad = sanitize_pad_fraction(pad_fraction);
        if !low.is_finite() || !high.is_finite() || low > high {
            return Self::default();
        }
        if low == high {
            return Self::flat(low, pad);
        }
        let span = high - low;
        let pad_amount = if span.is_finite() {
            span * pad
        } else {
            // Opposite-signed extremes overflow the span; the data
            // already fills the axis, so no padding is possible.
            0.0
        };
        let padded_min = low - pad_amount;
        let padded_max = high + pad_amount;
        let min = if padded_min.is_finite() {
            padded_min
        } else {
            low
        };
        let max = if padded_max.is_finite() {
            padded_max
        } else {
            high
        };
        match Self::new(min, max) {
            Some(scale) => scale,
            None => Self {
                min: low,
                max: high,
            },
        }
    }

    /// Builds a scale around a single repeated price.
    pub fn flat(price: f64, pad_fraction: f64) -> Self {
        if !price.is_finite() {
            return Self::default();
        }
        let pad = sanitize_pad_fraction(pad_fraction);
        let magnitude = price.abs();
        let minimum_half = if magnitude > 0.0 {
            (magnitude * 0.001).max(MIN_SPAN)
        } else {
            0.5
        };
        let half = (magnitude * pad).max(minimum_half);
        let padded_min = price - half;
        let padded_max = price + half;
        let min = if padded_min.is_finite() {
            padded_min
        } else {
            price
        };
        let max = if padded_max.is_finite() {
            padded_max
        } else {
            price
        };
        match Self::new(min, max) {
            Some(scale) => scale,
            // Only reachable at the very edge of the f64 range, where
            // one side could not move; step inward on the other side.
            None => Self {
                min: price - minimum_half,
                max: price,
            },
        }
    }

    /// Returns `true` when the bounds are finite and `min < max`.
    pub fn is_valid(self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min < self.max
    }

    /// Returns `max - min`; may be infinite only for opposite-signed
    /// extremes near the f64 limits.
    pub fn span(self) -> f64 {
        self.max - self.min
    }

    /// Returns the midpoint of the axis, computed without overflow.
    pub fn midpoint(self) -> f64 {
        self.min / 2.0 + self.max / 2.0
    }

    /// Returns `true` when `price` is finite and inside the axis,
    /// bounds included.
    pub fn contains(self, price: f64) -> bool {
        price.is_finite() && price >= self.min && price <= self.max
    }

    /// Returns `true` when every finite price in `prices` is contained.
    ///
    /// An empty or all-non-finite slice is trivially contained.
    pub fn contains_all(self, prices: &[f64]) -> bool {
        prices
            .iter()
            .copied()
            .filter(|price| price.is_finite())
            .all(|price| self.contains(price))
    }

    /// Returns `true` when every finite OHLC value of `candle` is
    /// contained.
    pub fn contains_candle(self, candle: Candle) -> bool {
        self.contains_all(&candle.values())
    }

    /// Maps a price to its fraction from the bottom of the plot:
    /// `0.0` at `min`, `1.0` at `max`.
    ///
    /// The result is not clamped, so a contained price always maps
    /// into `0.0..=1.0` and an outside price maps outside it. Returns
    /// `None` for non-finite prices or an unrepresentable fraction.
    pub fn fraction_from_bottom(self, price: f64) -> Option<f64> {
        if !price.is_finite() || !self.is_valid() {
            return None;
        }
        // Halved arithmetic keeps opposite-signed extremes finite.
        let numerator = price / 2.0 - self.min / 2.0;
        let denominator = self.max / 2.0 - self.min / 2.0;
        if denominator <= 0.0 {
            return None;
        }
        let fraction = numerator / denominator;
        if fraction.is_finite() {
            Some(fraction)
        } else {
            None
        }
    }

    /// Maps a price to its fraction from the top of the plot, as used
    /// by screen coordinates where `y` grows downward.
    pub fn fraction_from_top(self, price: f64) -> Option<f64> {
        self.fraction_from_bottom(price)
            .map(|fraction| 1.0 - fraction)
    }

    /// Maps a price to a bottom fraction clamped into `0.0..=1.0`, for
    /// drawing code that must never paint outside the plot area.
    pub fn clamped_fraction_from_bottom(self, price: f64) -> Option<f64> {
        self.fraction_from_bottom(price)
            .map(|fraction| fraction.clamp(0.0, 1.0))
    }

    /// Inverse of [`ChartScale::fraction_from_bottom`]: the price at a
    /// bottom fraction, with the fraction clamped into `0.0..=1.0`.
    ///
    /// Computed as a convex combination so the result stays finite and
    /// inside the axis for any finite bounds.
    pub fn price_at_fraction(self, fraction: f64) -> Option<f64> {
        if !fraction.is_finite() || !self.is_valid() {
            return None;
        }
        let clamped = fraction.clamp(0.0, 1.0);
        let price = self.min * (1.0 - clamped) + self.max * clamped;
        if price.is_finite() {
            Some(price)
        } else {
            None
        }
    }

    /// Returns a copy of this scale widened by `pad_fraction` of its
    /// span on each side; the result still contains the original.
    pub fn with_padding(self, pad_fraction: f64) -> Self {
        if !self.is_valid() {
            return Self::default();
        }
        let pad = sanitize_pad_fraction(pad_fraction);
        let half_span = self.max / 2.0 - self.min / 2.0;
        let amount = half_span * 2.0 * pad;
        let padded_min = self.min - amount;
        let padded_max = self.max + amount;
        let min = if padded_min.is_finite() {
            padded_min
        } else {
            self.min
        };
        let max = if padded_max.is_finite() {
            padded_max
        } else {
            self.max
        };
        match Self::new(min, max) {
            Some(scale) => scale,
            None => self,
        }
    }

    /// Grows the scale in place so it also contains `price`.
    ///
    /// Returns `true` when a bound moved. Non-finite prices and prices
    /// already contained leave the scale untouched.
    pub fn expand_to_include(&mut self, price: f64) -> bool {
        if !price.is_finite() || self.contains(price) {
            return false;
        }
        if price < self.min {
            self.min = price;
        } else {
            self.max = price;
        }
        true
    }

    /// Returns a copy of this scale grown to also contain `price`.
    pub fn expanded_to_include(self, price: f64) -> Self {
        let mut scale = self;
        scale.expand_to_include(price);
        scale
    }

    /// Returns `count` evenly spaced tick prices from `min` to `max`.
    ///
    /// Zero ticks yield an empty vector, one tick yields the midpoint,
    /// and counts above [`MAX_TICKS`] are capped. Every tick lies
    /// inside the scale and ticks are non-decreasing.
    pub fn ticks(self, count: usize) -> Vec<f64> {
        let capped = count.min(MAX_TICKS);
        if capped == 0 || !self.is_valid() {
            return Vec::new();
        }
        if capped == 1 {
            return vec![self.midpoint()];
        }
        let steps = (capped - 1) as f64;
        let mut ticks = Vec::with_capacity(capped);
        for index in 0..capped {
            let fraction = index as f64 / steps;
            if let Some(price) = self.price_at_fraction(fraction) {
                ticks.push(price);
            }
        }
        ticks
    }
}

/// Counts finite prices in `prices` that fall outside `scale`.
pub fn count_outside(scale: ChartScale, prices: &[f64]) -> usize {
    prices
        .iter()
        .copied()
        .filter(|price| price.is_finite() && !scale.contains(*price))
        .count()
}

/// Returns the first finite price in `prices` outside `scale`, if any.
pub fn first_outside(scale: ChartScale, prices: &[f64]) -> Option<f64> {
    prices
        .iter()
        .copied()
        .find(|price| price.is_finite() && !scale.contains(*price))
}

/// Deterministic xorshift64* generator for reproducible property
/// sweeps; the same seed always produces the same series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SeededRng {
    /// Current generator state; never zero after construction.
    pub state: u64,
}

impl Default for SeededRng {
    fn default() -> Self {
        Self::new(0x9E37_79B9_7F4A_7C15)
    }
}

impl SeededRng {
    /// Creates a generator from `seed`; a zero seed is replaced with a
    /// fixed non-zero constant because xorshift cannot leave zero.
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    /// Returns the next pseudo-random `u64`.
    pub fn next_u64(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        self.state = value;
        value.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns the next pseudo-random `f64` in `0.0..1.0`.
    pub fn next_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        bits as f64 / 9_007_199_254_740_992.0
    }

    /// Returns the next pseudo-random `f64` in `low..high`.
    ///
    /// Degenerate or non-finite ranges return `low` when it is finite
    /// and `0.0` otherwise, rather than panicking.
    pub fn range_f64(&mut self, low: f64, high: f64) -> f64 {
        if !low.is_finite() {
            return 0.0;
        }
        if !high.is_finite() || high <= low {
            return low;
        }
        low + self.next_f64() * (high - low)
    }

    /// Returns the next pseudo-random `usize` below `bound`, or `0`
    /// when `bound` is zero.
    pub fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() % bound as u64) as usize
        }
    }
}

/// Shapes of synthetic price series used by the property sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeriesKind {
    /// Random walk around a BTC-like price level.
    RandomWalk,
    /// Every price identical; exercises flat-axis expansion.
    Flat,
    /// Strictly increasing prices.
    MonotonicUp,
    /// Strictly decreasing prices.
    MonotonicDown,
    /// Quiet prices with periodic large spikes up and down.
    Spike,
    /// Repeating ramp that resets, like a ranging market.
    Sawtooth,
    /// Sub-cent prices; exercises tiny magnitudes.
    TinyPrices,
    /// Trillion-scale prices; exercises huge magnitudes.
    HugePrices,
}

impl SeriesKind {
    /// Returns every series kind, for exhaustive sweeps.
    pub fn all() -> [SeriesKind; 8] {
        [
            SeriesKind::RandomWalk,
            SeriesKind::Flat,
            SeriesKind::MonotonicUp,
            SeriesKind::MonotonicDown,
            SeriesKind::Spike,
            SeriesKind::Sawtooth,
            SeriesKind::TinyPrices,
            SeriesKind::HugePrices,
        ]
    }

    /// Returns a short human-readable label for reports.
    pub fn label(self) -> &'static str {
        match self {
            SeriesKind::RandomWalk => "random-walk",
            SeriesKind::Flat => "flat",
            SeriesKind::MonotonicUp => "monotonic-up",
            SeriesKind::MonotonicDown => "monotonic-down",
            SeriesKind::Spike => "spike",
            SeriesKind::Sawtooth => "sawtooth",
            SeriesKind::TinyPrices => "tiny-prices",
            SeriesKind::HugePrices => "huge-prices",
        }
    }
}

/// Generates a deterministic synthetic price series of `len` prices.
///
/// Lengths above [`MAX_SERIES_LEN`] are capped. Every generated price
/// is finite and positive; the series are synthetic fixtures shaped
/// like testnet prices, not market data, and carry no prediction.
pub fn generate_prices(kind: SeriesKind, seed: u64, len: usize) -> Vec<f64> {
    let capped = len.min(MAX_SERIES_LEN);
    let mut rng = SeededRng::new(seed);
    let mut prices = Vec::with_capacity(capped);
    match kind {
        SeriesKind::RandomWalk => {
            let mut price = 60_000.0;
            for _ in 0..capped {
                price = (price + rng.range_f64(-250.0, 250.0)).max(1.0);
                prices.push(price);
            }
        }
        SeriesKind::Flat => {
            let price = 1_000.0 + rng.range_f64(0.0, 90_000.0);
            prices.resize(capped, price);
        }
        SeriesKind::MonotonicUp => {
            let mut price = 50_000.0;
            for _ in 0..capped {
                price += 10.0 + rng.range_f64(0.0, 90.0);
                prices.push(price);
            }
        }
        SeriesKind::MonotonicDown => {
            let mut price = 70_000.0;
            for _ in 0..capped {
                price = (price - 10.0 - rng.range_f64(0.0, 90.0)).max(1.0);
                prices.push(price);
            }
        }
        SeriesKind::Spike => {
            for index in 0..capped {
                let base = 60_000.0 + rng.range_f64(-50.0, 50.0);
                let price = if index % 17 == 8 {
                    base * 1.25
                } else if index % 23 == 11 {
                    base * 0.75
                } else {
                    base
                };
                prices.push(price);
            }
        }
        SeriesKind::Sawtooth => {
            for index in 0..capped {
                let phase = (index % 20) as f64;
                prices.push(59_000.0 + phase * 100.0 + rng.range_f64(0.0, 10.0));
            }
        }
        SeriesKind::TinyPrices => {
            let mut price = 0.000_1;
            for _ in 0..capped {
                price = (price + rng.range_f64(-0.000_01, 0.000_01)).max(0.000_001);
                prices.push(price);
            }
        }
        SeriesKind::HugePrices => {
            let mut price = 1_000_000_000_000.0;
            for _ in 0..capped {
                price = (price + rng.range_f64(-1_000_000_000.0, 1_000_000_000.0)).max(1.0);
                prices.push(price);
            }
        }
    }
    prices
}

/// Generates deterministic synthetic candles from a generated series.
///
/// Each candle opens at one price and closes at the next, with the
/// high and low stretched slightly beyond the body, so generated
/// candles are always valid. An empty series yields no candles.
pub fn generate_candles(kind: SeriesKind, seed: u64, len: usize) -> Vec<Candle> {
    let prices = generate_prices(kind, seed, len);
    let mut candles = Vec::with_capacity(prices.len());
    for (index, open) in prices.iter().copied().enumerate() {
        let close = prices.get(index + 1).copied().unwrap_or(open);
        let body_high = open.max(close);
        let body_low = open.min(close);
        candles.push(Candle::new(
            open,
            body_high * 1.001,
            body_low * 0.999,
            close,
        ));
    }
    candles
}

/// Tallies from one or more property checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PropertyReport {
    /// Number of individual cases checked.
    pub cases: usize,
    /// Number of finite prices examined across all cases.
    pub prices_checked: usize,
    /// Number of property violations found; zero means clean.
    pub violations: usize,
    /// Cases with no finite price, where no scale is expected.
    pub empty_cases: usize,
    /// Cases where every finite price was identical.
    pub flat_cases: usize,
}

impl PropertyReport {
    /// Returns `true` when no violation was found.
    pub fn is_clean(self) -> bool {
        self.violations == 0
    }

    /// Adds another report's tallies into this one, saturating instead
    /// of overflowing.
    pub fn absorb(&mut self, other: PropertyReport) {
        self.cases = self.cases.saturating_add(other.cases);
        self.prices_checked = self.prices_checked.saturating_add(other.prices_checked);
        self.violations = self.violations.saturating_add(other.violations);
        self.empty_cases = self.empty_cases.saturating_add(other.empty_cases);
        self.flat_cases = self.flat_cases.saturating_add(other.flat_cases);
    }

    /// Returns the sum of two reports as a new report.
    pub fn merged(self, other: PropertyReport) -> PropertyReport {
        let mut report = self;
        report.absorb(other);
        report
    }
}

/// Checks the core property for one price slice at one padding.
///
/// Verifies that a scale exists exactly when a finite price exists,
/// that it is valid, that it contains every finite price, that each
/// price maps into `0.0..=1.0` and round-trips through
/// [`ChartScale::price_at_fraction`], and that axis ticks stay inside
/// the scale in non-decreasing order. Violations are counted, never
/// panicked on.
pub fn check_scale_contains_all(prices: &[f64], pad_fraction: f64) -> PropertyReport {
    let mut report = PropertyReport {
        cases: 1,
        ..PropertyReport::default()
    };
    let finite_count = prices.iter().filter(|price| price.is_finite()).count();
    report.prices_checked = finite_count;
    let scale = match ChartScale::from_prices(prices, pad_fraction) {
        Some(scale) => scale,
        None => {
            report.empty_cases = 1;
            if finite_count > 0 {
                report.violations = report.violations.saturating_add(1);
            }
            return report;
        }
    };
    if finite_count == 0 {
        report.violations = report.violations.saturating_add(1);
        return report;
    }
    let data_min = finite_extreme(prices, true).unwrap_or(scale.min);
    let data_max = finite_extreme(prices, false).unwrap_or(scale.max);
    if data_min == data_max {
        report.flat_cases = 1;
    }
    if !scale.is_valid() {
        report.violations = report.violations.saturating_add(1);
    }
    report.violations = report
        .violations
        .saturating_add(count_outside(scale, prices));
    let span = scale.span();
    let tolerance = if span.is_finite() {
        span.abs() * EPSILON + EPSILON
    } else {
        f64::INFINITY
    };
    for price in prices.iter().copied().filter(|price| price.is_finite()) {
        match scale.fraction_from_bottom(price) {
            Some(fraction) => {
                if fraction < -EPSILON || fraction > 1.0 + EPSILON {
                    report.violations = report.violations.saturating_add(1);
                }
                if tolerance.is_finite() {
                    match scale.price_at_fraction(fraction) {
                        Some(round_tripped) => {
                            if (round_tripped - price).abs() > tolerance {
                                report.violations = report.violations.saturating_add(1);
                            }
                        }
                        None => {
                            report.violations = report.violations.saturating_add(1);
                        }
                    }
                }
            }
            None => {
                report.violations = report.violations.saturating_add(1);
            }
        }
    }
    let ticks = scale.ticks(9);
    let mut previous: Option<f64> = None;
    for tick in ticks {
        if !scale.contains(tick) {
            report.violations = report.violations.saturating_add(1);
        }
        if let Some(earlier) = previous {
            if tick < earlier {
                report.violations = report.violations.saturating_add(1);
            }
        }
        previous = Some(tick);
    }
    report
}

/// Checks that a scale built from `candles` contains every finite OHLC
/// value of every candle, at one padding.
pub fn check_candles_contained(candles: &[Candle], pad_fraction: f64) -> PropertyReport {
    let mut values = Vec::with_capacity(candles.len().saturating_mul(4));
    for candle in candles {
        values.extend_from_slice(&candle.values());
    }
    check_scale_contains_all(&values, pad_fraction)
}

/// Runs the containment property over every series kind, several
/// lengths, and several paddings, for each seed in `seeds`.
///
/// Both the price form and the candle form of each generated series
/// are checked. An empty seed slice yields an empty, clean report.
pub fn run_property_sweep(seeds: &[u64]) -> PropertyReport {
    let lengths = [0_usize, 1, 2, 3, 17, 64, 257];
    let paddings = [0.0, 0.01, DEFAULT_PAD_FRACTION, 0.25, MAX_PAD_FRACTION];
    let mut report = PropertyReport::default();
    for seed in seeds.iter().copied() {
        for kind in SeriesKind::all() {
            for len in lengths {
                let prices = generate_prices(kind, seed, len);
                let candles = generate_candles(kind, seed, len);
                for pad in paddings {
                    report.absorb(check_scale_contains_all(&prices, pad));
                    report.absorb(check_candles_contained(&candles, pad));
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "expected {actual} to be within {tolerance} of {expected}"
        );
    }

    #[test]
    fn sweep_over_kinds_lengths_and_paddings_is_clean() {
        let report = run_property_sweep(&[1, 42, 9_876_543_210]);
        assert!(report.is_clean(), "violations: {}", report.violations);
        assert!(report.cases > 0);
        assert!(report.prices_checked > 0);
        assert!(report.empty_cases > 0);
        assert!(report.flat_cases > 0);
    }

    #[test]
    fn empty_and_non_finite_input_has_no_scale() {
        assert!(ChartScale::from_prices(&[], 0.05).is_none());
        let junk = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
        assert!(ChartScale::from_prices(&junk, 0.05).is_none());
        assert!(ChartScale::from_candles(&[], 0.05).is_none());
        let report = check_scale_contains_all(&junk, 0.05);
        assert!(report.is_clean());
        assert_eq!(report.empty_cases, 1);
        assert_eq!(report.prices_checked, 0);
    }

    #[test]
    fn flat_and_single_price_series_are_contained_with_span() {
        for prices in [&[60_000.0][..], &[42.5, 42.5, 42.5][..], &[0.0, 0.0][..]] {
            for pad in [0.0, 0.05, 0.5] {
                let scale = ChartScale::from_prices(prices, pad).expect("scale exists");
                assert!(scale.is_valid());
                assert!(scale.span() > 0.0);
                assert!(scale.contains_all(prices));
                let fraction = scale.fraction_from_bottom(prices[0]).expect("fraction");
                assert_close(fraction, 0.5, 1e-9);
            }
        }
        let report = check_scale_contains_all(&[7.0, 7.0], 0.0);
        assert!(report.is_clean());
        assert_eq!(report.flat_cases, 1);
    }

    #[test]
    fn zero_padding_touches_extremes_and_padding_widens() {
        let prices = [100.0, 130.0, 90.0, 110.0];
        let tight = ChartScale::from_prices(&prices, 0.0).expect("scale exists");
        assert_close(tight.min, 90.0, 1e-9);
        assert_close(tight.max, 130.0, 1e-9);
        let padded = ChartScale::from_prices(&prices, 0.1).expect("scale exists");
        assert!(padded.min < tight.min);
        assert!(padded.max > tight.max);
        assert!(padded.contains_all(&prices));
        let low_fraction = padded.fraction_from_bottom(90.0).expect("fraction");
        let high_fraction = padded.fraction_from_bottom(130.0).expect("fraction");
        assert!(low_fraction > 0.0 && low_fraction < 0.5);
        assert!(high_fraction < 1.0 && high_fraction > 0.5);
    }

    #[test]
    fn mixed_non_finite_prices_are_ignored_not_fatal() {
        let prices = [f64::NAN, 50_000.0, f64::INFINITY, 61_000.0, 55_500.0];
        let scale = ChartScale::from_prices_default(&prices).expect("scale exists");
        assert!(scale.contains_all(&prices));
        assert!(scale.contains(50_000.0));
        assert!(scale.contains(61_000.0));
        assert!(!scale.contains(f64::NAN));
        assert_eq!(count_outside(scale, &prices), 0);
        assert!(check_scale_contains_all(&prices, 0.05).is_clean());
    }

    #[test]
    fn candles_including_malformed_ones_are_contained() {
        let candles = [
            Candle::new(100.0, 110.0, 95.0, 105.0),
            Candle::new(105.0, 90.0, 120.0, 102.0),
            Candle::new(f64::NAN, 130.0, 80.0, 125.0),
        ];
        assert!(candles[0].is_valid());
        assert!(!candles[1].is_valid());
        assert!(!candles[2].is_valid());
        let scale = ChartScale::from_candles(&candles, 0.0).expect("scale exists");
        assert_close(scale.min, 80.0, 1e-9);
        assert_close(scale.max, 130.0, 1e-9);
        for candle in candles {
            assert!(scale.contains_candle(candle));
        }
        assert!(check_candles_contained(&candles, 0.05).is_clean());
    }

    #[test]
    fn generated_candles_are_valid_and_contained() {
        for kind in SeriesKind::all() {
            let candles = generate_candles(kind, 777, 128);
            assert_eq!(candles.len(), 128);
            assert!(candles.iter().all(|candle| candle.is_valid()));
            let report = check_candles_contained(&candles, DEFAULT_PAD_FRACTION);
            assert!(report.is_clean(), "kind {} violated", kind.label());
        }
        assert!(generate_candles(SeriesKind::Flat, 1, 0).is_empty());
    }

    #[test]
    fn fraction_mapping_round_trips_and_inverts_for_top() {
        let prices = generate_prices(SeriesKind::RandomWalk, 2_024, 500);
        let scale = ChartScale::from_prices(&prices, 0.05).expect("scale exists");
        for price in prices.iter().copied() {
            let fraction = scale.fraction_from_bottom(price).expect("fraction");
            assert!((0.0..=1.0).contains(&fraction));
            let back = scale.price_at_fraction(fraction).expect("price");
            assert_close(back, price, scale.span() * 1e-9 + 1e-9);
            let from_top = scale.fraction_from_top(price).expect("fraction");
            assert_close(from_top, 1.0 - fraction, 1e-12);
        }
        let tight = ChartScale::new(10.0, 20.0).expect("scale exists");
        assert_close(tight.fraction_from_top(10.0).expect("fraction"), 1.0, 1e-12);
        assert_close(tight.fraction_from_top(20.0).expect("fraction"), 0.0, 1e-12);
        assert!(tight.fraction_from_bottom(f64::NAN).is_none());
        assert!(tight.price_at_fraction(f64::INFINITY).is_none());
    }

    #[test]
    fn expand_to_include_grows_only_when_needed() {
        let mut scale = ChartScale::from_prices(&[100.0, 110.0], 0.0).expect("scale");
        assert!(!scale.expand_to_include(105.0));
        assert!(!scale.expand_to_include(f64::NAN));
        assert!(scale.expand_to_include(90.0));
        assert!(scale.expand_to_include(125.0));
        assert!(scale.contains_all(&[90.0, 100.0, 110.0, 125.0]));
        let wider = scale.expanded_to_include(200.0);
        assert!(wider.contains(200.0));
        assert!(wider.min <= scale.min);
        let padded = scale.with_padding(0.25);
        assert!(padded.min < scale.min);
        assert!(padded.max > scale.max);
        assert!(padded.contains_all(&[90.0, 125.0]));
    }

    #[test]
    fn ticks_stay_inside_and_non_decreasing() {
        let scale = ChartScale::new(-50.0, 150.0).expect("scale exists");
        assert!(scale.ticks(0).is_empty());
        let single = scale.ticks(1);
        assert_eq!(single.len(), 1);
        assert_close(single[0], scale.midpoint(), 1e-9);
        let ticks = scale.ticks(9);
        assert_eq!(ticks.len(), 9);
        assert_close(ticks[0], -50.0, 1e-9);
        assert_close(ticks[8], 150.0, 1e-9);
        for pair in ticks.windows(2) {
            assert!(pair[1] >= pair[0]);
        }
        assert!(ticks.iter().all(|tick| scale.contains(*tick)));
        assert_eq!(scale.ticks(MAX_TICKS + 500).len(), MAX_TICKS);
    }

    #[test]
    fn outside_detection_counts_and_finds_first() {
        let scale = ChartScale::new(0.0, 100.0).expect("scale exists");
        let prices = [10.0, -5.0, 100.0, 250.0, f64::NAN];
        assert_eq!(count_outside(scale, &prices), 2);
        assert!(!scale.contains_all(&prices));
        let first = first_outside(scale, &prices).expect("outside exists");
        assert_close(first, -5.0, 1e-12);
        assert!(first_outside(scale, &[0.0, 50.0, 100.0]).is_none());
        assert!(scale.contains_all(&[]));
    }

    #[test]
    fn invalid_bounds_and_padding_are_sanitized() {
        assert!(ChartScale::new(10.0, 10.0).is_none());
        assert!(ChartScale::new(20.0, 10.0).is_none());
        assert!(ChartScale::new(f64::NAN, 10.0).is_none());
        assert!(ChartScale::default().is_valid());
        assert_close(sanitize_pad_fraction(-1.0), 0.0, 1e-12);
        assert_close(sanitize_pad_fraction(9.0), MAX_PAD_FRACTION, 1e-12);
        assert_close(sanitize_pad_fraction(f64::NAN), DEFAULT_PAD_FRACTION, 1e-12);
        let prices = [100.0, 200.0];
        let scale = ChartScale::from_prices(&prices, f64::INFINITY).expect("scale");
        assert!(scale.contains_all(&prices));
        assert!(scale.min < 100.0 && scale.max > 200.0);
    }

    #[test]
    fn extreme_magnitudes_still_contain_everything() {
        let cases: [&[f64]; 4] = [
            &[1e-12, 2e-12, 1.5e-12],
            &[1e12, 2e12, 1.5e12],
            &[-1e308, 0.0, 1e308],
            &[-5.0, 0.0, 5.0],
        ];
        for prices in cases {
            for pad in [0.0, 0.05, 0.5] {
                let report = check_scale_contains_all(prices, pad);
                assert!(report.is_clean(), "prices {prices:?} pad {pad}");
                let scale = ChartScale::from_prices(prices, pad).expect("scale");
                assert!(scale.contains_all(prices));
            }
        }
    }

    #[test]
    fn rng_is_deterministic_and_bounded() {
        let mut first = SeededRng::new(42);
        let mut second = SeededRng::new(42);
        for _ in 0..100 {
            assert_close(first.next_f64(), second.next_f64(), 0.0);
        }
        let mut rng = SeededRng::new(0);
        for _ in 0..1_000 {
            let unit = rng.next_f64();
            assert!((0.0..1.0).contains(&unit));
            let ranged = rng.range_f64(10.0, 20.0);
            assert!((10.0..20.0).contains(&ranged));
            assert!(rng.next_usize(7) < 7);
        }
        assert_eq!(rng.next_usize(0), 0);
        assert_close(rng.range_f64(5.0, 5.0), 5.0, 1e-12);
        assert_close(rng.range_f64(f64::NAN, 5.0), 0.0, 1e-12);
    }

    #[test]
    fn generators_respect_length_caps_and_stay_positive() {
        for kind in SeriesKind::all() {
            assert!(!kind.label().is_empty());
            let prices = generate_prices(kind, 99, MAX_SERIES_LEN + 50);
            assert_eq!(prices.len(), MAX_SERIES_LEN);
            assert!(prices.iter().all(|price| price.is_finite() && *price > 0.0));
            assert!(generate_prices(kind, 99, 0).is_empty());
            let repeat = generate_prices(kind, 99, 64);
            let again = generate_prices(kind, 99, 64);
            assert_eq!(repeat.len(), again.len());
            for (left, right) in repeat.iter().zip(again.iter()) {
                assert_close(*left, *right, 0.0);
            }
        }
    }

    #[test]
    fn report_merging_saturates_and_sums() {
        let left = check_scale_contains_all(&[1.0, 2.0], 0.05);
        let right = check_scale_contains_all(&[], 0.05);
        let merged = left.merged(right);
        assert_eq!(merged.cases, 2);
        assert_eq!(merged.empty_cases, 1);
        assert!(merged.is_clean());
        let mut huge = PropertyReport {
            cases: usize::MAX,
            ..PropertyReport::default()
        };
        huge.absorb(left);
        assert_eq!(huge.cases, usize::MAX);
    }
}
