//! Out-of-sample (OOS) equity chart points scaling model.
//!
//! Pure display logic for the walk-forward panel: maps a compounded
//! OOS equity series (near `1.0` start, long-only, fees/slippage
//! applied) and optional buy-and-hold onto pixel points in a rect,
//! one shared vertical scale, plus fold separators (train 30d /
//! test 7d / step 7d), `1.0` baseline, ticks and hover lookup.
//! Display only, no profit claim: measured OOS on recorded BTCUSDT
//! 15m was about -18% at 15 bps/side vs about -24% buy-and-hold;
//! past OOS does not predict future returns. Bad inputs never panic.

/// Tunable inputs for building an [`OosChartModel`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OosChartConfig {
    pub padding_fraction: f64,
    pub include_baseline: bool,
    pub target_ticks: usize,
}
impl Default for OosChartConfig {
    fn default() -> Self {
        Self {
            padding_fraction: 0.08,
            include_baseline: true,
            target_ticks: 5,
        }
    }
}
impl OosChartConfig {
    /// Returns a copy with every field clamped to a safe range.
    pub fn sanitized(self) -> Self {
        let raw = self.padding_fraction;
        let padding_fraction = if raw.is_finite() {
            raw.clamp(0.0, 0.5)
        } else {
            0.08
        };
        Self {
            padding_fraction,
            target_ticks: self.target_ticks.clamp(2, 12),
            ..self
        }
    }
}

/// Plot rectangle in pixels; sanitised on construction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
impl ChartRect {
    /// Creates a rectangle, repairing non-finite/degenerate fields.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        let origin = |v: f64| if v.is_finite() { v } else { 0.0 };
        let size = |v: f64| if v.is_finite() && v > 0.0 { v } else { 1.0 };
        Self {
            x: origin(x),
            y: origin(y),
            width: size(width),
            height: size(height),
        }
    }
}

/// One scaled chart point, ready to draw in a polyline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaledPoint {
    pub index: usize,
    pub equity: f64,
    pub x: f64,
    pub y: f64,
}

/// One labelled equity axis tick.
#[derive(Debug, Clone, PartialEq)]
pub struct EquityTick {
    pub value: f64,
    pub label: String,
    pub y: f64,
}

/// Scaled OOS chart; `min_equity < max_equity`, points inside `rect`.
#[derive(Debug, Clone, PartialEq)]
pub struct OosChartModel {
    pub points: Vec<ScaledPoint>,
    pub buy_hold_points: Vec<ScaledPoint>,
    pub min_equity: f64,
    pub max_equity: f64,
    pub baseline_y: Option<f64>,
    pub fold_separator_xs: Vec<f64>,
    pub ticks: Vec<EquityTick>,
    pub rect: ChartRect,
    pub sample_count: usize,
}
impl OosChartModel {
    /// Builds from strategy + optional buy-and-hold series.
    /// `fold_starts` = index where each test fold begins (out-of-range
    /// ignored); shared range covers both series and the baseline.
    pub fn build(
        equities: &[f64],
        buy_hold: &[f64],
        fold_starts: &[usize],
        rect: ChartRect,
        config: OosChartConfig,
    ) -> Self {
        let config = config.sanitized();
        let rect = ChartRect::new(rect.x, rect.y, rect.width, rect.height);
        let sample_count = equities.len().max(buy_hold.len());
        let (min_equity, max_equity) = equity_range(equities, buy_hold, config);
        let scale = |series: &[f64]| -> Vec<ScaledPoint> {
            series
                .iter()
                .enumerate()
                .filter(|(_, equity)| equity.is_finite())
                .map(|(index, equity)| ScaledPoint {
                    index,
                    equity: *equity,
                    x: x_for_index(index, sample_count, rect),
                    y: y_for_equity(*equity, min_equity, max_equity, rect),
                })
                .collect()
        };
        let baseline_y = (min_equity..=max_equity)
            .contains(&1.0)
            .then(|| y_for_equity(1.0, min_equity, max_equity, rect));
        let mut fold_separator_xs: Vec<f64> = fold_starts
            .iter()
            .filter(|start| **start > 0 && **start < sample_count)
            .map(|start| x_for_index(*start, sample_count, rect))
            .collect();
        fold_separator_xs.sort_by(|a, b| a.total_cmp(b));
        fold_separator_xs.dedup_by(|a, b| (*a - *b).abs() < f64::EPSILON);
        Self {
            points: scale(equities),
            buy_hold_points: scale(buy_hold),
            min_equity,
            max_equity,
            baseline_y,
            fold_separator_xs,
            ticks: equity_ticks(min_equity, max_equity, rect, config.target_ticks),
            rect,
            sample_count,
        }
    }

    /// Strategy point nearest pixel `x` (hover), if any.
    pub fn nearest_point(&self, x: f64) -> Option<ScaledPoint> {
        if !x.is_finite() {
            return None;
        }
        self.points
            .iter()
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .copied()
    }

    /// Equity at pixel `y` (inverse y scaling), clamped to range.
    pub fn equity_at_y(&self, y: f64) -> f64 {
        if !y.is_finite() {
            return self.min_equity;
        }
        let fraction = ((y - self.rect.y) / self.rect.height).clamp(0.0, 1.0);
        self.max_equity - fraction * (self.max_equity - self.min_equity)
    }
}

/// Padded range covering both series (baseline-centred if empty).
pub fn equity_range(equities: &[f64], buy_hold: &[f64], config: OosChartConfig) -> (f64, f64) {
    let config = config.sanitized();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for value in equities.iter().chain(buy_hold.iter()) {
        if value.is_finite() {
            lo = lo.min(*value);
            hi = hi.max(*value);
        }
    }
    if lo > hi {
        return (0.9, 1.1);
    }
    if config.include_baseline {
        lo = lo.min(1.0);
        hi = hi.max(1.0);
    }
    if hi - lo <= 0.0 {
        let half = (lo.abs() * 0.01).max(0.01);
        lo -= half;
        hi += half;
    }
    let pad = (hi - lo) * config.padding_fraction;
    (lo - pad, hi + pad)
}

/// Pixel x for sample `index`; a single sample is centred.
pub fn x_for_index(index: usize, sample_count: usize, rect: ChartRect) -> f64 {
    if sample_count <= 1 {
        return rect.x + rect.width / 2.0;
    }
    rect.x + index.min(sample_count - 1) as f64 / (sample_count - 1) as f64 * rect.width
}

/// Pixel y for an equity in `min..=max`, clamped; higher = top.
pub fn y_for_equity(equity: f64, min: f64, max: f64, rect: ChartRect) -> f64 {
    if !equity.is_finite() || !min.is_finite() || !max.is_finite() || max <= min {
        return rect.y + rect.height;
    }
    rect.y + (1.0 - ((equity - min) / (max - min)).clamp(0.0, 1.0)) * rect.height
}

/// Signed percent vs `1.0`: `0.82` -> `"-18%"`, non-finite -> `"-"`.
pub fn format_equity_percent(equity: f64) -> String {
    if !equity.is_finite() {
        return "-".to_string();
    }
    let percent = (equity - 1.0) * 100.0;
    if percent.abs() < 0.05 {
        "0%".to_string()
    } else if percent > 0.0 {
        format!("+{percent:.0}%")
    } else {
        format!("{percent:.0}%")
    }
}

/// Nice-number ticks inside `min..=max`, bottom to top, max 50.
pub fn equity_ticks(min: f64, max: f64, rect: ChartRect, target_ticks: usize) -> Vec<EquityTick> {
    if !min.is_finite() || !max.is_finite() || max <= min {
        return Vec::new();
    }
    let step = nice_step((max - min) / target_ticks.clamp(1, 50) as f64);
    let (start, end) = ((min / step).ceil(), (max / step).floor());
    if !start.is_finite() || !end.is_finite() || end < start {
        return Vec::new();
    }
    let count = ((end - start) as usize).saturating_add(1).min(50);
    (0..count)
        .map(|offset| (start + offset as f64) * step)
        .filter(|value| value.is_finite())
        .map(|value| EquityTick {
            value,
            label: format_equity_percent(value),
            y: y_for_equity(value, min, max, rect),
        })
        .collect()
}

/// Rounds a raw step up to 1/2/2.5/5 x power of ten; bad input -> `0.1`.
pub fn nice_step(raw_step: f64) -> f64 {
    if !raw_step.is_finite() || raw_step <= 0.0 {
        return 0.1;
    }
    let magnitude = 10_f64.powf(raw_step.log10().floor());
    if !magnitude.is_finite() || magnitude <= 0.0 {
        return 0.1;
    }
    let normalized = raw_step / magnitude;
    let mantissa = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .find(|candidate| normalized <= *candidate)
        .unwrap_or(10.0);
    let step = mantissa * magnitude;
    if step.is_finite() && step > 0.0 {
        step
    } else {
        0.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() <= 1e-9
    }
    fn rect() -> ChartRect {
        ChartRect::new(10.0, 20.0, 400.0, 200.0)
    }
    fn build(equities: &[f64], buy_hold: &[f64], folds: &[usize]) -> OosChartModel {
        OosChartModel::build(equities, buy_hold, folds, rect(), OosChartConfig::default())
    }

    #[test]
    fn declining_oos_series_scales_inside_rect() {
        // Shape of the measured result: 1.0 down to about 0.82.
        let model = build(&[1.0, 0.95, 0.90, 0.86, 0.82], &[], &[]);
        assert_eq!(model.points.len(), 5);
        assert!(approx(model.points[0].x, 10.0) && approx(model.points[4].x, 410.0));
        assert!(model.points[4].y > model.points[0].y); // loss moves down-screen
        assert!(model
            .points
            .iter()
            .all(|p| (10.0..=410.0).contains(&p.x) && p.y <= 220.0));
        assert!(approx(model.points[4].equity, 0.82));
        let model = build(&[0.90, 0.85, 0.82], &[], &[]);
        assert!(model.min_equity < 0.82 && model.max_equity > 1.0);
        let baseline_y = model.baseline_y.unwrap_or(-1.0);
        assert!((20.0..=220.0).contains(&baseline_y));
        assert!(model.points.iter().all(|p| p.y > baseline_y));
        assert!(approx(model.equity_at_y(baseline_y), 1.0));
    }

    #[test]
    fn buy_hold_shares_the_same_scale() {
        let model = build(&[1.0, 0.90, 0.82], &[1.0, 0.85, 0.76], &[]);
        assert_eq!(model.buy_hold_points.len(), 3);
        assert!(model.min_equity < 0.76); // range covers the lower trough
        assert!(approx(model.points[0].y, model.buy_hold_points[0].y));
        assert!(model.points[2].y < model.buy_hold_points[2].y);
    }

    #[test]
    fn fold_separators_sorted_deduped_in_range() {
        let model = build(&[1.0; 100], &[], &[70, 0, 30, 30, 100, 55]);
        assert_eq!(model.fold_separator_xs.len(), 3);
        assert!(model
            .fold_separator_xs
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
        assert!(approx(
            model.fold_separator_xs[0],
            x_for_index(30, 100, rect())
        ));
        assert!(model
            .fold_separator_xs
            .iter()
            .all(|x| (10.0..=410.0).contains(x)));
    }

    #[test]
    fn empty_flat_and_non_finite_inputs_are_safe() {
        let empty = build(&[], &[], &[]);
        assert!(empty.points.is_empty() && empty.min_equity < empty.max_equity);
        assert!(empty.nearest_point(100.0).is_none());
        let flat = build(&[1.0, 1.0], &[], &[]);
        assert!(flat.min_equity < 1.0 && flat.max_equity > 1.0);
        assert!(approx(flat.points[0].y, flat.points[1].y));
        let junk = build(&[1.0, f64::NAN, f64::INFINITY, 0.9], &[], &[]);
        assert_eq!(junk.points.len(), 2);
        assert_eq!(junk.points[1].index, 3); // original time axis kept
        assert!(approx(junk.points[1].x, 410.0));
        let bad = ChartRect::new(f64::NAN, f64::INFINITY, 0.0, -5.0);
        assert!(approx(bad.x, 0.0) && approx(bad.width, 1.0) && approx(bad.height, 1.0));
        let raw = OosChartConfig {
            padding_fraction: f64::NAN,
            ..OosChartConfig::default()
        };
        let raw = OosChartConfig {
            target_ticks: 999,
            ..raw
        };
        let config = raw.sanitized();
        assert!(approx(config.padding_fraction, 0.08));
        assert_eq!(config.target_ticks, 12);
        let model = OosChartModel::build(&[1.0, 0.9], &[], &[], bad, config);
        assert!(model.points.iter().all(|p| p.y.is_finite()));
    }

    #[test]
    fn nearest_point_and_inverse_mapping_work() {
        let model = build(&[1.0, 0.95, 0.90, 0.85, 0.82], &[], &[]);
        assert_eq!(model.nearest_point(405.0).map(|p| p.index), Some(4));
        assert_eq!(model.nearest_point(-100.0).map(|p| p.index), Some(0));
        assert!(model.nearest_point(f64::NAN).is_none());
        for point in &model.points {
            assert!(approx(model.equity_at_y(point.y), point.equity));
        }
        assert!(approx(x_for_index(0, 1, rect()), 210.0)); // single sample centred
    }

    #[test]
    fn ticks_and_percent_labels_are_honest() {
        assert_eq!(format_equity_percent(0.82), "-18%");
        assert_eq!(format_equity_percent(0.76), "-24%");
        assert_eq!(format_equity_percent(1.0), "0%");
        assert_eq!(format_equity_percent(1.10), "+10%");
        assert!(approx(nice_step(0.03), 0.05) && approx(nice_step(0.0), 0.1));
        let model = build(&[1.0, 0.82], &[], &[]);
        assert!(!model.ticks.is_empty());
        assert!(model
            .ticks
            .windows(2)
            .all(|pair| pair[0].value < pair[1].value));
        assert!(model.ticks.iter().any(|tick| tick.label == "0%"));
        for tick in &model.ticks {
            assert!(tick.value >= model.min_equity && tick.value <= model.max_equity);
            assert!((20.0..=220.0).contains(&tick.y) && !tick.label.is_empty());
        }
    }
}
