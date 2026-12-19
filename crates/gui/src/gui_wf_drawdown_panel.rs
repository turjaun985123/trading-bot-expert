//! Walk-forward out-of-sample drawdown panel model.
//!
//! Pure view-model logic: turns an OOS equity curve from a walk-forward
//! backtest (e.g. BTCUSDT 15m MA-crossover, train 30d / test 7d / step 7d,
//! parameters selected on train data only) into a drawdown series and
//! display-ready rows. No I/O. Drawdowns are percent at or below zero
//! (`-12.5` = 12.5% below the running peak); invalid equity points are
//! dropped. No profitability claim: recorded-data outcomes under stated
//! fee/slippage assumptions are not a forecast.

/// Honesty footnote shown under the drawdown panel.
pub const DRAWDOWN_FOOTNOTE: &str = "Out-of-sample walk-forward drawdown on recorded data. \
Fees and slippage affect every figure; past simulated results do not predict future returns.";

/// Coarse severity bucket for a drawdown magnitude; also the row tone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrawdownSeverity {
    Negligible,
    Mild,
    Moderate,
    Severe,
    Extreme,
}

impl DrawdownSeverity {
    /// Classifies a drawdown percent value (zero or negative).
    pub fn from_drawdown_pct(drawdown_pct: f64) -> Self {
        let depth = if drawdown_pct.is_finite() {
            drawdown_pct.abs()
        } else {
            0.0
        };
        if depth < 1.0 {
            Self::Negligible
        } else if depth < 5.0 {
            Self::Mild
        } else if depth < 10.0 {
            Self::Moderate
        } else if depth < 20.0 {
            Self::Severe
        } else {
            Self::Extreme
        }
    }

    /// Stable lowercase name for labels, logs, and tests.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Negligible => "negligible",
            Self::Mild => "mild",
            Self::Moderate => "moderate",
            Self::Severe => "severe",
            Self::Extreme => "extreme",
        }
    }
}

/// One equity point annotated with drawdown: `timestamp_ms` is the bar
/// time (Unix epoch ms, UTC), `peak_equity` the highest equity so far,
/// and `drawdown_pct` the percent below that peak (at or below zero).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownPoint {
    pub timestamp_ms: i64,
    pub equity: f64,
    pub peak_equity: f64,
    pub drawdown_pct: f64,
}

/// One display-ready row: label, formatted value, optional detail, and
/// the severity the GUI layer maps to a colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawdownRow {
    pub label: String,
    pub value: String,
    pub detail: Option<String>,
    pub severity: DrawdownSeverity,
}

/// Drawdown panel model built from an OOS equity curve.
#[derive(Debug, Clone, PartialEq)]
pub struct WfDrawdownPanel {
    /// Annotated drawdown series, in bar order.
    pub points: Vec<DrawdownPoint>,
    /// Deepest peak-to-trough drawdown, percent (zero or negative).
    pub max_drawdown_pct: f64,
    peak_index: Option<usize>,
    trough_index: Option<usize>,
    recovery_index: Option<usize>,
    longest_underwater_bars: usize,
}

impl WfDrawdownPanel {
    /// Builds the panel from `(timestamp_ms, equity)` pairs in bar
    /// order, dropping invalid points and preserving the rest as given.
    pub fn from_equity(curve: &[(i64, f64)]) -> Self {
        let mut points: Vec<DrawdownPoint> = Vec::with_capacity(curve.len());
        let (mut peak_equity, mut peak_at) = (f64::MIN_POSITIVE, 0_usize);
        let mut max_drawdown_pct = 0.0_f64;
        let (mut peak_index, mut trough_index) = (None, None);
        for &(timestamp_ms, equity) in curve {
            if !equity.is_finite() || equity <= 0.0 {
                continue;
            }
            if equity >= peak_equity {
                peak_equity = equity;
                peak_at = points.len();
            }
            let drawdown_pct = (equity / peak_equity - 1.0) * 100.0;
            if drawdown_pct < max_drawdown_pct {
                max_drawdown_pct = drawdown_pct;
                peak_index = Some(peak_at);
                trough_index = Some(points.len());
            }
            points.push(DrawdownPoint {
                timestamp_ms,
                equity,
                peak_equity,
                drawdown_pct,
            });
        }
        let recovery_index = match (peak_index, trough_index) {
            (Some(peak), Some(trough)) => points[trough + 1..]
                .iter()
                .position(|point| point.equity >= points[peak].equity)
                .map(|offset| trough + 1 + offset),
            _ => None,
        };
        let (mut longest, mut run) = (0_usize, 0_usize);
        for point in &points {
            run = if point.drawdown_pct < -1e-12 {
                run + 1
            } else {
                0
            };
            longest = longest.max(run);
        }
        Self {
            points,
            max_drawdown_pct,
            peak_index,
            trough_index,
            recovery_index,
            longest_underwater_bars: longest,
        }
    }

    /// Drawdown at the final bar in percent; zero for an empty curve.
    pub fn current_drawdown_pct(&self) -> f64 {
        self.points.last().map_or(0.0, |point| point.drawdown_pct)
    }

    /// True when the curve never recovered to its pre-trough peak.
    pub fn is_unrecovered(&self) -> bool {
        self.trough_index.is_some() && self.recovery_index.is_none()
    }

    /// Bars from the max-drawdown peak to recovery (or to the last bar
    /// when unrecovered); `None` when there was no drawdown.
    pub fn max_drawdown_duration_bars(&self) -> Option<usize> {
        let peak = self.peak_index?;
        let end = self
            .recovery_index
            .unwrap_or_else(|| self.points.len().saturating_sub(1));
        Some(end.saturating_sub(peak))
    }

    /// Fraction of bars spent below the running peak, in `0.0..=1.0`.
    pub fn underwater_fraction(&self) -> f64 {
        if self.points.is_empty() {
            return 0.0;
        }
        let underwater = self
            .points
            .iter()
            .filter(|p| p.drawdown_pct < -1e-12)
            .count();
        underwater as f64 / self.points.len() as f64
    }

    /// Downsampled `(x, drawdown_pct)` chart points with `x` in `0..=1`.
    /// Each bucket keeps its deepest point, so the trough is never
    /// smoothed away; every point is returned when the curve fits.
    pub fn chart_points(&self, max_points: usize) -> Vec<(f64, f64)> {
        let len = self.points.len();
        if len == 0 || max_points == 0 {
            return Vec::new();
        }
        let x_of = |index: usize| index as f64 / (len - 1).max(1) as f64;
        if len <= max_points {
            return self
                .points
                .iter()
                .enumerate()
                .map(|(i, p)| (x_of(i), p.drawdown_pct))
                .collect();
        }
        let mut out = Vec::with_capacity(max_points);
        for bucket in 0..max_points {
            let start = bucket * len / max_points;
            let end = ((bucket + 1) * len / max_points).max(start + 1).min(len);
            let worst = self.points[start..end]
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.drawdown_pct.total_cmp(&b.1.drawdown_pct));
            if let Some((offset, point)) = worst {
                out.push((x_of(start + offset), point.drawdown_pct));
            }
        }
        out
    }

    /// Display-ready rows summarising the drawdown.
    pub fn rows(&self) -> Vec<DrawdownRow> {
        let row = |label: &str, value: String, detail: Option<String>, severity| DrawdownRow {
            label: label.to_string(),
            value,
            detail,
            severity,
        };
        if self.points.is_empty() {
            return vec![row(
                "Max drawdown",
                "n/a".to_string(),
                Some("no out-of-sample equity points".to_string()),
                DrawdownSeverity::Negligible,
            )];
        }
        let span = match (self.peak_index, self.trough_index) {
            (Some(peak), Some(trough)) => Some(format!(
                "peak bar {peak} → trough bar {trough} ({})",
                DrawdownSeverity::from_drawdown_pct(self.max_drawdown_pct).as_str(),
            )),
            _ => None,
        };
        let recovery = match self.recovery_index {
            Some(index) => format!("recovered at bar {index}"),
            None if self.is_unrecovered() => "not recovered by end of OOS period".to_string(),
            None => "no drawdown".to_string(),
        };
        vec![
            row(
                "Max drawdown",
                format!("{:.2}%", self.max_drawdown_pct),
                span,
                DrawdownSeverity::from_drawdown_pct(self.max_drawdown_pct),
            ),
            row(
                "Current drawdown",
                format!("{:.2}%", self.current_drawdown_pct()),
                Some(recovery),
                DrawdownSeverity::from_drawdown_pct(self.current_drawdown_pct()),
            ),
            row(
                "Time underwater",
                format!("{:.1}% of bars", self.underwater_fraction() * 100.0),
                Some(format!(
                    "longest stretch {} bars; peak-to-recovery span {}",
                    self.longest_underwater_bars,
                    self.max_drawdown_duration_bars()
                        .map_or_else(|| "n/a".to_string(), |bars| format!("{bars} bars")),
                )),
                DrawdownSeverity::Negligible,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(equities: &[f64]) -> Vec<(i64, f64)> {
        equities
            .iter()
            .enumerate()
            .map(|(i, &e)| (i as i64 * 86_400_000, e))
            .collect()
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn max_drawdown_peak_trough_and_recovery() {
        let panel = WfDrawdownPanel::from_equity(&curve(&[100.0, 120.0, 90.0, 110.0, 121.0]));
        close(panel.max_drawdown_pct, -25.0);
        assert_eq!(panel.rows()[0].severity, DrawdownSeverity::Extreme);
        assert!(!panel.is_unrecovered());
        assert_eq!(panel.max_drawdown_duration_bars(), Some(3));
        close(panel.current_drawdown_pct(), 0.0);
    }

    #[test]
    fn unrecovered_drawdown_runs_to_last_bar() {
        let panel = WfDrawdownPanel::from_equity(&curve(&[100.0, 80.0, 90.0]));
        close(panel.max_drawdown_pct, -20.0);
        close(panel.current_drawdown_pct(), -10.0);
        assert!(panel.is_unrecovered());
        assert_eq!(panel.max_drawdown_duration_bars(), Some(2));
        close(panel.underwater_fraction(), 2.0 / 3.0);
    }

    #[test]
    fn rising_curve_has_no_drawdown() {
        let panel = WfDrawdownPanel::from_equity(&curve(&[100.0, 101.0, 102.0]));
        close(panel.max_drawdown_pct, 0.0);
        assert_eq!(panel.rows()[0].severity, DrawdownSeverity::Negligible);
        assert_eq!(panel.max_drawdown_duration_bars(), None);
        close(panel.underwater_fraction(), 0.0);
        assert!(panel.points.iter().all(|p| p.drawdown_pct >= -1e-12));
        assert_eq!(
            DrawdownSeverity::from_drawdown_pct(-1.0),
            DrawdownSeverity::Mild
        );
        assert_eq!(
            DrawdownSeverity::from_drawdown_pct(-10.0),
            DrawdownSeverity::Severe
        );
    }

    #[test]
    fn invalid_points_are_dropped_and_empty_is_safe() {
        let raw = vec![
            (0, 100.0),
            (1, f64::NAN),
            (2, -5.0),
            (3, f64::INFINITY),
            (4, 50.0),
        ];
        let panel = WfDrawdownPanel::from_equity(&raw);
        assert_eq!(panel.points.len(), 2);
        close(panel.max_drawdown_pct, -50.0);
        let empty = WfDrawdownPanel::from_equity(&[]);
        close(empty.current_drawdown_pct(), 0.0);
        assert!(empty.chart_points(10).is_empty());
        assert_eq!(empty.rows()[0].value, "n/a");
    }

    #[test]
    fn chart_points_downsample_keeping_trough() {
        let mut equities = vec![100.0; 100];
        equities[57] = 60.0;
        let panel = WfDrawdownPanel::from_equity(&curve(&equities));
        let chart = panel.chart_points(10);
        assert_eq!(chart.len(), 10);
        close(
            chart.iter().map(|&(_, dd)| dd).fold(0.0_f64, f64::min),
            -40.0,
        );
        assert!(chart.iter().all(|&(x, _)| (0.0..=1.0).contains(&x)));
        assert_eq!(panel.chart_points(200).len(), 100);
        assert!(panel.chart_points(0).is_empty());
    }

    #[test]
    fn rows_format_as_expected() {
        let panel = WfDrawdownPanel::from_equity(&curve(&[100.0, 82.0]));
        let rows = panel.rows();
        assert_eq!(rows[0].label, "Max drawdown");
        assert_eq!(rows[0].value, "-18.00%");
        assert_eq!(rows[0].severity, DrawdownSeverity::Severe);
        assert_eq!(
            rows[0].detail.as_deref(),
            Some("peak bar 0 → trough bar 1 (severe)")
        );
        assert!(rows[1]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("not recovered")));
    }
}
