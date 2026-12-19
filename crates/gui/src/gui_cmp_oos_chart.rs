//! Multi-strategy OOS equity curve view-model for the comparison panel.
//!
//! Pure display logic: takes per-fold out-of-sample returns for each
//! compared strategy (MA crossover, RSI mean-reversion, RSI plus a
//! regime filter, buy-and-hold benchmark), compounds each series
//! from a starting equity of `1.0`, and maps every curve onto one
//! shared normalized coordinate space (`x`: `0.0..=1.0` across the
//! fold axis, shorter series end early; `y`: `0.0` top/highest
//! equity to `1.0` bottom) so the GUI only has to draw polylines.
//!
//! Display only. Ending above `1.0` means that strategy's compounded
//! OOS return was positive after modelled costs in that recorded-
//! data run; it is not a profit claim and past OOS performance does
//! not predict future returns. Bad inputs (empty series, NaN,
//! infinities, returns at or below -100%) are repaired, not fatal.

/// Which compared strategy a curve belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpStrategyKind {
    MaCrossover,
    RsiReversion,
    RsiRegime,
    BuyAndHold,
}

impl CmpStrategyKind {
    /// Short legend label for this strategy kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::MaCrossover => "MA crossover",
            Self::RsiReversion => "RSI reversion",
            Self::RsiRegime => "RSI + regime",
            Self::BuyAndHold => "Buy & hold",
        }
    }

    /// True only for the benchmark, which is never a "winner".
    pub fn is_benchmark(self) -> bool {
        matches!(self, Self::BuyAndHold)
    }
}

/// Tunable inputs for building a [`CmpOosChartModel`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CmpChartConfig {
    pub padding_fraction: f64,
    pub include_baseline: bool,
    pub target_ticks: usize,
}

impl Default for CmpChartConfig {
    fn default() -> Self {
        Self {
            padding_fraction: 0.08,
            include_baseline: true,
            target_ticks: 5,
        }
    }
}

impl CmpChartConfig {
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

/// One strategy's per-fold OOS returns, as handed to the chart.
/// `fold_returns[i]` is test fold `i`'s net return after fees and
/// slippage, e.g. `-0.012` for a -1.2% fold.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpSeriesInput {
    pub kind: CmpStrategyKind,
    pub label: String,
    pub fold_returns: Vec<f64>,
}

impl CmpSeriesInput {
    /// Creates an input labelled with the kind's default label.
    pub fn new(kind: CmpStrategyKind, fold_returns: Vec<f64>) -> Self {
        Self {
            kind,
            label: kind.label().to_string(),
            fold_returns,
        }
    }

    /// Creates an input with a caller-supplied legend label.
    pub fn with_label(
        kind: CmpStrategyKind,
        label: impl Into<String>,
        fold_returns: Vec<f64>,
    ) -> Self {
        Self {
            kind,
            label: label.into(),
            fold_returns,
        }
    }
}

/// One plotted point on a strategy curve, ready to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CmpPoint {
    pub fold_index: usize,
    pub x: f64,
    pub y: f64,
    pub equity: f64,
}

/// One strategy's fully scaled curve plus its summary verdicts.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpStrategyCurve {
    pub kind: CmpStrategyKind,
    pub label: String,
    pub points: Vec<CmpPoint>,
    pub final_equity: f64,
    pub total_return: f64,
    pub max_drawdown: f64,
    pub passes_gate: bool,
    pub rank: usize,
}

/// One labelled horizontal equity tick.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpTick {
    pub value: f64,
    pub y: f64,
    pub label: String,
}

/// The complete comparison chart: every curve on one shared scale.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpOosChartModel {
    pub curves: Vec<CmpStrategyCurve>,
    pub baseline_y: Option<f64>,
    pub ticks: Vec<CmpTick>,
    pub equity_min: f64,
    pub equity_max: f64,
    pub fold_count: usize,
}

/// Repairs one fold return: non-finite becomes flat, and the value
/// is clamped so equity can neither go negative nor explode.
fn sanitize_return(raw: f64) -> f64 {
    if raw.is_finite() {
        raw.clamp(-0.9999, 10.0)
    } else {
        0.0
    }
}

/// Compounds fold returns into an equity series starting at `1.0`.
fn compound(fold_returns: &[f64]) -> Vec<f64> {
    let mut equity = 1.0_f64;
    let mut series = Vec::with_capacity(fold_returns.len() + 1);
    series.push(equity);
    for raw in fold_returns {
        equity = (equity * (1.0 + sanitize_return(*raw))).max(1e-9);
        series.push(equity);
    }
    series
}

/// Worst peak-to-trough fall of an equity series, as a fraction.
fn max_drawdown(series: &[f64]) -> f64 {
    let mut peak = f64::MIN;
    let mut worst = 0.0_f64;
    for value in series {
        peak = peak.max(*value);
        if peak > 0.0 {
            worst = worst.max(1.0 - value / peak);
        }
    }
    worst.clamp(0.0, 1.0)
}

impl CmpOosChartModel {
    /// Builds the model from per-strategy fold returns. All curves
    /// share one vertical scale (plus the `1.0` baseline when
    /// configured), so they are directly comparable by eye.
    pub fn build(inputs: &[CmpSeriesInput], config: CmpChartConfig) -> Self {
        let config = config.sanitized();
        let fold_count = inputs
            .iter()
            .map(|i| i.fold_returns.len())
            .max()
            .unwrap_or(0);
        let series: Vec<Vec<f64>> = inputs.iter().map(|i| compound(&i.fold_returns)).collect();

        let mut equity_min = f64::MAX;
        let mut equity_max = f64::MIN;
        for values in &series {
            for value in values {
                equity_min = equity_min.min(*value);
                equity_max = equity_max.max(*value);
            }
        }
        if config.include_baseline || series.is_empty() {
            equity_min = equity_min.min(1.0);
            equity_max = equity_max.max(1.0);
        }
        if equity_max - equity_min < 1e-9 {
            equity_min -= 0.01;
            equity_max += 0.01;
        }
        let pad = (equity_max - equity_min) * config.padding_fraction;
        equity_min -= pad;
        equity_max += pad;
        let span = equity_max - equity_min;
        let to_y = |equity: f64| ((equity_max - equity) / span).clamp(0.0, 1.0);

        let mut curves: Vec<CmpStrategyCurve> = inputs
            .iter()
            .zip(series.iter())
            .map(|(input, values)| {
                let points = values
                    .iter()
                    .enumerate()
                    .map(|(index, equity)| CmpPoint {
                        fold_index: index,
                        x: if fold_count == 0 {
                            0.0
                        } else {
                            index as f64 / fold_count as f64
                        },
                        y: to_y(*equity),
                        equity: *equity,
                    })
                    .collect();
                let final_equity = values.last().copied().unwrap_or(1.0);
                CmpStrategyCurve {
                    kind: input.kind,
                    label: input.label.clone(),
                    points,
                    final_equity,
                    total_return: final_equity - 1.0,
                    max_drawdown: max_drawdown(values),
                    passes_gate: final_equity > 1.0,
                    rank: 0,
                }
            })
            .collect();

        let mut order: Vec<usize> = (0..curves.len()).collect();
        order.sort_by(|a, b| {
            curves[*b]
                .final_equity
                .partial_cmp(&curves[*a].final_equity)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for (position, index) in order.iter().enumerate() {
            curves[*index].rank = position + 1;
        }

        let ticks = (0..config.target_ticks)
            .map(|i| {
                let fraction = i as f64 / (config.target_ticks - 1) as f64;
                let value = equity_max - fraction * span;
                CmpTick {
                    value,
                    y: fraction,
                    label: format!("{:+.0}%", (value - 1.0) * 100.0),
                }
            })
            .collect();

        Self {
            curves,
            baseline_y: if config.include_baseline {
                Some(to_y(1.0))
            } else {
                None
            },
            ticks,
            equity_min,
            equity_max,
            fold_count,
        }
    }

    /// Highest-final-equity non-benchmark curve, if any exists.
    /// Best of the set does not imply it passed the gate or will profit.
    pub fn best_strategy(&self) -> Option<&CmpStrategyCurve> {
        self.curves
            .iter()
            .filter(|curve| !curve.kind.is_benchmark())
            .max_by(|a, b| {
                a.final_equity
                    .partial_cmp(&b.final_equity)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    /// True if at least one non-benchmark strategy passed the gate.
    pub fn any_strategy_passes(&self) -> bool {
        self.curves
            .iter()
            .any(|curve| !curve.kind.is_benchmark() && curve.passes_gate)
    }

    /// Legend labels ordered by rank, best final equity first.
    pub fn ranked_labels(&self) -> Vec<&str> {
        let mut ranked: Vec<&CmpStrategyCurve> = self.curves.iter().collect();
        ranked.sort_by_key(|curve| curve.rank);
        ranked.iter().map(|curve| curve.label.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn sample_inputs() -> Vec<CmpSeriesInput> {
        vec![
            CmpSeriesInput::new(CmpStrategyKind::MaCrossover, vec![0.10, -0.05, 0.02]),
            CmpSeriesInput::new(CmpStrategyKind::RsiReversion, vec![-0.04, -0.04, -0.04]),
            CmpSeriesInput::new(CmpStrategyKind::BuyAndHold, vec![0.20, 0.10, -0.10]),
        ]
    }

    #[test]
    fn compounds_fold_returns_from_unit_equity() {
        let model = CmpOosChartModel::build(&sample_inputs(), CmpChartConfig::default());
        let ma = &model.curves[0];
        assert_eq!(ma.points.len(), 4);
        approx(ma.points[0].equity, 1.0);
        approx(ma.points[1].equity, 1.10);
        approx(ma.final_equity, 1.10 * 0.95 * 1.02);
        approx(ma.total_return, ma.final_equity - 1.0);
        assert_eq!(model.fold_count, 3);
        approx(ma.points[3].x, 1.0);
    }

    #[test]
    fn gate_requires_positive_compounded_return() {
        let model = CmpOosChartModel::build(&sample_inputs(), CmpChartConfig::default());
        assert!(model.curves[0].passes_gate);
        assert!(!model.curves[1].passes_gate);
        assert!(model.any_strategy_passes());

        let losing = vec![CmpSeriesInput::new(
            CmpStrategyKind::RsiRegime,
            vec![-0.01, 0.005],
        )];
        let model = CmpOosChartModel::build(&losing, CmpChartConfig::default());
        assert!(!model.any_strategy_passes());
    }

    #[test]
    fn shared_scale_puts_higher_equity_higher_on_plot() {
        let model = CmpOosChartModel::build(&sample_inputs(), CmpChartConfig::default());
        let ma_final = model.curves[0].points[3];
        let rsi_final = model.curves[1].points[3];
        assert!(ma_final.equity > rsi_final.equity);
        assert!(ma_final.y < rsi_final.y);
        for curve in &model.curves {
            for point in &curve.points {
                assert!((0.0..=1.0).contains(&point.x));
                assert!((0.0..=1.0).contains(&point.y));
            }
        }
        let baseline = model.baseline_y.expect("baseline in scale");
        assert!((0.0..=1.0).contains(&baseline));
        assert!(model.equity_min < 1.0 && model.equity_max > 1.0);
    }

    #[test]
    fn ranking_and_best_exclude_benchmark_from_winner() {
        let model = CmpOosChartModel::build(&sample_inputs(), CmpChartConfig::default());
        // Buy & hold ends highest overall but is only the benchmark.
        assert_eq!(model.curves[2].rank, 1);
        assert_eq!(model.curves[0].rank, 2);
        assert_eq!(model.curves[1].rank, 3);
        let best = model.best_strategy().expect("a strategy exists");
        assert_eq!(best.kind, CmpStrategyKind::MaCrossover);
        assert_eq!(
            model.ranked_labels(),
            vec!["Buy & hold", "MA crossover", "RSI reversion"]
        );
    }

    #[test]
    fn drawdown_measures_worst_peak_to_trough() {
        let inputs = vec![CmpSeriesInput::new(
            CmpStrategyKind::MaCrossover,
            vec![0.50, -0.40, 0.10],
        )];
        let model = CmpOosChartModel::build(&inputs, CmpChartConfig::default());
        // Peak 1.5, trough 0.9: drawdown 40%.
        approx(model.curves[0].max_drawdown, 0.40);
    }

    #[test]
    fn bad_returns_are_repaired_not_fatal() {
        let inputs = vec![CmpSeriesInput::new(
            CmpStrategyKind::RsiReversion,
            vec![f64::NAN, f64::INFINITY, -2.0, 0.05],
        )];
        let model = CmpOosChartModel::build(&inputs, CmpChartConfig::default());
        let curve = &model.curves[0];
        approx(curve.points[1].equity, 1.0);
        approx(curve.points[2].equity, 1.0);
        assert!(curve.points[3].equity > 0.0);
        assert!(curve.final_equity.is_finite());
        assert!(!curve.passes_gate);
    }

    #[test]
    fn empty_and_shorter_series_still_render() {
        let model = CmpOosChartModel::build(&[], CmpChartConfig::default());
        assert!(model.curves.is_empty());
        assert_eq!(model.fold_count, 0);
        assert!(model.best_strategy().is_none());
        assert!(!model.ticks.is_empty());

        let inputs = vec![
            CmpSeriesInput::new(CmpStrategyKind::MaCrossover, vec![0.01; 4]),
            CmpSeriesInput::with_label(CmpStrategyKind::RsiRegime, "short", vec![0.01]),
        ];
        let model = CmpOosChartModel::build(&inputs, CmpChartConfig::default());
        assert_eq!(model.curves[1].label, "short");
        let last = model.curves[1].points.last().expect("points exist");
        approx(last.x, 0.25);
    }

    #[test]
    fn ticks_span_scale_with_percent_labels() {
        let config = CmpChartConfig {
            target_ticks: 5,
            ..CmpChartConfig::default()
        };
        let model = CmpOosChartModel::build(&sample_inputs(), config);
        assert_eq!(model.ticks.len(), 5);
        approx(model.ticks[0].value, model.equity_max);
        approx(model.ticks[4].value, model.equity_min);
        assert!(model.ticks[0].label.ends_with('%'));
        assert!(model.ticks[0].y < model.ticks[4].y);

        let config = CmpChartConfig {
            padding_fraction: f64::NAN,
            include_baseline: false,
            target_ticks: 999,
        }
        .sanitized();
        approx(config.padding_fraction, 0.08);
        assert_eq!(config.target_ticks, 12);
        let model = CmpOosChartModel::build(&sample_inputs(), config);
        assert!(model.baseline_y.is_none());
    }
}
