//! One-line out-of-sample (OOS) walk-forward summary formatting.
//!
//! The CLI prints exactly one summary line after a walk-forward run so the
//! result is easy to scan, grep, and paste into a log. The line reports
//! measured OOS performance only; it makes no claim about future returns.
//!
//! Example:
//! `WF BTCUSDT 15m folds=8 OOS=-18.00% B&H=-24.00% excess=+6.00pp cost=15.0bps/side trades=42 win_folds=3/8`
//!
//! Returns are supplied as fractions (`-0.18` means -18%). The excess is
//! the OOS return minus the buy-and-hold return over the same OOS span,
//! expressed in percentage points (`pp`), not percent.

/// Inputs needed to render one walk-forward OOS summary line.
#[derive(Debug, Clone, PartialEq)]
pub struct WfSummary {
    /// Trading symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Bar timeframe label, for example `15m`.
    pub timeframe: String,
    /// Number of completed walk-forward test folds.
    pub folds: usize,
    /// Compounded OOS return as a fraction (`-0.18` = -18%).
    pub oos_return: f64,
    /// Buy-and-hold return over the same OOS span, as a fraction.
    pub buy_hold_return: f64,
    /// Total cost charged per side, in basis points (fees + slippage).
    pub cost_bps_per_side: f64,
    /// Total number of OOS trades across all folds.
    pub trades: usize,
    /// Number of folds whose OOS return was strictly positive.
    pub winning_folds: usize,
}

impl WfSummary {
    /// Creates a summary from measured walk-forward results.
    ///
    /// Symbol and timeframe are stored as given; whitespace inside them is
    /// collapsed to `-` at format time so the output stays on one line.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        symbol: impl Into<String>,
        timeframe: impl Into<String>,
        folds: usize,
        oos_return: f64,
        buy_hold_return: f64,
        cost_bps_per_side: f64,
        trades: usize,
        winning_folds: usize,
    ) -> Self {
        Self {
            symbol: symbol.into(),
            timeframe: timeframe.into(),
            folds,
            oos_return,
            buy_hold_return,
            cost_bps_per_side,
            trades,
            winning_folds,
        }
    }

    /// OOS return minus buy-and-hold return, as a fraction.
    ///
    /// Returns `f64::NAN` when either input is not finite, which the
    /// formatter renders as `n/a` rather than a misleading number.
    #[must_use]
    pub fn excess_return(&self) -> f64 {
        if self.oos_return.is_finite() && self.buy_hold_return.is_finite() {
            self.oos_return - self.buy_hold_return
        } else {
            f64::NAN
        }
    }

    /// Renders the summary as a single line with no trailing newline.
    #[must_use]
    pub fn format_line(&self) -> String {
        format!(
            "WF {} {} folds={} OOS={} B&H={} excess={} cost={}bps/side trades={} win_folds={}/{}",
            sanitize_token(&self.symbol),
            sanitize_token(&self.timeframe),
            self.folds,
            format_signed_pct(self.oos_return),
            format_signed_pct(self.buy_hold_return),
            format_signed_pp(self.excess_return()),
            format_bps(self.cost_bps_per_side),
            self.trades,
            self.winning_folds.min(self.folds),
            self.folds,
        )
    }
}

/// Convenience wrapper: builds a [`WfSummary`] and formats it in one call.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn format_wf_summary_line(
    symbol: &str,
    timeframe: &str,
    folds: usize,
    oos_return: f64,
    buy_hold_return: f64,
    cost_bps_per_side: f64,
    trades: usize,
    winning_folds: usize,
) -> String {
    WfSummary::new(
        symbol,
        timeframe,
        folds,
        oos_return,
        buy_hold_return,
        cost_bps_per_side,
        trades,
        winning_folds,
    )
    .format_line()
}

/// Formats a fractional return as a signed percentage with two decimals.
///
/// Non-finite values render as `n/a`. Negative zero is normalised so a
/// flat result reads `+0.00%`, never `-0.00%`.
#[must_use]
pub fn format_signed_pct(fraction: f64) -> String {
    format_signed(fraction, "%")
}

/// Formats a fractional difference as signed percentage points (`pp`).
#[must_use]
pub fn format_signed_pp(fraction: f64) -> String {
    format_signed(fraction, "pp")
}

/// Shared signed-percent rendering for [`format_signed_pct`] and
/// [`format_signed_pp`].
fn format_signed(fraction: f64, unit: &str) -> String {
    if !fraction.is_finite() {
        return "n/a".to_string();
    }
    let pct = fraction * 100.0;
    // Values that round to zero must not carry a minus sign.
    let pct = if pct.abs() < 0.005 { 0.0 } else { pct };
    format!("{pct:+.2}{unit}")
}

/// Formats a basis-point cost with one decimal, or `n/a` if not finite.
///
/// Negative costs are clamped to zero: a rebate would be a modelling
/// error in this context, not a number to print silently.
fn format_bps(bps: f64) -> String {
    if bps.is_finite() {
        format!("{:.1}", bps.max(0.0))
    } else {
        "n/a".to_string()
    }
}

/// Collapses a label to a single whitespace-free token.
///
/// Empty or all-whitespace labels become `?` so the line keeps its shape.
fn sanitize_token(raw: &str) -> String {
    let token: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .collect();
    if token.is_empty() {
        "?".to_string()
    } else {
        token
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> WfSummary {
        WfSummary::new("BTCUSDT", "15m", 8, -0.18, -0.24, 15.0, 42, 3)
    }

    #[test]
    fn formats_the_measured_oos_example() {
        assert_eq!(
            sample().format_line(),
            "WF BTCUSDT 15m folds=8 OOS=-18.00% B&H=-24.00% \
             excess=+6.00pp cost=15.0bps/side trades=42 win_folds=3/8"
        );
    }

    #[test]
    fn line_contains_no_newline() {
        let line = sample().format_line();
        assert!(!line.contains('\n'));
        assert!(!line.contains('\r'));
    }

    #[test]
    fn excess_is_oos_minus_buy_hold() {
        assert!((sample().excess_return() - 0.06).abs() < 1e-12);
        let worse = WfSummary::new("BTCUSDT", "15m", 2, -0.30, -0.24, 15.0, 5, 0);
        assert!(worse.format_line().contains("excess=-6.00pp"));
    }

    #[test]
    fn positive_and_flat_returns_are_signed() {
        assert_eq!(format_signed_pct(0.1234), "+12.34%");
        assert_eq!(format_signed_pct(0.0), "+0.00%");
        assert_eq!(format_signed_pct(-0.0), "+0.00%");
        assert_eq!(format_signed_pct(-0.000_01), "+0.00%");
        assert_eq!(format_signed_pp(0.06), "+6.00pp");
    }

    #[test]
    fn non_finite_values_render_as_na() {
        let s = WfSummary::new("BTCUSDT", "15m", 0, f64::NAN, f64::INFINITY, f64::NAN, 0, 0);
        let line = s.format_line();
        assert!(line.contains("OOS=n/a"), "{line}");
        assert!(line.contains("B&H=n/a"), "{line}");
        assert!(line.contains("excess=n/a"), "{line}");
        assert!(line.contains("cost=n/abps/side"), "{line}");
        assert!(s.excess_return().is_nan());
    }

    #[test]
    fn whitespace_in_labels_cannot_break_the_line() {
        let s = WfSummary::new("BTC USDT\nX", " 15 m ", 1, 0.01, 0.02, 5.0, 1, 1);
        let line = s.format_line();
        assert!(!line.contains('\n'));
        assert!(line.starts_with("WF BTC-USDT-X 15-m "), "{line}");
    }

    #[test]
    fn empty_labels_and_winning_folds_are_clamped() {
        let s = WfSummary::new("", "  ", 4, 0.01, 0.0, -3.0, 2, 99);
        let line = s.format_line();
        assert!(line.starts_with("WF ? ? folds=4"), "{line}");
        assert!(line.contains("cost=0.0bps/side"), "{line}");
        assert!(line.ends_with("win_folds=4/4"), "{line}");
    }

    #[test]
    fn convenience_wrapper_matches_struct_formatting() {
        let via_fn = format_wf_summary_line("BTCUSDT", "15m", 8, -0.18, -0.24, 15.0, 42, 3);
        assert_eq!(via_fn, sample().format_line());
    }
}
