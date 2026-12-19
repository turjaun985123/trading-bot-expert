//! Chart series view-model with min/max scaling.
//!
//! This module is deliberately market-agnostic and rendering-agnostic: it
//! turns plain `(x, y)` data points (for example time versus price) into
//! bounds, normalized coordinates, screen coordinates, axis ticks, and
//! summary statistics that any GUI backend can draw. It performs no I/O,
//! holds no credentials, and makes no claims about future prices.
//!
//! Non-finite values (`NaN`, infinities) are rejected or ignored rather
//! than propagated, and empty or flat (constant-value) series are handled
//! without panicking or dividing by zero.

/// A single data point in chart space.
///
/// `x` is typically a timestamp or index and `y` is typically a value such
/// as a price, but both axes are treated as plain numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartPoint {
    /// Horizontal coordinate in data space.
    pub x: f64,
    /// Vertical coordinate in data space.
    pub y: f64,
}

impl ChartPoint {
    /// Creates a point. Non-finite coordinates are stored as given but are
    /// ignored by bounds, scaling, and statistics helpers.
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Returns `true` when both coordinates are finite.
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// A point in screen (pixel) space, origin at the top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    /// Horizontal pixel coordinate, increasing to the right.
    pub x: f64,
    /// Vertical pixel coordinate, increasing downward.
    pub y: f64,
}

impl ScreenPoint {
    /// Creates a screen point.
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Summary statistics for one series, computed over finite points only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesStats {
    /// Number of finite points included.
    pub count: usize,
    /// Smallest `x` value.
    pub min_x: f64,
    /// Largest `x` value.
    pub max_x: f64,
    /// Smallest `y` value.
    pub min_y: f64,
    /// Largest `y` value.
    pub max_y: f64,
    /// Arithmetic mean of `y` values.
    pub mean_y: f64,
    /// `y` of the first finite point, in insertion order.
    pub first_y: f64,
    /// `y` of the last finite point, in insertion order.
    pub last_y: f64,
    /// `last_y - first_y`.
    pub change: f64,
    /// Percentage change from `first_y` to `last_y`, or `None` when
    /// `first_y` is zero.
    pub change_percent: Option<f64>,
}

/// Axis-aligned bounds in data space, with `min <= max` on both axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartBounds {
    /// Smallest `x` covered.
    pub min_x: f64,
    /// Largest `x` covered.
    pub max_x: f64,
    /// Smallest `y` covered.
    pub min_y: f64,
    /// Largest `y` covered.
    pub max_y: f64,
}

impl ChartBounds {
    /// Creates bounds, swapping endpoints as needed so `min <= max`.
    ///
    /// Returns `None` if any endpoint is non-finite.
    pub fn new(min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Option<Self> {
        if !(min_x.is_finite() && max_x.is_finite() && min_y.is_finite() && max_y.is_finite()) {
            return None;
        }
        Some(Self {
            min_x: min_x.min(max_x),
            max_x: min_x.max(max_x),
            min_y: min_y.min(max_y),
            max_y: min_y.max(max_y),
        })
    }

    /// Computes the tight bounds around the finite points in `points`.
    ///
    /// Returns `None` when there are no finite points.
    pub fn from_points(points: &[ChartPoint]) -> Option<Self> {
        let mut bounds: Option<Self> = None;
        for point in points.iter().filter(|point| point.is_finite()) {
            bounds = Some(match bounds {
                None => Self {
                    min_x: point.x,
                    max_x: point.x,
                    min_y: point.y,
                    max_y: point.y,
                },
                Some(current) => Self {
                    min_x: current.min_x.min(point.x),
                    max_x: current.max_x.max(point.x),
                    min_y: current.min_y.min(point.y),
                    max_y: current.max_y.max(point.y),
                },
            });
        }
        bounds
    }

    /// Horizontal span (`max_x - min_x`); zero for a single `x` value.
    pub fn width(&self) -> f64 {
        self.max_x - self.min_x
    }

    /// Vertical span (`max_y - min_y`); zero for a flat series.
    pub fn height(&self) -> f64 {
        self.max_y - self.min_y
    }

    /// Midpoint of the horizontal span.
    pub fn center_x(&self) -> f64 {
        self.min_x + self.width() / 2.0
    }

    /// Midpoint of the vertical span.
    pub fn center_y(&self) -> f64 {
        self.min_y + self.height() / 2.0
    }

    /// Returns `true` when `point` lies inside or on the edge of the bounds.
    pub fn contains(&self, point: ChartPoint) -> bool {
        point.is_finite()
            && point.x >= self.min_x
            && point.x <= self.max_x
            && point.y >= self.min_y
            && point.y <= self.max_y
    }

    /// Smallest bounds covering both `self` and `other`.
    pub fn merge(&self, other: &Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            max_x: self.max_x.max(other.max_x),
            min_y: self.min_y.min(other.min_y),
            max_y: self.max_y.max(other.max_y),
        }
    }

    /// Grows the bounds by a fraction of each span on every side.
    ///
    /// Fractions are sanitized: non-finite or negative values count as
    /// zero. A flat axis (zero span) with a positive fraction is expanded
    /// around its center so the series does not sit on an edge; for a
    /// center of zero the pad equals the fraction itself.
    pub fn expanded(&self, x_fraction: f64, y_fraction: f64) -> Self {
        let x_pad = axis_pad(self.min_x, self.max_x, sanitize_fraction(x_fraction));
        let y_pad = axis_pad(self.min_y, self.max_y, sanitize_fraction(y_fraction));
        Self {
            min_x: self.min_x - x_pad,
            max_x: self.max_x + x_pad,
            min_y: self.min_y - y_pad,
            max_y: self.max_y + y_pad,
        }
    }
}

/// One named, toggleable series of points.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSeries {
    /// Human-readable label, for example a symbol or indicator name.
    pub label: String,
    /// Points in insertion (usually chronological) order.
    pub points: Vec<ChartPoint>,
    /// Whether the series participates in combined bounds and drawing.
    pub visible: bool,
}

impl ChartSeries {
    /// Creates an empty, visible series with the given label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            points: Vec::new(),
            visible: true,
        }
    }

    /// Creates a visible series from existing points, dropping non-finite
    /// ones.
    pub fn with_points(label: impl Into<String>, points: Vec<ChartPoint>) -> Self {
        let mut series = Self::new(label);
        series.points = points
            .into_iter()
            .filter(|point| point.is_finite())
            .collect();
        series
    }

    /// Appends a point. Returns `false` (and stores nothing) when either
    /// coordinate is non-finite.
    pub fn push(&mut self, point: ChartPoint) -> bool {
        if !point.is_finite() {
            return false;
        }
        self.points.push(point);
        true
    }

    /// Number of stored points.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Returns `true` when the series holds no points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Removes all points, keeping the label and visibility.
    pub fn clear(&mut self) {
        self.points.clear();
    }

    /// Tight bounds around this series, or `None` when it has no finite
    /// points.
    pub fn bounds(&self) -> Option<ChartBounds> {
        ChartBounds::from_points(&self.points)
    }

    /// Summary statistics, or `None` when the series has no finite points.
    pub fn stats(&self) -> Option<SeriesStats> {
        let mut count: usize = 0;
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut mean_y = 0.0_f64;
        let mut first_y = 0.0_f64;
        let mut last_y = 0.0_f64;

        for point in self.points.iter().filter(|point| point.is_finite()) {
            if count == 0 {
                first_y = point.y;
            }
            count = count.saturating_add(1);
            min_x = min_x.min(point.x);
            max_x = max_x.max(point.x);
            min_y = min_y.min(point.y);
            max_y = max_y.max(point.y);
            // Incremental mean: avoids overflow from summing large values.
            mean_y += (point.y - mean_y) / count as f64;
            last_y = point.y;
        }

        if count == 0 {
            return None;
        }
        let change = last_y - first_y;
        let change_percent = if first_y != 0.0 {
            Some(change / first_y * 100.0)
        } else {
            None
        };
        Some(SeriesStats {
            count,
            min_x,
            max_x,
            min_y,
            max_y,
            mean_y,
            first_y,
            last_y,
            change,
            change_percent,
        })
    }

    /// `y` of the last finite point, if any.
    pub fn last_value(&self) -> Option<f64> {
        self.points
            .iter()
            .rev()
            .find(|point| point.is_finite())
            .map(|point| point.y)
    }
}

/// Pixel viewport a chart is drawn into, with uniform padding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartViewport {
    /// Total width in pixels.
    pub width: f64,
    /// Total height in pixels.
    pub height: f64,
    /// Padding in pixels applied on every side.
    pub padding: f64,
}

impl Default for ChartViewport {
    fn default() -> Self {
        Self::new(800.0, 400.0, 16.0)
    }
}

impl ChartViewport {
    /// Creates a viewport, sanitizing inputs: non-finite or negative sizes
    /// become zero, and padding is clamped so the inner area never goes
    /// negative.
    pub fn new(width: f64, height: f64, padding: f64) -> Self {
        let width = sanitize_non_negative(width);
        let height = sanitize_non_negative(height);
        let max_padding = (width.min(height)) / 2.0;
        let padding = sanitize_non_negative(padding).min(max_padding);
        Self {
            width,
            height,
            padding,
        }
    }

    /// Drawable width inside the padding.
    pub fn inner_width(&self) -> f64 {
        (self.width - 2.0 * self.padding).max(0.0)
    }

    /// Drawable height inside the padding.
    pub fn inner_height(&self) -> f64 {
        (self.height - 2.0 * self.padding).max(0.0)
    }

    /// Maps a data point to screen pixels within `bounds`.
    ///
    /// The `y` axis is inverted, as screen coordinates grow downward.
    /// Points outside `bounds` are clamped to the inner area, and a flat
    /// axis maps to the middle of that axis.
    pub fn project(&self, point: ChartPoint, bounds: &ChartBounds) -> ScreenPoint {
        let nx = normalize_value(point.x, bounds.min_x, bounds.max_x);
        let ny = normalize_value(point.y, bounds.min_y, bounds.max_y);
        ScreenPoint::new(
            self.padding + nx * self.inner_width(),
            self.padding + (1.0 - ny) * self.inner_height(),
        )
    }

    /// Inverse of [`ChartViewport::project`]: maps screen pixels back to
    /// data space. A zero-size inner area maps to the bounds center.
    pub fn unproject(&self, screen: ScreenPoint, bounds: &ChartBounds) -> ChartPoint {
        let nx = if self.inner_width() > 0.0 {
            ((screen.x - self.padding) / self.inner_width()).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let ny = if self.inner_height() > 0.0 {
            1.0 - ((screen.y - self.padding) / self.inner_height()).clamp(0.0, 1.0)
        } else {
            0.5
        };
        ChartPoint::new(
            bounds.min_x + nx * bounds.width(),
            bounds.min_y + ny * bounds.height(),
        )
    }

    /// Projects every finite point of `series` to screen pixels.
    pub fn project_series(&self, series: &ChartSeries, bounds: &ChartBounds) -> Vec<ScreenPoint> {
        series
            .points
            .iter()
            .filter(|point| point.is_finite())
            .map(|point| self.project(*point, bounds))
            .collect()
    }
}

/// The chart view-model: a set of series plus axis padding policy.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartModel {
    /// All series, visible or hidden, in display order.
    pub series: Vec<ChartSeries>,
    /// Fraction of the horizontal span added as padding on each side.
    pub x_padding_fraction: f64,
    /// Fraction of the vertical span added as padding on each side.
    pub y_padding_fraction: f64,
}

impl Default for ChartModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ChartModel {
    /// Creates an empty model with modest default axis padding
    /// (2% horizontally, 8% vertically).
    pub fn new() -> Self {
        Self {
            series: Vec::new(),
            x_padding_fraction: 0.02,
            y_padding_fraction: 0.08,
        }
    }

    /// Sets axis padding fractions. Returns `false` and changes nothing
    /// unless both are finite and within `0.0..=1.0`.
    pub fn set_padding_fractions(&mut self, x_fraction: f64, y_fraction: f64) -> bool {
        let valid = |value: f64| value.is_finite() && (0.0..=1.0).contains(&value);
        if !valid(x_fraction) || !valid(y_fraction) {
            return false;
        }
        self.x_padding_fraction = x_fraction;
        self.y_padding_fraction = y_fraction;
        true
    }

    /// Adds a series and returns its index.
    pub fn add_series(&mut self, series: ChartSeries) -> usize {
        self.series.push(series);
        self.series.len() - 1
    }

    /// Removes and returns the series at `index`, or `None` if out of
    /// range.
    pub fn remove_series(&mut self, index: usize) -> Option<ChartSeries> {
        if index < self.series.len() {
            Some(self.series.remove(index))
        } else {
            None
        }
    }

    /// Removes all series.
    pub fn clear(&mut self) {
        self.series.clear();
    }

    /// Number of series, visible or hidden.
    pub fn series_count(&self) -> usize {
        self.series.len()
    }

    /// Number of visible series.
    pub fn visible_series_count(&self) -> usize {
        self.series.iter().filter(|series| series.visible).count()
    }

    /// Total stored points across all series, saturating on overflow.
    pub fn total_points(&self) -> usize {
        self.series
            .iter()
            .fold(0_usize, |total, series| total.saturating_add(series.len()))
    }

    /// Tight bounds covering every visible series, or `None` when no
    /// visible series has finite points.
    pub fn combined_bounds(&self) -> Option<ChartBounds> {
        let mut combined: Option<ChartBounds> = None;
        for series in self.series.iter().filter(|series| series.visible) {
            if let Some(bounds) = series.bounds() {
                combined = Some(match combined {
                    None => bounds,
                    Some(current) => current.merge(&bounds),
                });
            }
        }
        combined
    }

    /// Combined bounds grown by the model's padding fractions; this is
    /// the scale axes and drawing should use.
    pub fn padded_bounds(&self) -> Option<ChartBounds> {
        self.combined_bounds()
            .map(|bounds| bounds.expanded(self.x_padding_fraction, self.y_padding_fraction))
    }

    /// Points of the series at `index` normalized to `0.0..=1.0` on both
    /// axes against the padded bounds (`y` not inverted).
    ///
    /// Returns an empty vector for an unknown index or empty model.
    pub fn normalized_series(&self, index: usize) -> Vec<ChartPoint> {
        let (Some(series), Some(bounds)) = (self.series.get(index), self.padded_bounds()) else {
            return Vec::new();
        };
        series
            .points
            .iter()
            .filter(|point| point.is_finite())
            .map(|point| {
                ChartPoint::new(
                    normalize_value(point.x, bounds.min_x, bounds.max_x),
                    normalize_value(point.y, bounds.min_y, bounds.max_y),
                )
            })
            .collect()
    }

    /// Screen points for the series at `index` in `viewport`, scaled by
    /// the padded bounds. Empty for an unknown index or empty model.
    pub fn screen_points(&self, index: usize, viewport: &ChartViewport) -> Vec<ScreenPoint> {
        let (Some(series), Some(bounds)) = (self.series.get(index), self.padded_bounds()) else {
            return Vec::new();
        };
        viewport.project_series(series, &bounds)
    }

    /// Up to roughly `count` round-numbered tick values for the vertical
    /// axis, based on the padded bounds.
    pub fn y_ticks(&self, count: usize) -> Vec<f64> {
        match self.padded_bounds() {
            Some(bounds) => nice_ticks(bounds.min_y, bounds.max_y, count),
            None => Vec::new(),
        }
    }

    /// Up to roughly `count` round-numbered tick values for the
    /// horizontal axis, based on the padded bounds.
    pub fn x_ticks(&self, count: usize) -> Vec<f64> {
        match self.padded_bounds() {
            Some(bounds) => nice_ticks(bounds.min_x, bounds.max_x, count),
            None => Vec::new(),
        }
    }
}

/// Normalizes `value` into `0.0..=1.0` between `min` and `max`.
///
/// Values outside the range are clamped. A flat range (`min == max`) and
/// any non-finite input yield `0.5`, the axis middle.
pub fn normalize_value(value: f64, min: f64, max: f64) -> f64 {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() {
        return 0.5;
    }
    let (low, high) = if min <= max { (min, max) } else { (max, min) };
    let span = high - low;
    if span <= 0.0 {
        return 0.5;
    }
    ((value - low) / span).clamp(0.0, 1.0)
}

/// Linearly maps `value` from the input range to the output range,
/// clamping to the output range.
///
/// A flat or non-finite input range yields the output midpoint; a
/// non-finite value or output range yields `0.0`.
pub fn scale_value(value: f64, in_min: f64, in_max: f64, out_min: f64, out_max: f64) -> f64 {
    if !out_min.is_finite() || !out_max.is_finite() {
        return 0.0;
    }
    if !value.is_finite() {
        return (out_min + out_max) / 2.0;
    }
    let normalized = normalize_value(value, in_min, in_max);
    // Preserve direction: a reversed output range stays reversed.
    out_min + normalized * (out_max - out_min)
}

/// Generates round-numbered axis ticks within `[min, max]`.
///
/// `count` is the approximate number of ticks wanted; the actual number
/// may differ slightly because steps are snapped to 1, 2, or 5 times a
/// power of ten. Returns an empty vector for `count == 0` or non-finite
/// endpoints, and a single tick for a flat range.
pub fn nice_ticks(min: f64, max: f64, count: usize) -> Vec<f64> {
    if count == 0 || !min.is_finite() || !max.is_finite() {
        return Vec::new();
    }
    let (low, high) = if min <= max { (min, max) } else { (max, min) };
    if high - low <= 0.0 {
        return vec![low];
    }
    if count == 1 {
        return vec![low];
    }

    let raw_step = (high - low) / (count - 1) as f64;
    let magnitude = 10_f64.powf(raw_step.log10().floor());
    if !magnitude.is_finite() || magnitude <= 0.0 {
        return vec![low, high];
    }
    let normalized = raw_step / magnitude;
    let step_factor = if normalized < 1.5 {
        1.0
    } else if normalized < 3.5 {
        2.0
    } else if normalized < 7.5 {
        5.0
    } else {
        10.0
    };
    let step = step_factor * magnitude;
    if !step.is_finite() || step <= 0.0 {
        return vec![low, high];
    }

    let mut ticks = Vec::new();
    let mut tick = (low / step).ceil() * step;
    // Bound the loop defensively; a sane step needs about `count` ticks.
    let max_ticks = count.saturating_mul(4).saturating_add(10);
    while tick <= high + step * 1e-9 && ticks.len() < max_ticks {
        // Adding 0.0 turns a possible negative zero into positive zero.
        ticks.push(tick + 0.0);
        tick += step;
    }
    if ticks.is_empty() {
        ticks.push(low);
    }
    ticks
}

/// Downsamples `points` to at most `max_points` points while preserving
/// the first point, the last point, and each bucket's minimum and maximum
/// `y`, so spikes remain visible at low resolution.
///
/// Non-finite points are dropped first. Returns an empty vector when
/// `max_points` is zero or no finite points exist.
pub fn downsample_min_max(points: &[ChartPoint], max_points: usize) -> Vec<ChartPoint> {
    if max_points == 0 {
        return Vec::new();
    }
    let finite: Vec<ChartPoint> = points
        .iter()
        .copied()
        .filter(|point| point.is_finite())
        .collect();
    if finite.len() <= max_points {
        return finite;
    }
    let first = finite[0];
    let last = finite[finite.len() - 1];
    if max_points == 1 {
        return vec![first];
    }
    if max_points == 2 {
        return vec![first, last];
    }
    if max_points == 3 {
        // Keep the interior point farthest from the endpoints' midpoint.
        let midpoint = (first.y + last.y) / 2.0;
        let mut extreme = finite[1];
        for point in &finite[1..finite.len() - 1] {
            if (point.y - midpoint).abs() > (extreme.y - midpoint).abs() {
                extreme = *point;
            }
        }
        return vec![first, extreme, last];
    }

    let buckets = (max_points - 2) / 2;
    let interior = &finite[1..finite.len() - 1];
    let bucket_size = interior.len().div_ceil(buckets).max(1);

    let mut result = Vec::with_capacity(max_points);
    result.push(first);
    for bucket in interior.chunks(bucket_size) {
        let mut min_index = 0_usize;
        let mut max_index = 0_usize;
        for (index, point) in bucket.iter().enumerate() {
            if point.y < bucket[min_index].y {
                min_index = index;
            }
            if point.y > bucket[max_index].y {
                max_index = index;
            }
        }
        // Emit extrema in chronological order within the bucket.
        let (earlier, later) = if min_index <= max_index {
            (min_index, max_index)
        } else {
            (max_index, min_index)
        };
        result.push(bucket[earlier]);
        if later != earlier {
            result.push(bucket[later]);
        }
    }
    result.push(last);
    result
}

/// Sanitizes a padding fraction: non-finite or negative becomes zero.
pub fn sanitize_fraction(value: f64) -> f64 {
    sanitize_non_negative(value)
}

/// Sanitizes a size: non-finite or negative becomes zero.
pub fn sanitize_non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Pad for one axis given its endpoints and a sanitized fraction.
fn axis_pad(min: f64, max: f64, fraction: f64) -> f64 {
    let span = max - min;
    if span > 0.0 {
        span * fraction
    } else if fraction > 0.0 {
        let center = min + span / 2.0;
        (center.abs() * fraction).max(fraction)
    } else {
        0.0
    }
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

    fn sample_series() -> ChartSeries {
        ChartSeries::with_points(
            "sample",
            vec![
                ChartPoint::new(0.0, 10.0),
                ChartPoint::new(1.0, 20.0),
                ChartPoint::new(2.0, 15.0),
                ChartPoint::new(3.0, 30.0),
            ],
        )
    }

    #[test]
    fn bounds_and_stats_cover_finite_points_only() {
        let mut series = sample_series();
        assert!(!series.push(ChartPoint::new(4.0, f64::NAN)));
        assert_eq!(series.len(), 4);

        let bounds = series.bounds().expect("bounds exist");
        assert_close(bounds.min_x, 0.0);
        assert_close(bounds.max_x, 3.0);
        assert_close(bounds.min_y, 10.0);
        assert_close(bounds.max_y, 30.0);
        assert_close(bounds.width(), 3.0);
        assert_close(bounds.height(), 20.0);
        assert!(bounds.contains(ChartPoint::new(1.5, 15.0)));
        assert!(!bounds.contains(ChartPoint::new(1.5, 31.0)));

        let stats = series.stats().expect("stats exist");
        assert_eq!(stats.count, 4);
        assert_close(stats.mean_y, 18.75);
        assert_close(stats.first_y, 10.0);
        assert_close(stats.last_y, 30.0);
        assert_close(stats.change, 20.0);
        assert_close(stats.change_percent.expect("percent exists"), 200.0);
        assert_close(series.last_value().expect("last exists"), 30.0);
    }

    #[test]
    fn empty_and_flat_series_do_not_panic() {
        let empty = ChartSeries::new("empty");
        assert!(empty.is_empty());
        assert!(empty.bounds().is_none());
        assert!(empty.stats().is_none());
        assert!(empty.last_value().is_none());

        let flat = ChartSeries::with_points(
            "flat",
            vec![ChartPoint::new(0.0, 50.0), ChartPoint::new(10.0, 50.0)],
        );
        let bounds = flat.bounds().expect("bounds exist").expanded(0.0, 0.1);
        assert_close(bounds.min_y, 45.0);
        assert_close(bounds.max_y, 55.0);

        let mut model = ChartModel::new();
        assert!(model.padded_bounds().is_none());
        assert!(model.y_ticks(5).is_empty());
        model.add_series(flat);
        let viewport = ChartViewport::new(100.0, 100.0, 10.0);
        let screen = model.screen_points(0, &viewport);
        assert_eq!(screen.len(), 2);
        // Flat line sits at the vertical middle of the inner area.
        assert_close(screen[0].y, 50.0);
        assert_close(screen[1].y, 50.0);
    }

    #[test]
    fn projection_inverts_y_and_round_trips() {
        let bounds = ChartBounds::new(0.0, 10.0, 0.0, 100.0).expect("valid bounds");
        let viewport = ChartViewport::new(220.0, 120.0, 10.0);

        let top_left = viewport.project(ChartPoint::new(0.0, 100.0), &bounds);
        assert_close(top_left.x, 10.0);
        assert_close(top_left.y, 10.0);

        let bottom_right = viewport.project(ChartPoint::new(10.0, 0.0), &bounds);
        assert_close(bottom_right.x, 210.0);
        assert_close(bottom_right.y, 110.0);

        // Out-of-range points clamp to the inner area.
        let clamped = viewport.project(ChartPoint::new(99.0, -5.0), &bounds);
        assert_close(clamped.x, 210.0);
        assert_close(clamped.y, 110.0);

        let original = ChartPoint::new(2.5, 25.0);
        let round_tripped = viewport.unproject(viewport.project(original, &bounds), &bounds);
        assert_close(round_tripped.x, original.x);
        assert_close(round_tripped.y, original.y);
    }

    #[test]
    fn model_merges_visible_series_and_pads() {
        let mut model = ChartModel::new();
        assert!(model.set_padding_fractions(0.0, 0.1));
        assert!(!model.set_padding_fractions(-1.0, 0.1));
        assert!(!model.set_padding_fractions(f64::NAN, 0.1));

        model.add_series(sample_series());
        let mut hidden = ChartSeries::with_points(
            "hidden",
            vec![ChartPoint::new(0.0, 1_000.0), ChartPoint::new(3.0, 1_000.0)],
        );
        hidden.visible = false;
        model.add_series(hidden);

        assert_eq!(model.series_count(), 2);
        assert_eq!(model.visible_series_count(), 1);
        assert_eq!(model.total_points(), 6);

        let padded = model.padded_bounds().expect("bounds exist");
        assert_close(padded.min_y, 8.0);
        assert_close(padded.max_y, 32.0);

        let normalized = model.normalized_series(0);
        assert_eq!(normalized.len(), 4);
        for point in &normalized {
            assert!((0.0..=1.0).contains(&point.x));
            assert!((0.0..=1.0).contains(&point.y));
        }
        assert!(model.normalized_series(99).is_empty());

        let removed = model.remove_series(1).expect("series exists");
        assert_eq!(removed.label, "hidden");
        assert!(model.remove_series(1).is_none());
    }

    #[test]
    fn scaling_helpers_handle_flat_and_reversed_ranges() {
        assert_close(normalize_value(5.0, 0.0, 10.0), 0.5);
        assert_close(normalize_value(5.0, 5.0, 5.0), 0.5);
        assert_close(normalize_value(f64::NAN, 0.0, 10.0), 0.5);
        assert_close(normalize_value(-3.0, 0.0, 10.0), 0.0);
        assert_close(scale_value(5.0, 0.0, 10.0, 100.0, 200.0), 150.0);
        assert_close(scale_value(5.0, 0.0, 10.0, 200.0, 100.0), 150.0);
        assert_close(scale_value(0.0, 0.0, 10.0, 200.0, 100.0), 200.0);
    }

    #[test]
    fn nice_ticks_are_round_and_inside_range() {
        let ticks = nice_ticks(3.0, 97.0, 6);
        assert!(!ticks.is_empty());
        assert!(ticks.len() <= 10);
        for tick in &ticks {
            assert!(*tick >= 3.0 && *tick <= 97.0);
        }
        for pair in ticks.windows(2) {
            assert!(pair[1] > pair[0]);
            assert_close(pair[1] - pair[0], 20.0);
        }
        assert!(nice_ticks(0.0, 1.0, 0).is_empty());
        assert_eq!(nice_ticks(7.0, 7.0, 5).len(), 1);
        assert!(nice_ticks(f64::NAN, 1.0, 5).is_empty());
    }

    #[test]
    fn downsampling_preserves_endpoints_and_spikes() {
        let points: Vec<ChartPoint> = (0..100)
            .map(|index| {
                let y = if index == 50 { 999.0 } else { index as f64 };
                ChartPoint::new(index as f64, y)
            })
            .collect();

        let reduced = downsample_min_max(&points, 10);
        assert!(reduced.len() <= 10);
        assert_close(reduced.first().expect("first exists").x, 0.0);
        assert_close(reduced.last().expect("last exists").x, 99.0);
        assert!(reduced.iter().any(|point| (point.y - 999.0).abs() < 1e-9));

        assert!(downsample_min_max(&points, 0).is_empty());
        assert_eq!(downsample_min_max(&points, 2).len(), 2);
        assert_eq!(downsample_min_max(&points[..3], 10).len(), 3);
        assert!(downsample_min_max(&[], 10).is_empty());
    }
}
