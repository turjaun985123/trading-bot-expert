//! Signal markers model for moving-average crossover events.
//!
//! Pure, standalone logic for the GUI chart: it turns crossover events
//! (bar index, side, price) into render-ready markers, and can also detect
//! crossovers directly from fast/slow moving-average series. The owner's
//! first strategy is a fast 9 / slow 21 MA crossover on 15-minute bars,
//! but nothing here is tied to a symbol, timeframe, or data source.
//!
//! No network, file I/O, orders, or profitability claims live in this
//! module; it only models where markers sit on a chart. Invalid input
//! (empty, mismatched, non-finite, or non-positive prices) is filtered
//! or reported, never panicked on.

use std::fmt;

/// Default fast moving-average period for the first strategy.
pub const DEFAULT_FAST_PERIOD: usize = 9;
/// Default slow moving-average period for the first strategy.
pub const DEFAULT_SLOW_PERIOD: usize = 21;
/// Default number of decimal places shown in marker price labels.
pub const DEFAULT_PRICE_DECIMALS: u8 = 2;
/// Maximum decimal places allowed in marker price labels.
pub const MAX_PRICE_DECIMALS: u8 = 8;

/// Which side of a crossover a signal represents.
///
/// A bullish crossover (fast MA crossing above the slow MA) is a buy
/// marker; a bearish crossover (fast crossing below slow) is a sell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum SignalSide {
    /// Fast MA crossed above the slow MA.
    #[default]
    Buy,
    /// Fast MA crossed below the slow MA.
    Sell,
}

impl SignalSide {
    /// The opposite side.
    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }

    /// Uppercase label, e.g. `"BUY"`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Buy => "BUY",
            Self::Sell => "SELL",
        }
    }

    /// Single-letter label, e.g. `"B"`.
    #[must_use]
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Buy => "B",
            Self::Sell => "S",
        }
    }

    /// Triangular glyph pointing in the signal direction.
    #[must_use]
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Buy => "\u{25b2}",
            Self::Sell => "\u{25bc}",
        }
    }

    /// ASCII-only glyph for fonts without geometric shapes.
    #[must_use]
    pub fn ascii_glyph(self) -> &'static str {
        match self {
            Self::Buy => "^",
            Self::Sell => "v",
        }
    }

    /// Whether this is a buy signal.
    #[must_use]
    pub fn is_buy(self) -> bool {
        matches!(self, Self::Buy)
    }

    /// Whether this is a sell signal.
    #[must_use]
    pub fn is_sell(self) -> bool {
        matches!(self, Self::Sell)
    }

    /// Where the marker is drawn relative to the price bar.
    ///
    /// Buys sit below the bar so they do not cover the price action
    /// they point up at; sells sit above it.
    #[must_use]
    pub fn placement(self) -> MarkerPlacement {
        match self {
            Self::Buy => MarkerPlacement::Below,
            Self::Sell => MarkerPlacement::Above,
        }
    }

    /// Direction sign: `+1.0` for buy, `-1.0` for sell.
    #[must_use]
    pub fn sign(self) -> f64 {
        match self {
            Self::Buy => 1.0,
            Self::Sell => -1.0,
        }
    }
}

/// Vertical placement of a marker relative to its price bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum MarkerPlacement {
    /// Drawn above the bar.
    Above,
    /// Drawn below the bar.
    #[default]
    Below,
}

impl MarkerPlacement {
    /// Lowercase label, e.g. `"below"`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Above => "above",
            Self::Below => "below",
        }
    }

    /// Screen-space vertical offset sign.
    ///
    /// Chart y grows downward, so an above-bar marker offsets by
    /// `-1.0` and a below-bar marker by `+1.0`, scaled by the caller.
    #[must_use]
    pub fn offset_sign(self) -> f64 {
        match self {
            Self::Above => -1.0,
            Self::Below => 1.0,
        }
    }
}

/// Why a crossover event cannot become a marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerError {
    /// Price was NaN or infinite at the given bar index.
    NonFinitePrice {
        /// Bar index of the offending event.
        index: usize,
    },
    /// Price was zero or negative at the given bar index.
    NonPositivePrice {
        /// Bar index of the offending event.
        index: usize,
    },
    /// A supplied moving-average value was NaN or infinite.
    NonFiniteAverage {
        /// Bar index of the offending event.
        index: usize,
    },
    /// A supplied timestamp was negative.
    NegativeTimestamp {
        /// Bar index of the offending event.
        index: usize,
    },
}

impl fmt::Display for MarkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinitePrice { index } => {
                write!(f, "non-finite price at bar {index}")
            }
            Self::NonPositivePrice { index } => {
                write!(f, "non-positive price at bar {index}")
            }
            Self::NonFiniteAverage { index } => {
                write!(f, "non-finite moving average at bar {index}")
            }
            Self::NegativeTimestamp { index } => {
                write!(f, "negative timestamp at bar {index}")
            }
        }
    }
}

impl std::error::Error for MarkerError {}

/// One moving-average crossover: where it happened, which way, and the
/// price at that bar. This is the input shape strategies produce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossoverEvent {
    /// Zero-based bar index within the charted series.
    pub index: usize,
    /// Buy for a bullish cross, sell for a bearish cross.
    pub side: SignalSide,
    /// Price at the crossover bar (typically the close).
    pub price: f64,
    /// Fast MA value at the crossover bar, if known.
    pub fast_value: Option<f64>,
    /// Slow MA value at the crossover bar, if known.
    pub slow_value: Option<f64>,
    /// Bar open time in milliseconds since the Unix epoch, if known.
    pub timestamp_ms: Option<i64>,
}

impl CrossoverEvent {
    /// Creates an event with only the essential fields set.
    #[must_use]
    pub fn new(index: usize, side: SignalSide, price: f64) -> Self {
        Self {
            index,
            side,
            price,
            fast_value: None,
            slow_value: None,
            timestamp_ms: None,
        }
    }

    /// Returns a copy carrying the fast/slow MA values at the cross.
    #[must_use]
    pub fn with_averages(mut self, fast_value: f64, slow_value: f64) -> Self {
        self.fast_value = Some(fast_value);
        self.slow_value = Some(slow_value);
        self
    }

    /// Returns a copy carrying the bar timestamp.
    #[must_use]
    pub fn with_timestamp_ms(mut self, timestamp_ms: i64) -> Self {
        self.timestamp_ms = Some(timestamp_ms);
        self
    }

    /// Checks the event can be drawn: finite positive price, finite
    /// averages when present, non-negative timestamp when present.
    pub fn validate(&self) -> Result<(), MarkerError> {
        if !self.price.is_finite() {
            return Err(MarkerError::NonFinitePrice { index: self.index });
        }
        if self.price <= 0.0 {
            return Err(MarkerError::NonPositivePrice { index: self.index });
        }
        let bad_average = [self.fast_value, self.slow_value]
            .into_iter()
            .flatten()
            .any(|value| !value.is_finite());
        if bad_average {
            return Err(MarkerError::NonFiniteAverage { index: self.index });
        }
        if matches!(self.timestamp_ms, Some(ts) if ts < 0) {
            return Err(MarkerError::NegativeTimestamp { index: self.index });
        }
        Ok(())
    }

    /// Whether [`Self::validate`] passes.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Fast minus slow MA at the cross, when both are known and finite.
    #[must_use]
    pub fn spread(&self) -> Option<f64> {
        match (self.fast_value, self.slow_value) {
            (Some(fast), Some(slow)) if fast.is_finite() && slow.is_finite() => Some(fast - slow),
            _ => None,
        }
    }
}

/// A render-ready marker derived from a [`CrossoverEvent`].
#[derive(Debug, Clone, PartialEq)]
pub struct SignalMarker {
    /// Zero-based bar index the marker anchors to.
    pub index: usize,
    /// Buy or sell.
    pub side: SignalSide,
    /// Price the marker anchors to.
    pub price: f64,
    /// Above/below placement derived from the side.
    pub placement: MarkerPlacement,
    /// Preformatted label, e.g. `"BUY @ 67250.50"` or `"B"`.
    pub label: String,
    /// Bar timestamp copied from the event, if any.
    pub timestamp_ms: Option<i64>,
    /// Position within its marker collection, starting at zero.
    pub sequence: usize,
}

impl SignalMarker {
    /// Builds a marker from an event, formatting its label per config.
    #[must_use]
    pub fn from_event(event: &CrossoverEvent, sequence: usize, config: MarkerConfig) -> Self {
        let config = config.sanitized();
        Self {
            index: event.index,
            side: event.side,
            price: event.price,
            placement: event.side.placement(),
            label: marker_label(event.side, event.price, config),
            timestamp_ms: event.timestamp_ms,
            sequence,
        }
    }

    /// Whether this is a buy marker.
    #[must_use]
    pub fn is_buy(&self) -> bool {
        self.side.is_buy()
    }

    /// Whether this is a sell marker.
    #[must_use]
    pub fn is_sell(&self) -> bool {
        self.side.is_sell()
    }

    /// Absolute distance in bars from another bar index.
    #[must_use]
    pub fn distance_to(&self, index: usize) -> usize {
        self.index.abs_diff(index)
    }
}

impl From<CrossoverEvent> for SignalMarker {
    fn from(event: CrossoverEvent) -> Self {
        Self::from_event(&event, 0, MarkerConfig::default())
    }
}

/// How markers are selected and labelled when built from events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkerConfig {
    /// Minimum bar gap between kept markers; `0` or `1` keeps all.
    /// Suppresses clusters of whipsaw crosses crowding the chart.
    pub min_spacing: usize,
    /// Maximum markers kept, retaining the most recent; `0` is unlimited.
    pub max_markers: usize,
    /// Decimal places in price labels, clamped to [`MAX_PRICE_DECIMALS`].
    pub price_decimals: u8,
    /// Full `"BUY @ price"` labels when true, single-letter when false.
    pub show_labels: bool,
    /// Keep only the first event when several share one bar index.
    pub dedupe_same_index: bool,
}

impl Default for MarkerConfig {
    fn default() -> Self {
        Self {
            min_spacing: 0,
            max_markers: 0,
            price_decimals: DEFAULT_PRICE_DECIMALS,
            show_labels: true,
            dedupe_same_index: true,
        }
    }
}

impl MarkerConfig {
    /// The default configuration.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a copy with out-of-range fields clamped to safe values.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.price_decimals = self.price_decimals.min(MAX_PRICE_DECIMALS);
        self
    }

    /// Returns a copy with the given minimum bar spacing.
    #[must_use]
    pub fn with_min_spacing(mut self, min_spacing: usize) -> Self {
        self.min_spacing = min_spacing;
        self
    }

    /// Returns a copy keeping at most `max_markers` recent markers.
    #[must_use]
    pub fn with_max_markers(mut self, max_markers: usize) -> Self {
        self.max_markers = max_markers;
        self
    }

    /// Returns a copy with the given label decimal places.
    #[must_use]
    pub fn with_price_decimals(mut self, price_decimals: u8) -> Self {
        self.price_decimals = price_decimals;
        self.sanitized()
    }
}

/// Aggregate counts and extents over a marker collection.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MarkerSummary {
    /// Total markers.
    pub total: usize,
    /// Buy markers.
    pub buys: usize,
    /// Sell markers.
    pub sells: usize,
    /// Smallest bar index present, if any.
    pub first_index: Option<usize>,
    /// Largest bar index present, if any.
    pub last_index: Option<usize>,
    /// Lowest finite marker price, if any.
    pub min_price: Option<f64>,
    /// Highest finite marker price, if any.
    pub max_price: Option<f64>,
}

impl MarkerSummary {
    /// Whether the summary covers no markers.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// Fraction of markers that are buys, or `None` when empty.
    #[must_use]
    pub fn buy_ratio(&self) -> Option<f64> {
        if self.total == 0 {
            None
        } else {
            Some(self.buys as f64 / self.total as f64)
        }
    }
}

/// An ordered collection of signal markers for one chart.
///
/// Markers built through this type are sorted by bar index and carry
/// contiguous `sequence` numbers. The vector is public for rendering
/// code; query methods stay correct even if it is mutated directly.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SignalMarkers {
    /// The markers, in bar-index order when built via this type.
    pub markers: Vec<SignalMarker>,
}

impl SignalMarkers {
    /// An empty collection.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds markers from events, silently dropping invalid ones.
    ///
    /// Events are sorted by bar index (buys before sells on a tie),
    /// then dedupe, spacing, and the recency cap from `config` apply.
    #[must_use]
    pub fn from_events(events: &[CrossoverEvent], config: MarkerConfig) -> Self {
        let config = config.sanitized();
        let mut sorted: Vec<CrossoverEvent> =
            events.iter().copied().filter(|e| e.is_valid()).collect();
        sorted.sort_by_key(|event| (event.index, event.side));

        let mut markers: Vec<SignalMarker> = Vec::new();
        for event in &sorted {
            if let Some(last) = markers.last() {
                let same_index = last.index == event.index;
                if same_index && config.dedupe_same_index {
                    continue;
                }
                let gap = event.index.saturating_sub(last.index);
                if gap < config.min_spacing {
                    continue;
                }
            }
            let sequence = markers.len();
            markers.push(SignalMarker::from_event(event, sequence, config));
        }
        trim_to_recent(&mut markers, config.max_markers);
        Self { markers }
    }

    /// Like [`Self::from_events`], but reports the first invalid event
    /// instead of dropping it.
    pub fn try_from_events(
        events: &[CrossoverEvent],
        config: MarkerConfig,
    ) -> Result<Self, MarkerError> {
        for event in events {
            event.validate()?;
        }
        Ok(Self::from_events(events, config))
    }

    /// Detects crossovers in fast/slow MA series and builds markers
    /// anchored at the matching prices.
    #[must_use]
    pub fn from_ma_series(
        fast: &[f64],
        slow: &[f64],
        prices: &[f64],
        config: MarkerConfig,
    ) -> Self {
        let events = detect_crossovers(fast, slow, prices);
        Self::from_events(&events, config)
    }

    /// Number of markers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.markers.len()
    }

    /// Whether there are no markers.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.markers.is_empty()
    }

    /// Iterates markers in stored order.
    pub fn iter(&self) -> std::slice::Iter<'_, SignalMarker> {
        self.markers.iter()
    }

    /// The markers as a slice.
    #[must_use]
    pub fn as_slice(&self) -> &[SignalMarker] {
        &self.markers
    }

    /// Marker at a sequence position, if present.
    #[must_use]
    pub fn get(&self, sequence: usize) -> Option<&SignalMarker> {
        self.markers.get(sequence)
    }

    /// First stored marker, if any.
    #[must_use]
    pub fn first(&self) -> Option<&SignalMarker> {
        self.markers.first()
    }

    /// Last stored marker, if any.
    #[must_use]
    pub fn last(&self) -> Option<&SignalMarker> {
        self.markers.last()
    }

    /// Marker with the largest bar index, if any.
    #[must_use]
    pub fn latest(&self) -> Option<&SignalMarker> {
        self.markers.iter().max_by_key(|marker| marker.index)
    }

    /// Side of the latest marker, if any.
    #[must_use]
    pub fn last_side(&self) -> Option<SignalSide> {
        self.latest().map(|marker| marker.side)
    }

    /// Number of buy markers.
    #[must_use]
    pub fn buy_count(&self) -> usize {
        self.markers.iter().filter(|m| m.is_buy()).count()
    }

    /// Number of sell markers.
    #[must_use]
    pub fn sell_count(&self) -> usize {
        self.markers.iter().filter(|m| m.is_sell()).count()
    }

    /// Markers whose bar index lies in `start..=end`, in stored order.
    /// An inverted range yields nothing.
    #[must_use]
    pub fn in_range(&self, start: usize, end: usize) -> Vec<&SignalMarker> {
        if start > end {
            return Vec::new();
        }
        self.markers
            .iter()
            .filter(|marker| marker.index >= start && marker.index <= end)
            .collect()
    }

    /// Markers visible in a window of `count` bars starting at `start`.
    #[must_use]
    pub fn in_window(&self, start: usize, count: usize) -> Vec<&SignalMarker> {
        if count == 0 {
            return Vec::new();
        }
        let end = start.saturating_add(count - 1);
        self.in_range(start, end)
    }

    /// Markers anchored exactly at `index`.
    #[must_use]
    pub fn markers_at(&self, index: usize) -> Vec<&SignalMarker> {
        self.markers
            .iter()
            .filter(|marker| marker.index == index)
            .collect()
    }

    /// Marker closest to `index` in bars; ties go to the earlier bar.
    #[must_use]
    pub fn nearest(&self, index: usize) -> Option<&SignalMarker> {
        let mut best: Option<&SignalMarker> = None;
        for marker in &self.markers {
            let better = match best {
                None => true,
                Some(current) => {
                    let distance = marker.distance_to(index);
                    let best_distance = current.distance_to(index);
                    distance < best_distance
                        || (distance == best_distance && marker.index < current.index)
                }
            };
            if better {
                best = Some(marker);
            }
        }
        best
    }

    /// Whether buy/sell sides strictly alternate in stored order.
    /// Empty and single-marker collections count as alternating.
    #[must_use]
    pub fn is_alternating(&self) -> bool {
        self.markers
            .windows(2)
            .all(|pair| pair[0].side != pair[1].side)
    }

    /// `(min, max)` over finite marker prices, if any exist.
    #[must_use]
    pub fn price_range(&self) -> Option<(f64, f64)> {
        let mut range: Option<(f64, f64)> = None;
        for marker in &self.markers {
            if marker.price.is_finite() {
                range = Some(match range {
                    None => (marker.price, marker.price),
                    Some((low, high)) => (low.min(marker.price), high.max(marker.price)),
                });
            }
        }
        range
    }

    /// `(first, last)` bar index present, if any markers exist.
    #[must_use]
    pub fn index_range(&self) -> Option<(usize, usize)> {
        let first = self.markers.iter().map(|m| m.index).min()?;
        let last = self.markers.iter().map(|m| m.index).max()?;
        Some((first, last))
    }

    /// Aggregate counts and extents over the collection.
    #[must_use]
    pub fn summary(&self) -> MarkerSummary {
        let (min_price, max_price) = match self.price_range() {
            Some((low, high)) => (Some(low), Some(high)),
            None => (None, None),
        };
        let (first_index, last_index) = match self.index_range() {
            Some((first, last)) => (Some(first), Some(last)),
            None => (None, None),
        };
        MarkerSummary {
            total: self.len(),
            buys: self.buy_count(),
            sells: self.sell_count(),
            first_index,
            last_index,
            min_price,
            max_price,
        }
    }

    /// Inserts one event as a marker, keeping bar-index order.
    ///
    /// Returns `false` without changing anything when the event is
    /// invalid, duplicates an existing index under dedupe, violates
    /// the spacing rule against a neighbour, or is immediately
    /// trimmed away by the recency cap.
    pub fn add_event(&mut self, event: &CrossoverEvent, config: MarkerConfig) -> bool {
        let config = config.sanitized();
        if !event.is_valid() {
            return false;
        }
        let position = self
            .markers
            .partition_point(|marker| marker.index < event.index);
        let neighbours = [
            position.checked_sub(1).and_then(|i| self.markers.get(i)),
            self.markers.get(position),
        ];
        for neighbour in neighbours.into_iter().flatten() {
            if neighbour.index == event.index && config.dedupe_same_index {
                return false;
            }
            if neighbour.distance_to(event.index) < config.min_spacing {
                return false;
            }
        }
        self.markers
            .insert(position, SignalMarker::from_event(event, position, config));
        trim_to_recent(&mut self.markers, config.max_markers);
        resequence(&mut self.markers);
        self.markers
            .iter()
            .any(|m| m.index == event.index && m.side == event.side)
    }

    /// Drops markers outside `start..=end`; an inverted range clears all.
    pub fn retain_range(&mut self, start: usize, end: usize) {
        self.markers
            .retain(|marker| start <= end && marker.index >= start && marker.index <= end);
        resequence(&mut self.markers);
    }

    /// Removes every marker.
    pub fn clear(&mut self) {
        self.markers.clear();
    }
}

/// Keeps only the most recent `max_markers` markers (`0` = unlimited)
/// and renumbers sequences.
pub fn trim_to_recent(markers: &mut Vec<SignalMarker>, max_markers: usize) {
    if max_markers > 0 && markers.len() > max_markers {
        let excess = markers.len() - max_markers;
        markers.drain(..excess);
    }
    resequence(markers);
}

/// Renumbers marker sequences to `0, 1, 2, ...` in stored order.
pub fn resequence(markers: &mut [SignalMarker]) {
    for (sequence, marker) in markers.iter_mut().enumerate() {
        marker.sequence = sequence;
    }
}

/// Detects MA crossovers from fast/slow series anchored at `prices`.
///
/// Only the shortest input length is examined. A buy is emitted when
/// `fast - slow` moves from `<= 0` to `> 0`, a sell when it moves from
/// `>= 0` to `< 0`. Non-finite MA values reset the comparison so a
/// data gap cannot fabricate a cross; bars with invalid prices update
/// the comparison but emit no event.
#[must_use]
pub fn detect_crossovers(fast: &[f64], slow: &[f64], prices: &[f64]) -> Vec<CrossoverEvent> {
    let count = fast.len().min(slow.len()).min(prices.len());
    let mut events = Vec::new();
    let mut previous_diff: Option<f64> = None;
    for index in 0..count {
        let diff = fast[index] - slow[index];
        if !diff.is_finite() {
            previous_diff = None;
            continue;
        }
        if let Some(previous) = previous_diff {
            let side = if previous <= 0.0 && diff > 0.0 {
                Some(SignalSide::Buy)
            } else if previous >= 0.0 && diff < 0.0 {
                Some(SignalSide::Sell)
            } else {
                None
            };
            if let Some(side) = side {
                let event = CrossoverEvent::new(index, side, prices[index])
                    .with_averages(fast[index], slow[index]);
                if event.is_valid() {
                    events.push(event);
                }
            }
        }
        previous_diff = Some(diff);
    }
    events
}

/// Convenience wrapper around [`SignalMarkers::from_events`].
#[must_use]
pub fn markers_from_events(events: &[CrossoverEvent], config: MarkerConfig) -> SignalMarkers {
    SignalMarkers::from_events(events, config)
}

/// Formats a price with clamped decimals; non-finite becomes `"n/a"`.
#[must_use]
pub fn format_price(price: f64, decimals: u8) -> String {
    if !price.is_finite() {
        return "n/a".to_string();
    }
    let precision = usize::from(decimals.min(MAX_PRICE_DECIMALS));
    format!("{price:.precision$}")
}

/// Builds a marker label from side and price under `config`.
#[must_use]
pub fn marker_label(side: SignalSide, price: f64, config: MarkerConfig) -> String {
    let config = config.sanitized();
    if config.show_labels {
        format!(
            "{} @ {}",
            side.label(),
            format_price(price, config.price_decimals)
        )
    } else {
        side.short_label().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn event(index: usize, side: SignalSide, price: f64) -> CrossoverEvent {
        CrossoverEvent::new(index, side, price)
    }

    #[test]
    fn detects_bullish_then_bearish_cross() {
        let fast = [1.0, 1.0, 3.0, 3.0, 1.0];
        let slow = [2.0, 2.0, 2.0, 2.0, 2.0];
        let prices = [100.0, 101.0, 102.0, 103.0, 104.0];
        let events = detect_crossovers(&fast, &slow, &prices);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].index, 2);
        assert_eq!(events[0].side, SignalSide::Buy);
        assert!(approx(events[0].price, 102.0));
        assert!(approx(events[0].spread().unwrap_or(0.0), 1.0));
        assert_eq!(events[1].index, 4);
        assert_eq!(events[1].side, SignalSide::Sell);
    }

    #[test]
    fn flat_and_short_series_produce_no_cross() {
        assert!(detect_crossovers(&[], &[], &[]).is_empty());
        assert!(detect_crossovers(&[1.0], &[2.0], &[100.0]).is_empty());
        let flat = detect_crossovers(&[2.0, 2.0, 2.0], &[2.0, 2.0, 2.0], &[1.0, 1.0, 1.0]);
        assert!(flat.is_empty());
        // Mismatched lengths only examine the shortest input.
        let short = detect_crossovers(&[1.0, 3.0, 9.0], &[2.0, 2.0], &[10.0, 11.0, 12.0]);
        assert_eq!(short.len(), 1);
        assert_eq!(short[0].index, 1);
    }

    #[test]
    fn nan_gap_does_not_fabricate_a_cross() {
        let fast = [1.0, f64::NAN, 3.0, 3.0];
        let slow = [2.0, 2.0, 2.0, 2.0];
        let prices = [100.0, 100.0, 100.0, 100.0];
        assert!(detect_crossovers(&fast, &slow, &prices).is_empty());
    }

    #[test]
    fn invalid_events_are_filtered_and_reported() {
        let events = [
            event(0, SignalSide::Buy, f64::NAN),
            event(1, SignalSide::Buy, -5.0),
            event(2, SignalSide::Sell, 50.0),
        ];
        let markers = SignalMarkers::from_events(&events, MarkerConfig::default());
        assert_eq!(markers.len(), 1);
        assert_eq!(markers.first().map(|m| m.index), Some(2));
        let error = SignalMarkers::try_from_events(&events, MarkerConfig::default());
        assert_eq!(error, Err(MarkerError::NonFinitePrice { index: 0 }));
        assert!(!event(3, SignalSide::Buy, 0.0).is_valid());
        assert_eq!(
            event(3, SignalSide::Buy, 10.0)
                .with_timestamp_ms(-1)
                .validate(),
            Err(MarkerError::NegativeTimestamp { index: 3 })
        );
    }

    #[test]
    fn sorting_dedupe_spacing_and_recency_cap() {
        let events = [
            event(10, SignalSide::Sell, 110.0),
            event(2, SignalSide::Buy, 102.0),
            event(2, SignalSide::Sell, 102.0),
            event(4, SignalSide::Sell, 104.0),
            event(20, SignalSide::Buy, 120.0),
        ];
        let config = MarkerConfig::default().with_min_spacing(5);
        let markers = SignalMarkers::from_events(&events, config);
        let indices: Vec<usize> = markers.iter().map(|m| m.index).collect();
        assert_eq!(indices, vec![2, 10, 20]);
        assert_eq!(markers.get(1).map(|m| m.sequence), Some(1));

        let capped =
            SignalMarkers::from_events(&events, MarkerConfig::default().with_max_markers(2));
        let capped_indices: Vec<usize> = capped.iter().map(|m| m.index).collect();
        assert_eq!(capped_indices, vec![10, 20]);
        assert_eq!(capped.first().map(|m| m.sequence), Some(0));
    }

    #[test]
    fn labels_placement_and_formatting() {
        let buy = SignalMarker::from(event(7, SignalSide::Buy, 67250.5));
        assert_eq!(buy.label, "BUY @ 67250.50");
        assert_eq!(buy.placement, MarkerPlacement::Below);
        assert!(buy.is_buy());
        assert_eq!(SignalSide::Sell.placement(), MarkerPlacement::Above);
        assert_eq!(SignalSide::Buy.opposite(), SignalSide::Sell);
        assert!(approx(MarkerPlacement::Above.offset_sign(), -1.0));
        assert_eq!(format_price(f64::INFINITY, 2), "n/a");
        assert_eq!(format_price(1.5, 200), "1.50000000");
        let compact = MarkerConfig {
            show_labels: false,
            ..MarkerConfig::default()
        };
        assert_eq!(marker_label(SignalSide::Sell, 10.0, compact), "S");
    }

    #[test]
    fn queries_counts_ranges_and_nearest() {
        let events = [
            event(2, SignalSide::Buy, 100.0),
            event(6, SignalSide::Sell, 120.0),
            event(12, SignalSide::Buy, 90.0),
        ];
        let markers = markers_from_events(&events, MarkerConfig::default());
        assert_eq!(markers.len(), 3);
        assert!(!markers.is_empty());
        assert_eq!(markers.buy_count(), 2);
        assert_eq!(markers.sell_count(), 1);
        assert!(markers.is_alternating());
        assert_eq!(markers.last_side(), Some(SignalSide::Buy));
        assert_eq!(markers.in_range(2, 6).len(), 2);
        assert!(markers.in_range(6, 2).is_empty());
        assert_eq!(markers.in_window(6, 7).len(), 2);
        assert!(markers.in_window(6, 0).is_empty());
        assert_eq!(markers.markers_at(6).len(), 1);
        // Tie between bars 2 and 6 at query 4 goes to the earlier bar.
        assert_eq!(markers.nearest(4).map(|m| m.index), Some(2));
        let (low, high) = markers.price_range().unwrap_or((0.0, 0.0));
        assert!(approx(low, 90.0));
        assert!(approx(high, 120.0));
        assert_eq!(markers.index_range(), Some((2, 12)));
    }

    #[test]
    fn summary_and_empty_collection() {
        let empty = SignalMarkers::new();
        assert!(empty.is_empty());
        assert_eq!(empty.latest(), None);
        assert_eq!(empty.nearest(0), None);
        assert_eq!(empty.price_range(), None);
        let summary = empty.summary();
        assert!(summary.is_empty());
        assert_eq!(summary.buy_ratio(), None);

        let markers = SignalMarkers::from_ma_series(
            &[1.0, 3.0, 1.0],
            &[2.0, 2.0, 2.0],
            &[100.0, 110.0, 95.0],
            MarkerConfig::default(),
        );
        let summary = markers.summary();
        assert_eq!(summary.total, 2);
        assert_eq!(summary.buys, 1);
        assert_eq!(summary.sells, 1);
        assert_eq!(summary.first_index, Some(1));
        assert_eq!(summary.last_index, Some(2));
        assert!(approx(summary.buy_ratio().unwrap_or(0.0), 0.5));
    }

    #[test]
    fn add_event_and_retain_range() {
        let mut markers = SignalMarkers::new();
        let config = MarkerConfig::default().with_min_spacing(3);
        assert!(markers.add_event(&event(10, SignalSide::Buy, 100.0), config));
        assert!(!markers.add_event(&event(11, SignalSide::Sell, 101.0), config));
        assert!(!markers.add_event(&event(10, SignalSide::Sell, 100.0), config));
        assert!(!markers.add_event(&event(20, SignalSide::Sell, f64::NAN), config));
        assert!(markers.add_event(&event(4, SignalSide::Sell, 95.0), config));
        let indices: Vec<usize> = markers.iter().map(|m| m.index).collect();
        assert_eq!(indices, vec![4, 10]);
        markers.retain_range(5, 20);
        assert_eq!(markers.len(), 1);
        assert_eq!(markers.first().map(|m| m.sequence), Some(0));
        markers.clear();
        assert!(markers.is_empty());
    }

    #[test]
    fn config_sanitizing_and_error_display() {
        let config = MarkerConfig::default().with_price_decimals(99);
        assert_eq!(config.price_decimals, MAX_PRICE_DECIMALS);
        assert_eq!(MarkerConfig::new(), MarkerConfig::default());
        let message = MarkerError::NonPositivePrice { index: 9 }.to_string();
        assert_eq!(message, "non-positive price at bar 9");
    }
}
