//! Chart price scale with padding and tick step selection.
//!
//! Pure, standalone logic for the GUI price axis: given a set of prices
//! (for example BTCUSDT 15m candle highs and lows) it builds a padded
//! visible range, maps prices to vertical pixel coordinates and back,
//! and picks human-friendly ("nice number") tick steps such as
//! `0.5`, `2`, `2.5`, `5`, `10`, `50` or `100`.
//!
//! Everything here is defensive: empty, flat, reversed, NaN and
//! infinite inputs produce a usable scale instead of panicking, so a
//! malformed or still-loading data set can never crash the chart.

/// Whether prices are spaced linearly or logarithmically on the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleKind {
    /// Equal price differences occupy equal vertical space.
    #[default]
    Linear,
    /// Equal price ratios occupy equal vertical space. Only honoured
    /// when the whole visible range is strictly positive; otherwise
    /// the scale falls back to [`ScaleKind::Linear`].
    Logarithmic,
}

/// Tunable inputs for building a [`PriceScale`] from raw prices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleConfig {
    /// Fraction of the data span added as padding on each side.
    /// Sanitised into `0.0..=0.5`; the default is `0.08` (8%).
    pub padding_fraction: f64,
    /// Smallest span the scale may have, so flat data still shows a
    /// sensible axis. Sanitised to a positive finite value.
    pub min_span: f64,
    /// Approximate number of major ticks wanted. Sanitised into
    /// `2..=20`; the default is `6`.
    pub target_ticks: usize,
    /// Linear or logarithmic spacing.
    pub kind: ScaleKind,
    /// When true, the range is extended to include zero (useful for
    /// volume or PnL axes, rarely for price). Forces linear spacing.
    pub include_zero: bool,
}

impl Default for ScaleConfig {
    fn default() -> Self {
        Self {
            padding_fraction: 0.08,
            min_span: 1e-8,
            target_ticks: 6,
            kind: ScaleKind::Linear,
            include_zero: false,
        }
    }
}

impl ScaleConfig {
    /// Creates a config, sanitising every field.
    pub fn new(
        padding_fraction: f64,
        min_span: f64,
        target_ticks: usize,
        kind: ScaleKind,
        include_zero: bool,
    ) -> Self {
        Self {
            padding_fraction,
            min_span,
            target_ticks,
            kind,
            include_zero,
        }
        .sanitized()
    }

    /// Returns a copy with every field clamped to a safe range.
    pub fn sanitized(self) -> Self {
        let padding_fraction = if self.padding_fraction.is_finite() {
            self.padding_fraction.clamp(0.0, 0.5)
        } else {
            0.08
        };
        let min_span = if self.min_span.is_finite() && self.min_span > 0.0 {
            self.min_span.min(1e12)
        } else {
            1e-8
        };
        Self {
            padding_fraction,
            min_span,
            target_ticks: self.target_ticks.clamp(2, 20),
            kind: self.kind,
            include_zero: self.include_zero,
        }
    }

    /// Returns a copy with a different padding fraction.
    pub fn with_padding(self, padding_fraction: f64) -> Self {
        Self {
            padding_fraction,
            ..self
        }
        .sanitized()
    }

    /// Returns a copy with a different target tick count.
    pub fn with_target_ticks(self, target_ticks: usize) -> Self {
        Self {
            target_ticks,
            ..self
        }
        .sanitized()
    }

    /// Returns a copy with a different scale kind.
    pub fn with_kind(self, kind: ScaleKind) -> Self {
        Self { kind, ..self }.sanitized()
    }
}

/// One labelled position on the price axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// Price value of the tick.
    pub value: f64,
    /// Pre-formatted label, with decimals chosen from the tick step.
    pub label: String,
    /// True for major ticks (labelled, full grid line); false for
    /// minor ticks between majors.
    pub is_major: bool,
}

impl Tick {
    /// Creates a tick, formatting `value` using `step` for decimals.
    pub fn new(value: f64, step: f64, is_major: bool) -> Self {
        Self {
            value,
            label: format_tick_value(value, step),
            is_major,
        }
    }
}

/// A tick paired with its vertical pixel position, for grid drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct GridLine {
    /// The tick this line belongs to.
    pub tick: Tick,
    /// Y coordinate in pixels, measured from the top of the plot.
    pub y: f64,
}

/// A padded, visible price range plus its spacing kind.
///
/// Invariants, enforced by every constructor: `min < max`, both are
/// finite, and a logarithmic scale always has `min > 0.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceScale {
    /// Lowest visible price (bottom of the plot).
    pub min: f64,
    /// Highest visible price (top of the plot).
    pub max: f64,
    /// Spacing kind actually in effect after sanitisation.
    pub kind: ScaleKind,
}

impl Default for PriceScale {
    fn default() -> Self {
        Self {
            min: 0.0,
            max: 1.0,
            kind: ScaleKind::Linear,
        }
    }
}

impl PriceScale {
    /// Creates a linear scale from an exact range, repairing reversed,
    /// flat or non-finite bounds instead of panicking.
    pub fn new(min: f64, max: f64) -> Self {
        Self::with_kind(min, max, ScaleKind::Linear)
    }

    /// Creates a scale from an exact range with the given kind.
    /// Logarithmic spacing with a non-positive bound falls back to
    /// linear, since the logarithm would be undefined there.
    pub fn with_kind(min: f64, max: f64, kind: ScaleKind) -> Self {
        let (lo, hi) = sanitize_range(min, max);
        let kind = if kind == ScaleKind::Logarithmic && lo > 0.0 {
            ScaleKind::Logarithmic
        } else {
            ScaleKind::Linear
        };
        Self {
            min: lo,
            max: hi,
            kind,
        }
    }

    /// Builds a padded scale covering every finite value in `values`.
    /// Empty or all-non-finite input yields the default `0.0..=1.0`.
    pub fn from_values(values: &[f64], config: ScaleConfig) -> Self {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for value in values {
            if value.is_finite() {
                lo = lo.min(*value);
                hi = hi.max(*value);
            }
        }
        if lo > hi {
            return Self::default();
        }
        Self::from_range(lo, hi, config)
    }

    /// Builds a padded scale covering candle highs and lows. Either
    /// slice may be empty; non-finite entries are ignored.
    pub fn from_high_low(highs: &[f64], lows: &[f64], config: ScaleConfig) -> Self {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for value in highs.iter().chain(lows.iter()) {
            if value.is_finite() {
                lo = lo.min(*value);
                hi = hi.max(*value);
            }
        }
        if lo > hi {
            return Self::default();
        }
        Self::from_range(lo, hi, config)
    }

    /// Builds a padded scale from a data range, applying the config's
    /// padding, minimum span, zero inclusion and spacing kind.
    pub fn from_range(min: f64, max: f64, config: ScaleConfig) -> Self {
        let config = config.sanitized();
        let (mut lo, mut hi) = sanitize_range(min, max);
        if config.include_zero {
            lo = lo.min(0.0);
            hi = hi.max(0.0);
            if lo == hi {
                hi = lo + 1.0;
            }
        }
        let use_log = config.kind == ScaleKind::Logarithmic && lo > 0.0 && !config.include_zero;
        if use_log {
            // Pad multiplicatively so the margin looks even in log space.
            let log_span = (hi / lo).ln().max(1e-12);
            let factor = (log_span * config.padding_fraction).exp();
            let padded_lo = lo / factor;
            let padded_hi = hi * factor;
            if padded_lo.is_finite() && padded_hi.is_finite() && padded_lo > 0.0 {
                return Self::with_kind(padded_lo, padded_hi, ScaleKind::Logarithmic);
            }
            return Self::with_kind(lo, hi, ScaleKind::Logarithmic);
        }
        let (padded_lo, padded_hi) = padded_range(lo, hi, config.padding_fraction, config.min_span);
        Self::new(padded_lo, padded_hi)
    }

    /// Visible span, always positive and finite.
    pub fn span(&self) -> f64 {
        self.max - self.min
    }

    /// Midpoint of the visible range (geometric mean when logarithmic).
    pub fn mid(&self) -> f64 {
        self.price_at_fraction(0.5)
    }

    /// True when `price` lies inside the visible range, inclusive.
    pub fn contains(&self, price: f64) -> bool {
        price.is_finite() && price >= self.min && price <= self.max
    }

    /// Maps a price into transformed axis space: natural log for a
    /// logarithmic scale, identity otherwise. Non-finite input maps
    /// to the bottom of the scale.
    pub fn transformed(&self, price: f64) -> f64 {
        if !price.is_finite() {
            return self.transformed(self.min);
        }
        if self.kind == ScaleKind::Logarithmic {
            price.max(self.min).ln()
        } else {
            price
        }
    }

    /// Inverse of [`PriceScale::transformed`].
    pub fn inverse_transformed(&self, value: f64) -> f64 {
        if !value.is_finite() {
            return self.min;
        }
        if self.kind == ScaleKind::Logarithmic {
            let price = value.exp();
            if price.is_finite() {
                price
            } else {
                self.max
            }
        } else {
            value
        }
    }

    /// Position of `price` as a fraction of the plot height measured
    /// from the bottom: `0.0` at `min`, `1.0` at `max`. Not clamped,
    /// so off-screen prices return values outside `0.0..=1.0`.
    pub fn fraction(&self, price: f64) -> f64 {
        let lo = self.transformed(self.min);
        let hi = self.transformed(self.max);
        let span = hi - lo;
        if !span.is_finite() || span <= 0.0 {
            return 0.0;
        }
        (self.transformed(price) - lo) / span
    }

    /// Like [`PriceScale::fraction`], clamped into `0.0..=1.0`.
    pub fn clamped_fraction(&self, price: f64) -> f64 {
        let fraction = self.fraction(price);
        if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Price at a fraction of the plot height measured from the
    /// bottom; the inverse of [`PriceScale::fraction`].
    pub fn price_at_fraction(&self, fraction: f64) -> f64 {
        if !fraction.is_finite() {
            return self.min;
        }
        let lo = self.transformed(self.min);
        let hi = self.transformed(self.max);
        self.inverse_transformed(lo + fraction * (hi - lo))
    }

    /// Y pixel coordinate (from the top) for `price` in a plot of the
    /// given height, clamped into the plot. A non-positive or
    /// non-finite height yields `0.0`.
    pub fn price_to_y(&self, price: f64, height: f64) -> f64 {
        if !height.is_finite() || height <= 0.0 {
            return 0.0;
        }
        (1.0 - self.clamped_fraction(price)) * height
    }

    /// Price at a Y pixel coordinate (from the top); the inverse of
    /// [`PriceScale::price_to_y`], with `y` clamped into the plot.
    pub fn y_to_price(&self, y: f64, height: f64) -> f64 {
        if !height.is_finite() || height <= 0.0 || !y.is_finite() {
            return self.min;
        }
        let clamped_y = y.clamp(0.0, height);
        self.price_at_fraction(1.0 - clamped_y / height)
    }

    /// Returns a scale widened by `padding_fraction` of the current
    /// span on each side (negative values shrink, within limits).
    pub fn padded(&self, padding_fraction: f64) -> Self {
        if !padding_fraction.is_finite() {
            return *self;
        }
        let fraction = padding_fraction.clamp(-0.4, 1.0);
        let lo = self.transformed(self.min);
        let hi = self.transformed(self.max);
        let pad = (hi - lo) * fraction;
        let new_min = self.inverse_transformed(lo - pad);
        let new_max = self.inverse_transformed(hi + pad);
        Self::with_kind(new_min, new_max, self.kind)
    }

    /// Returns a scale extended, if needed, so `price` is visible
    /// with a small margin. Already-visible or non-finite prices
    /// return the scale unchanged.
    pub fn expanded_to_include(&self, price: f64) -> Self {
        self.expanded_to_include_with_padding(price, 0.02)
    }

    /// Like [`PriceScale::expanded_to_include`] with a chosen margin
    /// fraction of the resulting span.
    pub fn expanded_to_include_with_padding(&self, price: f64, padding: f64) -> Self {
        if !price.is_finite() || self.contains(price) {
            return *self;
        }
        let lo = self.min.min(price);
        let hi = self.max.max(price);
        let config = ScaleConfig::default()
            .with_padding(padding)
            .with_kind(self.kind);
        Self::from_range(lo, hi, config)
    }

    /// Smallest scale covering both `self` and `other`.
    pub fn merged(&self, other: &PriceScale) -> Self {
        Self::with_kind(self.min.min(other.min), self.max.max(other.max), self.kind)
    }

    /// Zooms by `factor` (above `1.0` zooms in) keeping the price at
    /// `anchor_fraction` of the height fixed on screen.
    pub fn zoomed(&self, factor: f64, anchor_fraction: f64) -> Self {
        if !factor.is_finite() || factor <= 0.0 || !anchor_fraction.is_finite() {
            return *self;
        }
        let anchor = anchor_fraction.clamp(0.0, 1.0);
        let lo = self.transformed(self.min);
        let hi = self.transformed(self.max);
        let span = hi - lo;
        let new_span = span / factor.clamp(0.05, 50.0);
        if !new_span.is_finite() || new_span <= 0.0 {
            return *self;
        }
        let anchor_value = lo + anchor * span;
        let new_lo = anchor_value - anchor * new_span;
        let new_min = self.inverse_transformed(new_lo);
        let new_max = self.inverse_transformed(new_lo + new_span);
        if !new_min.is_finite() || !new_max.is_finite() || new_min >= new_max {
            return *self;
        }
        Self::with_kind(new_min, new_max, self.kind)
    }

    /// Shifts the visible range by `delta_fraction` of its span
    /// (positive moves towards higher prices).
    pub fn panned(&self, delta_fraction: f64) -> Self {
        if !delta_fraction.is_finite() {
            return *self;
        }
        let lo = self.transformed(self.min);
        let hi = self.transformed(self.max);
        let shift = (hi - lo) * delta_fraction.clamp(-10.0, 10.0);
        let new_min = self.inverse_transformed(lo + shift);
        let new_max = self.inverse_transformed(hi + shift);
        if !new_min.is_finite() || !new_max.is_finite() || new_min >= new_max {
            return *self;
        }
        Self::with_kind(new_min, new_max, self.kind)
    }

    /// Nice-number major tick step aiming for about `target_ticks`
    /// ticks across the visible span.
    pub fn tick_step(&self, target_ticks: usize) -> f64 {
        let target = target_ticks.clamp(1, 50) as f64;
        nice_step(self.span() / target)
    }

    /// Major ticks inside the visible range, aligned to multiples of
    /// the chosen step. Logarithmic scales get `1-2-5` ticks per
    /// decade instead, with powers of ten marked major.
    pub fn ticks(&self, target_ticks: usize) -> Vec<Tick> {
        if self.kind == ScaleKind::Logarithmic {
            return self.log_ticks();
        }
        let step = self.tick_step(target_ticks);
        aligned_ticks(self.min, self.max, step, true)
    }

    /// Major ticks plus minor ticks between them, sorted by value.
    /// Minor ticks are unlabelled positions for faint grid lines.
    pub fn ticks_with_minor(&self, target_ticks: usize) -> Vec<Tick> {
        let majors = self.ticks(target_ticks);
        if self.kind == ScaleKind::Logarithmic || majors.len() < 2 {
            return majors;
        }
        let step = self.tick_step(target_ticks);
        let minor = minor_step(step);
        if minor <= 0.0 || minor >= step {
            return majors;
        }
        let mut all = aligned_ticks(self.min, self.max, minor, false);
        for tick in &mut all {
            let ratio = tick.value / step;
            if (ratio - ratio.round()).abs() < 1e-6 {
                tick.is_major = true;
                tick.label = format_tick_value(tick.value, step);
            } else {
                tick.label = String::new();
            }
        }
        all.truncate(500);
        all
    }

    /// `1-2-5` per-decade ticks for a logarithmic scale.
    pub fn log_ticks(&self) -> Vec<Tick> {
        let mut ticks = Vec::new();
        if self.min <= 0.0 {
            return ticks;
        }
        let first_decade = self.min.log10().floor() as i32;
        let last_decade = self.max.log10().ceil() as i32;
        let mut decade = first_decade;
        while decade <= last_decade && ticks.len() < 200 {
            for mantissa in [1.0_f64, 2.0, 5.0] {
                let value = mantissa * 10_f64.powi(decade);
                let epsilon = value.abs() * 1e-9;
                if value >= self.min - epsilon && value <= self.max + epsilon {
                    let is_major = (mantissa - 1.0).abs() < f64::EPSILON;
                    ticks.push(Tick::new(value, value, is_major));
                }
            }
            decade = decade.saturating_add(1);
        }
        ticks
    }

    /// Major ticks paired with Y pixel coordinates for grid drawing.
    pub fn grid_lines(&self, target_ticks: usize, height: f64) -> Vec<GridLine> {
        self.ticks(target_ticks)
            .into_iter()
            .map(|tick| {
                let y = self.price_to_y(tick.value, height);
                GridLine { tick, y }
            })
            .collect()
    }

    /// Just the major tick labels, bottom to top.
    pub fn tick_labels(&self, target_ticks: usize) -> Vec<String> {
        self.ticks(target_ticks)
            .into_iter()
            .map(|tick| tick.label)
            .collect()
    }
}

/// Repairs a raw range into finite `lo < hi`: non-finite bounds are
/// replaced, reversed bounds swapped, and flat ranges expanded
/// symmetrically (by 1% of the value, or `0.5` around zero).
pub fn sanitize_range(min: f64, max: f64) -> (f64, f64) {
    let (mut lo, mut hi) = match (min.is_finite(), max.is_finite()) {
        (true, true) => (min, max),
        (true, false) => (min, min + 1.0),
        (false, true) => (max - 1.0, max),
        (false, false) => (0.0, 1.0),
    };
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi);
    }
    if hi - lo <= 0.0 {
        let half = if lo == 0.0 {
            0.5
        } else {
            (lo.abs() * 0.01).max(1e-8)
        };
        lo -= half;
        hi += half;
    }
    (lo, hi)
}

/// Linearly pads a data range: expands flat or tiny ranges to at
/// least `min_span`, then adds `padding_fraction` of the span to
/// each side. Inputs are sanitised first.
pub fn padded_range(min: f64, max: f64, padding_fraction: f64, min_span: f64) -> (f64, f64) {
    let (mut lo, mut hi) = sanitize_range(min, max);
    let safe_min_span = if min_span.is_finite() && min_span > 0.0 {
        min_span.min(1e12)
    } else {
        1e-8
    };
    if hi - lo < safe_min_span {
        let mid = lo + (hi - lo) / 2.0;
        lo = mid - safe_min_span / 2.0;
        hi = mid + safe_min_span / 2.0;
    }
    let fraction = if padding_fraction.is_finite() {
        padding_fraction.clamp(0.0, 0.5)
    } else {
        0.0
    };
    let pad = (hi - lo) * fraction;
    (lo - pad, hi + pad)
}

/// Rounds a raw step up to the next nice number: `1`, `2`, `2.5` or
/// `5` times a power of ten. Non-positive or non-finite input
/// yields `1.0`.
pub fn nice_step(raw_step: f64) -> f64 {
    if !raw_step.is_finite() || raw_step <= 0.0 {
        return 1.0;
    }
    let exponent = raw_step.log10().floor();
    let magnitude = 10_f64.powf(exponent);
    if !magnitude.is_finite() || magnitude <= 0.0 {
        return 1.0;
    }
    let normalized = raw_step / magnitude;
    let mantissa = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 2.5 {
        2.5
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    let step = mantissa * magnitude;
    if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    }
}

/// Minor tick step subdividing a major step: fifths for `1`/`2.5`/`5`
/// mantissas, quarters for `2`, so minor values stay round.
pub fn minor_step(major_step: f64) -> f64 {
    if !major_step.is_finite() || major_step <= 0.0 {
        return 0.0;
    }
    let exponent = major_step.log10().floor();
    let magnitude = 10_f64.powf(exponent);
    if !magnitude.is_finite() || magnitude <= 0.0 {
        return 0.0;
    }
    let normalized = major_step / magnitude;
    let divisor = if (normalized - 2.0).abs() < 0.01 {
        4.0
    } else {
        5.0
    };
    major_step / divisor
}

/// First multiple of `step` at or above `min`, for tick alignment.
pub fn aligned_tick_start(min: f64, step: f64) -> f64 {
    if !min.is_finite() || !step.is_finite() || step <= 0.0 {
        return 0.0;
    }
    (min / step).ceil() * step
}

/// All multiples of `step` inside `min..=max` as ticks, capped at
/// 500 entries so a pathological step cannot flood the GUI.
pub fn aligned_ticks(min: f64, max: f64, step: f64, is_major: bool) -> Vec<Tick> {
    let mut ticks = Vec::new();
    if !min.is_finite() || !max.is_finite() || !step.is_finite() || step <= 0.0 {
        return ticks;
    }
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let start_index = (lo / step).ceil();
    let end_index = (hi / step).floor();
    if !start_index.is_finite() || !end_index.is_finite() || end_index < start_index {
        return ticks;
    }
    let count = ((end_index - start_index) as usize)
        .saturating_add(1)
        .min(500);
    for offset in 0..count {
        let value = (start_index + offset as f64) * step;
        if value.is_finite() {
            ticks.push(Tick::new(value, step, is_major));
        }
    }
    ticks
}

/// Decimal places needed to label multiples of `step` exactly:
/// `10` needs `0`, `2.5` needs `1`, `0.05` needs `2`, capped at 10.
pub fn decimals_for_step(step: f64) -> usize {
    if !step.is_finite() || step <= 0.0 {
        return 2;
    }
    let mut scaled = step;
    let mut decimals = 0_usize;
    while decimals < 10 && (scaled - scaled.round()).abs() > 1e-9 {
        scaled *= 10.0;
        decimals += 1;
    }
    decimals
}

/// Formats a tick value with decimals derived from its step,
/// snapping negative zero to `0`. Non-finite values become `"-"`.
pub fn format_tick_value(value: f64, step: f64) -> String {
    if !value.is_finite() {
        return "-".to_string();
    }
    let decimals = decimals_for_step(step);
    let snapped = if value.abs() < step.abs() * 1e-9 {
        0.0
    } else {
        value
    };
    format!("{snapped:.decimals$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64, epsilon: f64) -> bool {
        (actual - expected).abs() <= epsilon
    }

    #[test]
    fn padding_expands_range_on_both_sides() {
        let config = ScaleConfig::default().with_padding(0.1);
        let scale = PriceScale::from_values(&[100.0, 110.0], config);
        assert!(approx(scale.min, 99.0, 1e-9));
        assert!(approx(scale.max, 111.0, 1e-9));
        assert!(approx(scale.span(), 12.0, 1e-9));
    }

    #[test]
    fn empty_and_non_finite_input_fall_back_safely() {
        let empty = PriceScale::from_values(&[], ScaleConfig::default());
        assert!(approx(empty.min, 0.0, 1e-9));
        assert!(approx(empty.max, 1.0, 1e-9));
        let junk = PriceScale::from_values(&[f64::NAN, f64::INFINITY], ScaleConfig::default());
        assert!(junk.min < junk.max);
        let mixed = PriceScale::from_values(&[f64::NAN, 50.0, 60.0], ScaleConfig::default());
        assert!(mixed.min < 50.0 && mixed.max > 60.0);
    }

    #[test]
    fn flat_and_reversed_ranges_are_repaired() {
        let flat = PriceScale::new(200.0, 200.0);
        assert!(flat.min < 200.0 && flat.max > 200.0);
        let reversed = PriceScale::new(120.0, 100.0);
        assert!(approx(reversed.min, 100.0, 1e-9));
        assert!(approx(reversed.max, 120.0, 1e-9));
        let zero = PriceScale::new(0.0, 0.0);
        assert!(approx(zero.span(), 1.0, 1e-9));
    }

    #[test]
    fn nice_step_rounds_up_to_friendly_numbers() {
        assert!(approx(nice_step(0.9), 1.0, 1e-12));
        assert!(approx(nice_step(1.3), 2.0, 1e-12));
        assert!(approx(nice_step(2.2), 2.5, 1e-12));
        assert!(approx(nice_step(3.1), 5.0, 1e-12));
        assert!(approx(nice_step(7.0), 10.0, 1e-12));
        assert!(approx(nice_step(83.0), 100.0, 1e-9));
        assert!(approx(nice_step(0.004), 0.005, 1e-15));
        assert!(approx(nice_step(0.0), 1.0, 1e-12));
        assert!(approx(nice_step(f64::NAN), 1.0, 1e-12));
    }

    #[test]
    fn ticks_are_aligned_labelled_and_inside_range() {
        let scale = PriceScale::new(97_300.0, 98_900.0);
        let step = scale.tick_step(6);
        assert!(approx(step, 500.0, 1e-9));
        let ticks = scale.ticks(6);
        assert!(!ticks.is_empty());
        for tick in &ticks {
            assert!(tick.value >= scale.min && tick.value <= scale.max);
            assert!(tick.is_major);
            assert!(!tick.label.is_empty());
            let ratio = tick.value / step;
            assert!(approx(ratio, ratio.round(), 1e-6));
        }
        assert_eq!(ticks[0].label, "97500");
    }

    #[test]
    fn price_pixel_mapping_round_trips() {
        let scale = PriceScale::new(100.0, 200.0);
        assert!(approx(scale.price_to_y(200.0, 400.0), 0.0, 1e-9));
        assert!(approx(scale.price_to_y(100.0, 400.0), 400.0, 1e-9));
        assert!(approx(scale.price_to_y(150.0, 400.0), 200.0, 1e-9));
        assert!(approx(scale.y_to_price(200.0, 400.0), 150.0, 1e-9));
        // Off-screen prices clamp to the plot edges.
        assert!(approx(scale.price_to_y(999.0, 400.0), 0.0, 1e-9));
        assert!(approx(scale.price_to_y(150.0, 0.0), 0.0, 1e-9));
        assert!(approx(scale.fraction(150.0), 0.5, 1e-12));
        assert!(approx(scale.price_at_fraction(0.25), 125.0, 1e-9));
    }

    #[test]
    fn logarithmic_scale_uses_ratios_and_decade_ticks() {
        let config = ScaleConfig::default()
            .with_padding(0.0)
            .with_kind(ScaleKind::Logarithmic);
        let scale = PriceScale::from_range(10.0, 1_000.0, config);
        assert_eq!(scale.kind, ScaleKind::Logarithmic);
        // Geometric midpoint of 10..1000 is 100.
        assert!(approx(scale.mid(), 100.0, 1e-6));
        let values: Vec<f64> = scale.ticks(6).iter().map(|tick| tick.value).collect();
        assert!(values.iter().any(|value| approx(*value, 100.0, 1e-9)));
        assert!(values.iter().any(|value| approx(*value, 500.0, 1e-9)));
        // Non-positive bounds cannot be logarithmic.
        let fallback = PriceScale::with_kind(-5.0, 100.0, ScaleKind::Logarithmic);
        assert_eq!(fallback.kind, ScaleKind::Linear);
    }

    #[test]
    fn include_zero_and_expansion_behave() {
        let config = ScaleConfig {
            include_zero: true,
            ..ScaleConfig::default().with_padding(0.0)
        };
        let scale = PriceScale::from_values(&[40.0, 60.0], config);
        assert!(scale.min <= 0.0);
        assert!(scale.contains(0.0));

        let base = PriceScale::new(100.0, 110.0);
        let same = base.expanded_to_include(105.0);
        assert!(approx(same.min, 100.0, 1e-9));
        let grown = base.expanded_to_include(130.0);
        assert!(grown.contains(130.0) && grown.max > 130.0);
        let merged = base.merged(&PriceScale::new(90.0, 105.0));
        assert!(approx(merged.min, 90.0, 1e-9));
        assert!(approx(merged.max, 110.0, 1e-9));
    }

    #[test]
    fn zoom_and_pan_keep_anchor_and_span() {
        let scale = PriceScale::new(100.0, 200.0);
        let zoomed = scale.zoomed(2.0, 0.5);
        assert!(approx(zoomed.span(), 50.0, 1e-9));
        assert!(approx(zoomed.mid(), 150.0, 1e-9));
        let panned = scale.panned(0.1);
        assert!(approx(panned.min, 110.0, 1e-9));
        assert!(approx(panned.span(), 100.0, 1e-9));
        assert!(approx(scale.zoomed(f64::NAN, 0.5).span(), 100.0, 1e-9));
    }

    #[test]
    fn tick_formatting_matches_step_decimals() {
        assert_eq!(decimals_for_step(500.0), 0);
        assert_eq!(decimals_for_step(2.5), 1);
        assert_eq!(decimals_for_step(0.05), 2);
        assert_eq!(decimals_for_step(0.001), 3);
        assert_eq!(format_tick_value(97_500.0, 500.0), "97500");
        assert_eq!(format_tick_value(1.5, 0.5), "1.5");
        assert_eq!(format_tick_value(-0.0, 1.0), "0");
        assert_eq!(format_tick_value(f64::NAN, 1.0), "-");
        assert!(approx(minor_step(500.0), 100.0, 1e-9));
        assert!(approx(minor_step(200.0), 50.0, 1e-9));
    }

    #[test]
    fn minor_ticks_and_grid_lines_are_consistent() {
        let scale = PriceScale::new(100.0, 200.0);
        let all = scale.ticks_with_minor(5);
        assert!(all.len() > scale.ticks(5).len());
        assert!(all.iter().any(|tick| tick.is_major));
        assert!(all.iter().any(|tick| !tick.is_major));
        let lines = scale.grid_lines(5, 300.0);
        assert_eq!(lines.len(), scale.ticks(5).len());
        for line in &lines {
            assert!((0.0..=300.0).contains(&line.y));
        }
        let labels = scale.tick_labels(5);
        assert_eq!(labels.len(), lines.len());
    }

    #[test]
    fn high_low_builder_covers_candles() {
        let highs = [101.0, 103.0, f64::NAN];
        let lows = [99.0, 100.0];
        let scale = PriceScale::from_high_low(&highs, &lows, ScaleConfig::default());
        assert!(scale.min < 99.0);
        assert!(scale.max > 103.0);
        let empty = PriceScale::from_high_low(&[], &[], ScaleConfig::default());
        assert!(empty.min < empty.max);
    }
}
