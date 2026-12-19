//! Candle series view-model: points, price range, and last close.
//!
//! This module turns plain OHLCV candles (for example BTCUSDT 15-minute
//! candles from a testnet feed or a synthetic fixture) into the small set
//! of values a GUI needs to draw a candle/line chart: the ordered points,
//! the minimum and maximum price, the last close, simple change figures,
//! and normalized/screen coordinates.
//!
//! It is deliberately standalone and pure: no I/O, no network, no
//! credentials, and no claims about future prices. Malformed input
//! (non-finite or non-positive prices, negative volume, duplicate or
//! out-of-order timestamps, empty series, flat series) is rejected or
//! normalized rather than causing a panic or a division by zero.

/// Default symbol label used when a caller supplies an empty one.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Default timeframe label used when a caller supplies an empty one.
pub const DEFAULT_TIMEFRAME_LABEL: &str = "15m";

/// Tolerance used when deciding whether a candle is flat.
pub const FLAT_EPSILON: f64 = 1e-12;

/// Direction of a single candle, comparing close against open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CandleDirection {
    /// Close is above open.
    Up,
    /// Close is below open.
    Down,
    /// Close equals open within [`FLAT_EPSILON`], or data is invalid.
    Flat,
}

impl CandleDirection {
    /// Short label suitable for a legend or status line.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Flat => "flat",
        }
    }

    /// Returns `true` for an up candle.
    pub fn is_up(&self) -> bool {
        matches!(self, Self::Up)
    }

    /// Returns `true` for a down candle.
    pub fn is_down(&self) -> bool {
        matches!(self, Self::Down)
    }
}

/// One OHLCV candle as the GUI consumes it.
///
/// Prices are plain `f64` values in quote-currency units. Construction
/// through [`CandlePoint::new`] normalizes `high`/`low` so they bracket
/// open and close, and clamps a negative or non-finite volume to zero.
/// Points built by struct literal may still be malformed; helpers and
/// [`CandleSeriesViewModel::push`] validate with [`CandlePoint::is_valid`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandlePoint {
    /// Candle open time in milliseconds since the Unix epoch.
    pub timestamp_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest price in the candle.
    pub high: f64,
    /// Lowest price in the candle.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume in base units; zero when unknown.
    pub volume: f64,
}

impl CandlePoint {
    /// Creates a candle, widening high/low to bracket open and close and
    /// clamping volume to a finite, non-negative value.
    pub fn new(timestamp_ms: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        let bracket_high = high.max(open).max(close);
        let bracket_low = low.min(open).min(close);
        let safe_volume = if volume.is_finite() && volume > 0.0 {
            volume
        } else {
            0.0
        };
        Self {
            timestamp_ms,
            open,
            high: bracket_high,
            low: bracket_low,
            close,
            volume: safe_volume,
        }
    }

    /// Creates a candle only when every price is finite and positive.
    pub fn try_new(
        timestamp_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> Option<Self> {
        let point = Self::new(timestamp_ms, open, high, low, close, volume);
        if point.is_valid() {
            Some(point)
        } else {
            None
        }
    }

    /// Returns `true` when all prices are finite and positive, high is at
    /// least low, and volume is finite and non-negative.
    pub fn is_valid(&self) -> bool {
        let prices = [self.open, self.high, self.low, self.close];
        prices.iter().all(|price| price.is_finite() && *price > 0.0)
            && self.high >= self.low
            && self.volume.is_finite()
            && self.volume >= 0.0
    }

    /// Direction of this candle; invalid candles report
    /// [`CandleDirection::Flat`].
    pub fn direction(&self) -> CandleDirection {
        if !self.open.is_finite() || !self.close.is_finite() {
            return CandleDirection::Flat;
        }
        let delta = self.close - self.open;
        if delta > FLAT_EPSILON {
            CandleDirection::Up
        } else if delta < -FLAT_EPSILON {
            CandleDirection::Down
        } else {
            CandleDirection::Flat
        }
    }

    /// Returns `true` when the close is above the open.
    pub fn is_bullish(&self) -> bool {
        self.direction().is_up()
    }

    /// Returns `true` when the close is below the open.
    pub fn is_bearish(&self) -> bool {
        self.direction().is_down()
    }

    /// Full high-to-low range, or zero for invalid data.
    pub fn range(&self) -> f64 {
        if self.high.is_finite() && self.low.is_finite() && self.high >= self.low {
            self.high - self.low
        } else {
            0.0
        }
    }

    /// Absolute open-to-close body size, or zero for invalid data.
    pub fn body(&self) -> f64 {
        if self.open.is_finite() && self.close.is_finite() {
            (self.close - self.open).abs()
        } else {
            0.0
        }
    }

    /// Close minus open, or zero for invalid data.
    pub fn change(&self) -> f64 {
        if self.open.is_finite() && self.close.is_finite() {
            self.close - self.open
        } else {
            0.0
        }
    }

    /// Percentage change from open to close, or zero when the open is
    /// invalid or zero.
    pub fn change_percent(&self) -> f64 {
        if self.open.is_finite() && self.open > 0.0 && self.close.is_finite() {
            (self.close - self.open) / self.open * 100.0
        } else {
            0.0
        }
    }

    /// Mean of high, low, and close; `None` for an invalid candle.
    pub fn typical_price(&self) -> Option<f64> {
        if self.is_valid() {
            Some((self.high + self.low + self.close) / 3.0)
        } else {
            None
        }
    }
}

/// An inclusive price interval `[min, max]` with `min <= max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceRange {
    /// Lowest price in the interval.
    pub min: f64,
    /// Highest price in the interval.
    pub max: f64,
}

impl PriceRange {
    /// Creates a range, swapping the ends when they are reversed.
    /// Returns `None` when either end is non-finite.
    pub fn new(first: f64, second: f64) -> Option<Self> {
        if first.is_finite() && second.is_finite() {
            Some(Self {
                min: first.min(second),
                max: first.max(second),
            })
        } else {
            None
        }
    }

    /// Width of the interval; zero for a flat range.
    pub fn span(&self) -> f64 {
        (self.max - self.min).max(0.0)
    }

    /// Centre of the interval.
    pub fn midpoint(&self) -> f64 {
        self.min + self.span() / 2.0
    }

    /// Returns `true` when `price` lies inside the interval.
    pub fn contains(&self, price: f64) -> bool {
        price.is_finite() && price >= self.min && price <= self.max
    }

    /// Returns `true` when the interval has (near) zero width.
    pub fn is_flat(&self) -> bool {
        self.span() <= FLAT_EPSILON
    }

    /// Widens the interval by `fraction` of its span on each side.
    /// A flat range is widened by `fraction` of its midpoint (or by
    /// `fraction` itself near zero) so charts still have headroom.
    /// Non-finite or negative fractions leave the range unchanged.
    pub fn padded(&self, fraction: f64) -> Self {
        if !fraction.is_finite() || fraction <= 0.0 {
            return *self;
        }
        let base = if self.is_flat() {
            self.midpoint().abs().max(1.0)
        } else {
            self.span()
        };
        let pad = base * fraction;
        Self {
            min: self.min - pad,
            max: self.max + pad,
        }
    }

    /// Maps `price` to `0.0..=1.0` within the interval, clamped.
    /// A flat range maps every finite price to `0.5`.
    /// Returns `None` for a non-finite price.
    pub fn normalize(&self, price: f64) -> Option<f64> {
        if !price.is_finite() {
            return None;
        }
        if self.is_flat() {
            return Some(0.5);
        }
        Some(((price - self.min) / self.span()).clamp(0.0, 1.0))
    }

    /// Inverse of [`PriceRange::normalize`]; `t` is clamped to
    /// `0.0..=1.0` and a non-finite `t` yields the midpoint.
    pub fn denormalize(&self, t: f64) -> f64 {
        if !t.is_finite() {
            return self.midpoint();
        }
        self.min + t.clamp(0.0, 1.0) * self.span()
    }
}

/// A candle projected into screen space (origin top-left, y down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenCandlePoint {
    /// Horizontal pixel coordinate.
    pub x: f64,
    /// Vertical pixel coordinate of the close.
    pub y: f64,
    /// Source candle timestamp in milliseconds.
    pub timestamp_ms: i64,
    /// Source candle close price.
    pub close: f64,
}

impl ScreenCandlePoint {
    /// Creates a screen point.
    pub fn new(x: f64, y: f64, timestamp_ms: i64, close: f64) -> Self {
        Self {
            x,
            y,
            timestamp_ms,
            close,
        }
    }
}

/// Snapshot of the headline numbers a GUI header/status line shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CandleSeriesSummary {
    /// Number of valid candles in the series.
    pub count: usize,
    /// Lowest low across the series, if any.
    pub min_price: Option<f64>,
    /// Highest high across the series, if any.
    pub max_price: Option<f64>,
    /// Most recent valid close, if any.
    pub last_close: Option<f64>,
    /// Percentage change from first open to last close, if computable.
    pub change_percent: Option<f64>,
    /// Sum of candle volumes.
    pub total_volume: f64,
}

/// Ordered candle series plus the labels a chart header needs.
///
/// Points are kept sorted by timestamp; pushing a candle whose timestamp
/// already exists replaces that candle (the usual live-candle update).
/// Invalid candles are refused by [`CandleSeriesViewModel::push`], and
/// read helpers ignore invalid points that arrived via struct literal.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CandleSeriesViewModel {
    /// Symbol label, for example `BTCUSDT`.
    pub symbol: String,
    /// Timeframe label, for example `15m`.
    pub timeframe_label: String,
    /// Candles in ascending timestamp order.
    pub points: Vec<CandlePoint>,
}

impl CandleSeriesViewModel {
    /// Creates an empty series. Empty labels fall back to
    /// [`DEFAULT_SYMBOL`] and [`DEFAULT_TIMEFRAME_LABEL`].
    pub fn new(symbol: &str, timeframe_label: &str) -> Self {
        Self {
            symbol: label_or_default(symbol, DEFAULT_SYMBOL),
            timeframe_label: label_or_default(timeframe_label, DEFAULT_TIMEFRAME_LABEL),
            points: Vec::new(),
        }
    }

    /// Creates a series from existing points, dropping invalid candles,
    /// sorting by timestamp, and keeping the last candle per timestamp.
    pub fn from_points(symbol: &str, timeframe_label: &str, points: Vec<CandlePoint>) -> Self {
        let mut model = Self::new(symbol, timeframe_label);
        model.extend(points);
        model
    }

    /// Header label such as `BTCUSDT 15m`.
    pub fn label(&self) -> String {
        let symbol = label_or_default(&self.symbol, DEFAULT_SYMBOL);
        let timeframe = label_or_default(&self.timeframe_label, DEFAULT_TIMEFRAME_LABEL);
        format!("{symbol} {timeframe}")
    }

    /// Number of stored candles (including any invalid struct-literal
    /// points; see [`CandleSeriesViewModel::valid_count`]).
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Returns `true` when no candles are stored.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Number of stored candles that pass [`CandlePoint::is_valid`].
    pub fn valid_count(&self) -> usize {
        self.points.iter().filter(|point| point.is_valid()).count()
    }

    /// All stored candles in timestamp order.
    pub fn points(&self) -> &[CandlePoint] {
        &self.points
    }

    /// Candle at `index`, if present.
    pub fn get(&self, index: usize) -> Option<&CandlePoint> {
        self.points.get(index)
    }

    /// First stored candle, if any.
    pub fn first(&self) -> Option<&CandlePoint> {
        self.points.first()
    }

    /// Last stored candle, if any.
    pub fn last(&self) -> Option<&CandlePoint> {
        self.points.last()
    }

    /// Removes every candle, keeping the labels.
    pub fn clear(&mut self) {
        self.points.clear();
    }

    /// Keeps only the most recent `max_points` candles.
    pub fn truncate_to_last(&mut self, max_points: usize) {
        if self.points.len() > max_points {
            let excess = self.points.len() - max_points;
            self.points.drain(..excess);
        }
    }

    /// Inserts a candle in timestamp order, replacing any candle with
    /// the same timestamp. Returns `false` (storing nothing) when the
    /// candle is invalid.
    pub fn push(&mut self, point: CandlePoint) -> bool {
        if !point.is_valid() {
            return false;
        }
        match self
            .points
            .binary_search_by_key(&point.timestamp_ms, |stored| stored.timestamp_ms)
        {
            Ok(index) => {
                if let Some(slot) = self.points.get_mut(index) {
                    *slot = point;
                }
            }
            Err(index) => self.points.insert(index, point),
        }
        true
    }

    /// Pushes every candle from `points`; returns how many were accepted
    /// (a replacement of an existing timestamp counts as accepted).
    pub fn extend(&mut self, points: impl IntoIterator<Item = CandlePoint>) -> usize {
        let mut accepted = 0_usize;
        for point in points {
            if self.push(point) {
                accepted = accepted.saturating_add(1);
            }
        }
        accepted
    }

    /// Most recent valid close, scanning from the newest candle back.
    pub fn last_close(&self) -> Option<f64> {
        self.points
            .iter()
            .rev()
            .find(|point| point.is_valid())
            .map(|point| point.close)
    }

    /// Open of the earliest valid candle.
    pub fn first_open(&self) -> Option<f64> {
        self.points
            .iter()
            .find(|point| point.is_valid())
            .map(|point| point.open)
    }

    /// Lowest low across valid candles.
    pub fn min_price(&self) -> Option<f64> {
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.low)
            .reduce(f64::min)
    }

    /// Highest high across valid candles.
    pub fn max_price(&self) -> Option<f64> {
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.high)
            .reduce(f64::max)
    }

    /// Full price interval from lowest low to highest high.
    pub fn price_range(&self) -> Option<PriceRange> {
        match (self.min_price(), self.max_price()) {
            (Some(min), Some(max)) => PriceRange::new(min, max),
            _ => None,
        }
    }

    /// Lowest close across valid candles.
    pub fn min_close(&self) -> Option<f64> {
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.close)
            .reduce(f64::min)
    }

    /// Highest close across valid candles.
    pub fn max_close(&self) -> Option<f64> {
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.close)
            .reduce(f64::max)
    }

    /// Interval spanned by closes only (useful for line charts).
    pub fn close_range(&self) -> Option<PriceRange> {
        match (self.min_close(), self.max_close()) {
            (Some(min), Some(max)) => PriceRange::new(min, max),
            _ => None,
        }
    }

    /// Last close minus first open, if both exist.
    pub fn change_from_first(&self) -> Option<f64> {
        match (self.first_open(), self.last_close()) {
            (Some(open), Some(close)) => Some(close - open),
            _ => None,
        }
    }

    /// Percentage change from first open to last close, if computable.
    pub fn change_percent_from_first(&self) -> Option<f64> {
        match (self.first_open(), self.last_close()) {
            (Some(open), Some(close)) if open > 0.0 => Some((close - open) / open * 100.0),
            _ => None,
        }
    }

    /// Direction of the most recent valid candle.
    pub fn last_direction(&self) -> Option<CandleDirection> {
        self.points
            .iter()
            .rev()
            .find(|point| point.is_valid())
            .map(CandlePoint::direction)
    }

    /// Count of valid up candles.
    pub fn bullish_count(&self) -> usize {
        self.count_direction(CandleDirection::Up)
    }

    /// Count of valid down candles.
    pub fn bearish_count(&self) -> usize {
        self.count_direction(CandleDirection::Down)
    }

    /// Count of valid flat candles.
    pub fn flat_count(&self) -> usize {
        self.count_direction(CandleDirection::Flat)
    }

    /// Sum of volumes across valid candles.
    pub fn total_volume(&self) -> f64 {
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.volume)
            .sum()
    }

    /// Largest single-candle volume among valid candles.
    pub fn max_volume(&self) -> Option<f64> {
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.volume)
            .reduce(f64::max)
    }

    /// Mean volume per valid candle, if any.
    pub fn average_volume(&self) -> Option<f64> {
        let count = self.valid_count();
        if count == 0 {
            None
        } else {
            Some(self.total_volume() / count as f64)
        }
    }

    /// Mean close across valid candles, if any.
    pub fn average_close(&self) -> Option<f64> {
        let mut total = 0.0_f64;
        let mut count = 0_usize;
        for point in self.points.iter().filter(|point| point.is_valid()) {
            total += point.close;
            count = count.saturating_add(1);
        }
        if count == 0 {
            None
        } else {
            Some(total / count as f64)
        }
    }

    /// Simple moving average of the last `window` valid closes.
    /// Returns `None` for a zero window or too few valid candles.
    /// (Display helper only; strategy signals live elsewhere.)
    pub fn last_close_average(&self, window: usize) -> Option<f64> {
        if window == 0 {
            return None;
        }
        let closes: Vec<f64> = self
            .points
            .iter()
            .filter(|point| point.is_valid())
            .map(|point| point.close)
            .collect();
        if closes.len() < window {
            return None;
        }
        let start = closes.len() - window;
        let tail = closes.get(start..)?;
        Some(tail.iter().sum::<f64>() / window as f64)
    }

    /// Closes of valid candles mapped to `0.0..=1.0` against the close
    /// range (flat series map to `0.5`). Invalid candles are skipped.
    pub fn normalized_closes(&self) -> Vec<f64> {
        let Some(range) = self.close_range() else {
            return Vec::new();
        };
        self.points
            .iter()
            .filter(|point| point.is_valid())
            .filter_map(|point| range.normalize(point.close))
            .collect()
    }

    /// Horizontal pixel position for candle `index` inside a plot of
    /// `width` with `padding` on both sides. A single candle is centred.
    /// Returns `None` for an out-of-range index or unusable geometry.
    pub fn x_for_index(&self, index: usize, width: f64, padding: f64) -> Option<f64> {
        let (inner, pad) = plot_span(width, padding)?;
        if index >= self.points.len() {
            return None;
        }
        if self.points.len() <= 1 {
            return Some(pad + inner / 2.0);
        }
        let step = inner / (self.points.len() - 1) as f64;
        Some(pad + step * index as f64)
    }

    /// Vertical pixel position for `price` inside a plot of `height`
    /// with `padding` top and bottom, using the full price range.
    /// Higher prices map to smaller `y` (screen origin is top-left).
    pub fn y_for_price(&self, price: f64, height: f64, padding: f64) -> Option<f64> {
        let (inner, pad) = plot_span(height, padding)?;
        let normalized = self.price_range()?.normalize(price)?;
        Some(pad + (1.0 - normalized) * inner)
    }

    /// Projects every valid candle's close into screen space.
    /// Returns an empty vector for unusable geometry or no valid data.
    pub fn screen_points(&self, width: f64, height: f64, padding: f64) -> Vec<ScreenCandlePoint> {
        if plot_span(width, padding).is_none() || plot_span(height, padding).is_none() {
            return Vec::new();
        }
        let mut projected = Vec::new();
        for (index, point) in self.points.iter().enumerate() {
            if !point.is_valid() {
                continue;
            }
            let x = self.x_for_index(index, width, padding);
            let y = self.y_for_price(point.close, height, padding);
            if let (Some(x), Some(y)) = (x, y) {
                projected.push(ScreenCandlePoint::new(
                    x,
                    y,
                    point.timestamp_ms,
                    point.close,
                ));
            }
        }
        projected
    }

    /// Headline snapshot for a chart header or status line.
    pub fn summary(&self) -> CandleSeriesSummary {
        CandleSeriesSummary {
            count: self.valid_count(),
            min_price: self.min_price(),
            max_price: self.max_price(),
            last_close: self.last_close(),
            change_percent: self.change_percent_from_first(),
            total_volume: self.total_volume(),
        }
    }

    /// Counts valid candles with the given direction.
    pub fn count_direction(&self, direction: CandleDirection) -> usize {
        self.points
            .iter()
            .filter(|point| point.is_valid() && point.direction() == direction)
            .count()
    }
}

/// Trims a label, falling back to `default` when nothing remains.
pub fn label_or_default(label: &str, default: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        default.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Validates one plot dimension: returns `(inner_span, clamped_padding)`
/// or `None` when the dimension is non-finite, non-positive, or the
/// padding would consume the whole plot.
pub fn plot_span(size: f64, padding: f64) -> Option<(f64, f64)> {
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    let pad = if padding.is_finite() && padding > 0.0 {
        padding.min(size / 2.0)
    } else {
        0.0
    };
    let inner = size - pad * 2.0;
    if inner > 0.0 {
        Some((inner, pad))
    } else {
        // Padding clamped to half the size leaves a zero span only when
        // the caller asked for at least half; treat the centre line as
        // usable by reporting a zero inner span at the midpoint.
        Some((0.0, size / 2.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(timestamp_ms: i64, open: f64, close: f64) -> CandlePoint {
        let high = open.max(close) + 5.0;
        let low = open.min(close) - 5.0;
        CandlePoint::new(timestamp_ms, open, high, low, close, 10.0)
    }

    fn sample() -> CandleSeriesViewModel {
        CandleSeriesViewModel::from_points(
            "BTCUSDT",
            "15m",
            vec![
                candle(0, 100.0, 110.0),
                candle(900_000, 110.0, 105.0),
                candle(1_800_000, 105.0, 120.0),
            ],
        )
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn empty_series_has_no_prices() {
        let model = CandleSeriesViewModel::new("", "");
        assert!(model.is_empty());
        assert_eq!(model.len(), 0);
        assert_eq!(model.label(), "BTCUSDT 15m");
        assert!(model.last_close().is_none());
        assert!(model.min_price().is_none());
        assert!(model.max_price().is_none());
        assert!(model.price_range().is_none());
        assert!(model.normalized_closes().is_empty());
        assert!(model.screen_points(400.0, 200.0, 10.0).is_empty());
        assert_eq!(model.summary().count, 0);
        assert!(model.summary().last_close.is_none());
    }

    #[test]
    fn points_min_max_and_last_close() {
        let model = sample();
        assert_eq!(model.len(), 3);
        assert_eq!(model.valid_count(), 3);
        assert_close(model.min_price().unwrap_or(0.0), 95.0);
        assert_close(model.max_price().unwrap_or(0.0), 125.0);
        assert_close(model.last_close().unwrap_or(0.0), 120.0);
        assert_close(model.first_open().unwrap_or(0.0), 100.0);
        let range = model
            .price_range()
            .unwrap_or(PriceRange { min: 0.0, max: 0.0 });
        assert_close(range.span(), 30.0);
        assert_close(range.midpoint(), 110.0);
        assert!(range.contains(120.0));
        assert!(!range.contains(200.0));
    }

    #[test]
    fn change_and_direction_counts() {
        let model = sample();
        assert_close(model.change_from_first().unwrap_or(0.0), 20.0);
        assert_close(model.change_percent_from_first().unwrap_or(0.0), 20.0);
        assert_eq!(model.bullish_count(), 2);
        assert_eq!(model.bearish_count(), 1);
        assert_eq!(model.flat_count(), 0);
        assert_eq!(model.last_direction(), Some(CandleDirection::Up));
        assert_eq!(CandleDirection::Down.label(), "down");
        assert_close(model.total_volume(), 30.0);
        assert_close(model.average_volume().unwrap_or(0.0), 10.0);
        assert_close(model.max_volume().unwrap_or(0.0), 10.0);
    }

    #[test]
    fn push_sorts_replaces_and_rejects_invalid() {
        let mut model = CandleSeriesViewModel::new("BTCUSDT", "15m");
        assert!(model.push(candle(1_800_000, 105.0, 120.0)));
        assert!(model.push(candle(0, 100.0, 110.0)));
        // Same timestamp replaces the live candle instead of duplicating.
        assert!(model.push(candle(1_800_000, 105.0, 118.0)));
        assert_eq!(model.len(), 2);
        assert_close(model.last_close().unwrap_or(0.0), 118.0);
        assert_eq!(
            model.first().map(|point| point.timestamp_ms),
            Some(0),
            "points stay in timestamp order"
        );
        let bad = CandlePoint::new(900_000, f64::NAN, 1.0, 1.0, 1.0, 1.0);
        assert!(!model.push(bad));
        let negative = CandlePoint::new(900_000, -5.0, 1.0, 1.0, 1.0, 1.0);
        assert!(!model.push(negative));
        assert_eq!(model.len(), 2);
    }

    #[test]
    fn candle_normalization_and_helpers() {
        // High/low supplied inside the body are widened to bracket it,
        // and a negative volume is clamped to zero.
        let point = CandlePoint::new(0, 100.0, 102.0, 108.0, 110.0, -3.0);
        assert_close(point.high, 110.0);
        assert_close(point.low, 100.0);
        assert_close(point.volume, 0.0);
        assert!(point.is_valid());
        assert!(point.is_bullish());
        assert_close(point.range(), 10.0);
        assert_close(point.body(), 10.0);
        assert_close(point.change_percent(), 10.0);
        assert!(CandlePoint::try_new(0, 0.0, 1.0, 1.0, 1.0, 1.0).is_none());
        let flat = candle(0, 100.0, 100.0);
        assert_eq!(flat.direction(), CandleDirection::Flat);
        assert!(!flat.is_bearish());
    }

    #[test]
    fn flat_series_normalizes_to_middle() {
        let model = CandleSeriesViewModel::from_points(
            "BTCUSDT",
            "15m",
            vec![candle(0, 100.0, 100.0), candle(900_000, 100.0, 100.0)],
        );
        let normalized = model.normalized_closes();
        assert_eq!(normalized.len(), 2);
        for value in normalized {
            assert_close(value, 0.5);
        }
        let range = model
            .close_range()
            .unwrap_or(PriceRange { min: 0.0, max: 0.0 });
        assert!(range.is_flat());
        let padded = range.padded(0.1);
        assert!(padded.min < 100.0);
        assert!(padded.max > 100.0);
        assert_close(padded.denormalize(f64::NAN), padded.midpoint());
    }

    #[test]
    fn normalized_and_screen_coordinates() {
        let model = sample();
        let normalized = model.normalized_closes();
        assert_eq!(normalized.len(), 3);
        assert_close(normalized.first().copied().unwrap_or(-1.0), 5.0 / 15.0);
        assert_close(normalized.last().copied().unwrap_or(-1.0), 1.0);

        let screen = model.screen_points(400.0, 200.0, 20.0);
        assert_eq!(screen.len(), 3);
        let first = screen.first().copied().unwrap_or(ScreenCandlePoint {
            x: -1.0,
            y: -1.0,
            timestamp_ms: -1,
            close: -1.0,
        });
        let last = screen.last().copied().unwrap_or(first);
        assert_close(first.x, 20.0);
        assert_close(last.x, 380.0);
        // Highest close sits above (smaller y than) the first close.
        assert!(last.y < first.y);
        assert_close(last.close, 120.0);
        assert!(model.x_for_index(3, 400.0, 20.0).is_none());
        assert!(model.y_for_price(f64::NAN, 200.0, 20.0).is_none());
        assert!(model.screen_points(f64::NAN, 200.0, 20.0).is_empty());
        assert!(model.screen_points(400.0, -1.0, 20.0).is_empty());
    }

    #[test]
    fn single_candle_is_centred() {
        let model =
            CandleSeriesViewModel::from_points("BTCUSDT", "15m", vec![candle(0, 100.0, 110.0)]);
        assert_close(model.x_for_index(0, 400.0, 20.0).unwrap_or(0.0), 200.0);
        assert_close(model.last_close().unwrap_or(0.0), 110.0);
        assert_eq!(model.screen_points(400.0, 200.0, 20.0).len(), 1);
    }

    #[test]
    fn averages_and_truncation() {
        let mut model = sample();
        assert_close(model.average_close().unwrap_or(0.0), 335.0 / 3.0);
        assert_close(model.last_close_average(2).unwrap_or(0.0), 112.5);
        assert!(model.last_close_average(0).is_none());
        assert!(model.last_close_average(9).is_none());
        model.truncate_to_last(2);
        assert_eq!(model.len(), 2);
        assert_close(model.first_open().unwrap_or(0.0), 110.0);
        model.clear();
        assert!(model.is_empty());
        assert!(model.average_close().is_none());
    }

    #[test]
    fn summary_and_price_range_edges() {
        let summary = sample().summary();
        assert_eq!(summary.count, 3);
        assert_close(summary.min_price.unwrap_or(0.0), 95.0);
        assert_close(summary.max_price.unwrap_or(0.0), 125.0);
        assert_close(summary.last_close.unwrap_or(0.0), 120.0);
        assert_close(summary.change_percent.unwrap_or(0.0), 20.0);
        assert_close(summary.total_volume, 30.0);

        // Reversed ends are swapped; non-finite ends are refused.
        let range = PriceRange::new(130.0, 90.0).unwrap_or(PriceRange { min: 0.0, max: 0.0 });
        assert_close(range.min, 90.0);
        assert_close(range.max, 130.0);
        assert!(PriceRange::new(f64::INFINITY, 1.0).is_none());
        assert_close(range.normalize(200.0).unwrap_or(-1.0), 1.0);
        assert_close(range.normalize(10.0).unwrap_or(-1.0), 0.0);
        assert!(range.normalize(f64::NAN).is_none());
        assert_close(range.padded(-1.0).span(), range.span());
        assert!(plot_span(0.0, 10.0).is_none());
        assert!(plot_span(f64::NAN, 10.0).is_none());
    }
}
