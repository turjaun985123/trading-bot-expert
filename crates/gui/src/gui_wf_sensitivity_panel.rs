//! Walk-forward cost-sensitivity panel rows model: pure view-model showing
//! how out-of-sample (OOS) results change as assumed total cost per side
//! (fees + slippage, bps) varies. `_pct` fields are percent units; cost is
//! charged each side (round trip pays twice); default 15 bps/side
//! (10 fees + 5 slippage), standard sweep 0/5/10/15/20. Non-finite inputs
//! render as `n/a`. No profitability claim: 0 bps is not achievable.

/// Default total cost assumption per side, in basis points.
pub const DEFAULT_COST_BPS_PER_SIDE: f64 = 15.0;

/// Standard cost levels swept by the panel, in bps per side.
pub const STANDARD_COST_LEVELS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Honesty footnote shown under every sensitivity panel.
pub const SENSITIVITY_FOOTNOTE: &str = "Sensitivity only — each row replays the same \
    out-of-sample folds at a different assumed cost per side. The 0 bps row ignores \
    fees and slippage and is not achievable; past simulated results do not predict \
    future returns.";

/// Semantic tone of a row, mapped to colours by the GUI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SensitivityTone {
    /// OOS return is positive.
    Positive,
    /// OOS return is negative.
    Negative,
    /// OOS return is zero, near zero, or unknown.
    Neutral,
}

/// One measured sensitivity point supplied by the engine layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensitivityPoint {
    /// Total assumed cost per side (fees + slippage), in basis points.
    pub cost_bps_per_side: f64,
    /// Compounded OOS return at this cost level, in percent units.
    pub oos_return_pct: f64,
    /// Worst OOS drawdown in percent units (positive magnitude), if measured.
    pub max_drawdown_pct: Option<f64>,
    /// Number of closed OOS trades at this cost level.
    pub trades: u64,
}

impl SensitivityPoint {
    /// Creates a point with no drawdown measurement.
    pub fn new(cost_bps_per_side: f64, oos_return_pct: f64, trades: u64) -> Self {
        Self {
            cost_bps_per_side,
            oos_return_pct,
            max_drawdown_pct: None,
            trades,
        }
    }

    /// Whether this point sits at the default cost assumption.
    pub fn is_default_cost(&self) -> bool {
        self.cost_bps_per_side.is_finite()
            && (self.cost_bps_per_side - DEFAULT_COST_BPS_PER_SIDE).abs() <= f64::EPSILON
    }

    /// Whether usable: finite non-negative cost and finite OOS return.
    pub fn is_usable(&self) -> bool {
        self.cost_bps_per_side.is_finite()
            && self.cost_bps_per_side >= 0.0
            && self.oos_return_pct.is_finite()
    }
}

/// One display-ready row of the sensitivity panel.
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityRow {
    /// Assumed total cost per side, in basis points.
    pub cost_bps_per_side: f64,
    /// Formatted cost label, for example `15 bps/side`.
    pub cost_label: String,
    /// Compounded OOS return at this cost level, in percent units.
    pub oos_return_pct: f64,
    /// Formatted OOS return, for example `-18.00%`.
    pub return_label: String,
    /// Return difference versus the lowest-cost row, in percentage points;
    /// `None` for the lowest-cost row itself.
    pub delta_vs_lowest_pct: Option<f64>,
    /// Formatted delta, for example `-6.50 pp`, or `—` with no baseline.
    pub delta_label: String,
    /// Formatted max drawdown, for example `-17.30%`, or `n/a`.
    pub drawdown_label: String,
    /// Number of closed OOS trades at this cost level.
    pub trades: u64,
    /// Whether this row is the default cost assumption (15 bps/side).
    pub is_default: bool,
    /// Semantic tone derived from the OOS return sign.
    pub tone: SensitivityTone,
}

impl SensitivityRow {
    /// Renders the row as one plain-text line, marking the default row.
    pub fn to_line(&self) -> String {
        let marker = if self.is_default { " (default)" } else { "" };
        format!(
            "{}{marker}: OOS {} · delta {} · max DD {} · {} trades",
            self.cost_label,
            self.return_label,
            self.delta_label,
            self.drawdown_label,
            self.trades,
        )
    }
}

/// A fully formatted sensitivity panel ready for rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityPanel {
    /// Panel title.
    pub title: String,
    /// Rows sorted by ascending cost per side.
    pub rows: Vec<SensitivityRow>,
    /// Honesty footnote shown under the rows.
    pub footnote: String,
}

impl SensitivityPanel {
    /// Number of rows in the panel.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the panel has no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row at the default cost assumption, if the sweep included it.
    pub fn default_row(&self) -> Option<&SensitivityRow> {
        self.rows.iter().find(|row| row.is_default)
    }

    /// Return change from the lowest- to highest-cost row, in percentage
    /// points; `None` with fewer than two rows.
    pub fn total_cost_drag_pct(&self) -> Option<f64> {
        match (self.rows.first(), self.rows.last()) {
            (Some(first), Some(last)) if self.rows.len() > 1 => {
                Some(last.oos_return_pct - first.oos_return_pct)
            }
            _ => None,
        }
    }

    /// Whether OOS return never increases as cost rises; `false` usually
    /// means the sweep changed more than the cost assumption.
    pub fn is_monotonic_non_increasing(&self) -> bool {
        self.rows
            .windows(2)
            .all(|pair| pair[1].oos_return_pct <= pair[0].oos_return_pct + f64::EPSILON)
    }
}

/// Formats a cost level, for example `15 bps/side`; non-finite or
/// negative input renders as `n/a`.
pub fn format_cost_bps(cost_bps_per_side: f64) -> String {
    if !cost_bps_per_side.is_finite() || cost_bps_per_side < 0.0 {
        "n/a".to_string()
    } else if cost_bps_per_side.fract().abs() <= f64::EPSILON {
        format!("{cost_bps_per_side:.0} bps/side")
    } else {
        format!("{cost_bps_per_side:.1} bps/side")
    }
}

/// Formats a percent-units value, positives signed (`+3.25%`); non-finite
/// renders as `n/a`.
pub fn format_signed_percent(pct: f64, decimals: usize) -> String {
    if !pct.is_finite() {
        return "n/a".to_string();
    }
    let decimals = decimals.min(4);
    let sign = if pct > 0.0 { "+" } else { "" };
    format!("{sign}{pct:.decimals$}%")
}

/// Formats a percentage-point delta (`-6.50 pp`); `None` or non-finite
/// renders as `—`.
pub fn format_delta_pp(delta_pct: Option<f64>) -> String {
    match delta_pct {
        Some(delta) if delta.is_finite() => {
            let sign = if delta > 0.0 { "+" } else { "" };
            format!("{sign}{delta:.2} pp")
        }
        _ => "—".to_string(),
    }
}

/// Tone for an OOS return: positive, negative, or neutral near zero /
/// for non-finite input.
pub fn tone_for_return(oos_return_pct: f64) -> SensitivityTone {
    if !oos_return_pct.is_finite() || oos_return_pct.abs() <= f64::EPSILON {
        SensitivityTone::Neutral
    } else if oos_return_pct > 0.0 {
        SensitivityTone::Positive
    } else {
        SensitivityTone::Negative
    }
}

/// Builds the panel from measured points. Unusable points are dropped,
/// rows sort by ascending cost (first point wins on duplicate cost), and
/// each delta is taken against the lowest-cost row.
pub fn build_sensitivity_panel(points: &[SensitivityPoint]) -> SensitivityPanel {
    let mut usable: Vec<SensitivityPoint> =
        points.iter().copied().filter(|p| p.is_usable()).collect();
    usable.sort_by(|a, b| a.cost_bps_per_side.total_cmp(&b.cost_bps_per_side));
    usable.dedup_by(|later, earlier| {
        (later.cost_bps_per_side - earlier.cost_bps_per_side).abs() <= f64::EPSILON
    });
    let baseline = usable.first().map(|point| point.oos_return_pct);
    let rows = usable
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let delta = match baseline {
                Some(base) if index > 0 => Some(point.oos_return_pct - base),
                _ => None,
            };
            SensitivityRow {
                cost_bps_per_side: point.cost_bps_per_side,
                cost_label: format_cost_bps(point.cost_bps_per_side),
                oos_return_pct: point.oos_return_pct,
                return_label: format_signed_percent(point.oos_return_pct, 2),
                delta_vs_lowest_pct: delta,
                delta_label: format_delta_pp(delta),
                drawdown_label: match point.max_drawdown_pct {
                    Some(dd) if dd.is_finite() => format_signed_percent(-dd.abs(), 2),
                    _ => "n/a".to_string(),
                },
                trades: point.trades,
                is_default: point.is_default_cost(),
                tone: tone_for_return(point.oos_return_pct),
            }
        })
        .collect();
    SensitivityPanel {
        title: "Cost sensitivity (OOS)".to_string(),
        rows,
        footnote: SENSITIVITY_FOOTNOTE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sweep shaped like the measured Step 4 result: about -18% OOS at
    /// the 15 bps/side default, worse as cost rises.
    fn sample_points() -> Vec<SensitivityPoint> {
        [(0.0, -11.5, 14.0), (5.0, -13.8, 15.1), (10.0, -16.0, 16.2),
         (15.0, -18.0, 17.3), (20.0, -20.1, 18.4)]
            .into_iter()
            .map(|(cost, ret, dd)| SensitivityPoint {
                max_drawdown_pct: Some(dd),
                ..SensitivityPoint::new(cost, ret, 120)
            })
            .collect()
    }

    #[test]
    fn rows_sorted_by_cost_and_default_marked() {
        let mut points = sample_points();
        points.reverse();
        let panel = build_sensitivity_panel(&points);
        assert_eq!(panel.len(), 5);
        assert!(!panel.is_empty());
        let costs: Vec<f64> = panel.rows.iter().map(|r| r.cost_bps_per_side).collect();
        assert_eq!(costs, STANDARD_COST_LEVELS_BPS.to_vec());
        let default = panel.default_row().expect("default row");
        assert_eq!(default.cost_label, "15 bps/side");
        assert_eq!(default.return_label, "-18.00%");
        assert_eq!(default.drawdown_label, "-17.30%");
        assert_eq!(default.tone, SensitivityTone::Negative);
        assert!(default.to_line().contains("(default)"));
    }

    #[test]
    fn delta_measured_against_lowest_cost_row() {
        let panel = build_sensitivity_panel(&sample_points());
        let first = panel.rows.first().expect("first row");
        assert_eq!(first.delta_vs_lowest_pct, None);
        assert_eq!(first.delta_label, "—");
        let last = panel.rows.last().expect("last row");
        assert!((last.delta_vs_lowest_pct.unwrap_or(0.0) - (-8.6)).abs() < 1e-9);
        assert_eq!(last.delta_label, "-8.60 pp");
        assert!((panel.total_cost_drag_pct().unwrap_or(0.0) - (-8.6)).abs() < 1e-9);
        assert!(panel.is_monotonic_non_increasing());
    }

    #[test]
    fn formatting_covers_signs_and_na() {
        assert_eq!(format_cost_bps(0.0), "0 bps/side");
        assert_eq!(format_cost_bps(7.5), "7.5 bps/side");
        assert_eq!(format_cost_bps(-1.0), "n/a");
        assert_eq!(format_cost_bps(f64::NAN), "n/a");
        assert_eq!(format_signed_percent(3.25, 2), "+3.25%");
        assert_eq!(format_signed_percent(0.0, 2), "0.00%");
        assert_eq!(format_signed_percent(f64::INFINITY, 2), "n/a");
        assert_eq!(format_delta_pp(Some(1.5)), "+1.50 pp");
        assert_eq!(format_delta_pp(None), "—");
        assert_eq!(tone_for_return(0.0), SensitivityTone::Neutral);
        assert_eq!(tone_for_return(f64::NAN), SensitivityTone::Neutral);
        assert!(SensitivityPoint::new(15.0, -18.0, 1).is_default_cost());
        assert!(!SensitivityPoint::new(-0.5, 0.0, 1).is_usable());
        let bare = build_sensitivity_panel(&[SensitivityPoint::new(15.0, 2.0, 3)]);
        assert_eq!(bare.rows[0].drawdown_label, "n/a");
        assert_eq!(bare.total_cost_drag_pct(), None);
    }

    #[test]
    fn unusable_and_duplicate_points_dropped() {
        let panel = build_sensitivity_panel(&[
            SensitivityPoint::new(15.0, -18.0, 10),
            SensitivityPoint::new(15.0, 99.0, 10),
            SensitivityPoint::new(-5.0, 1.0, 1),
            SensitivityPoint::new(10.0, f64::NAN, 1),
            SensitivityPoint::new(f64::INFINITY, 1.0, 1),
        ]);
        assert_eq!(panel.len(), 1);
        let row = panel.rows.first().expect("row");
        assert!((row.oos_return_pct - (-18.0)).abs() < 1e-9);
    }

    #[test]
    fn empty_input_yields_empty_panel_with_footnote() {
        let panel = build_sensitivity_panel(&[]);
        assert!(panel.is_empty());
        assert!(panel.default_row().is_none());
        assert!(panel.is_monotonic_non_increasing());
        assert!(panel.footnote.contains("not achievable"));
    }

    #[test]
    fn non_monotonic_sweep_is_detected() {
        let odd = build_sensitivity_panel(&[
            SensitivityPoint::new(0.0, -5.0, 1),
            SensitivityPoint::new(15.0, -1.0, 1),
        ]);
        assert!(!odd.is_monotonic_non_increasing());
    }
}
