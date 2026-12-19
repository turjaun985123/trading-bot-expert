//! Calmar ratio: return divided by maximum drawdown.
//!
//! Step 4 walk-forward: parameters are selected on a 30-day train
//! window only and measured on the following 7-day out-of-sample
//! (OOS) window over recorded BTCUSDT 15m data. Signals use closed
//! bars, fills happen at the next open, and the equity series here
//! is already net of costs (default 10 bps fees + 5 bps slippage
//! per side). This module only measures; it makes no profit claim.
//!
//! Definitions used here:
//!
//! * Total return is `last / first - 1` (a fraction: `-0.18` = -18%).
//! * Maximum drawdown is the largest fractional peak-to-trough
//!   decline, `(peak - trough) / peak`, over the whole series.
//! * The plain Calmar ratio is `total_return / max_drawdown`. It is
//!   undefined (`None`) when the drawdown is zero, because dividing by
//!   a drawdown that never happened would fabricate an infinite score
//!   for what may simply be a flat, never-trading curve.
//! * The annualized ratio replaces total return with the compound
//!   annual growth rate (CAGR) implied by the series length. Classic
//!   Calmar uses a multi-year window; the Step 4 OOS span is only
//!   about eight weeks, so annualizing extrapolates a short, noisy
//!   sample. Prefer the plain ratio and label any annualized figure
//!   as an extrapolation, never as an observed yearly result.
//!
//! A negative return yields a negative ratio, reported as measured:
//! losing less than buy-and-hold is still losing. Validity rules: the
//! first equity must be finite and strictly positive and every sample
//! must be finite and non-negative (long-only, unleveraged equity
//! cannot go below zero); anything else yields `None`.

/// Bars per year for 15-minute bars: 96 per day times 365 days.
pub const BARS_PER_YEAR_15M: f64 = 35_040.0;

/// Calmar measurement of one equity series (fold or compounded OOS).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfCalmar {
    /// Number of equity samples in the measured series.
    pub samples: usize,
    /// Total return over the series, as a fraction.
    pub total_return: f64,
    /// Largest fractional peak-to-trough decline, in `[0.0, 1.0]`.
    pub max_drawdown: f64,
    /// `total_return / max_drawdown`, or `None` when the drawdown is
    /// zero and the ratio is therefore undefined.
    pub ratio: Option<f64>,
    /// Compound annual growth rate implied by the series length, or
    /// `None` when no bar interval or bar rate was supplied.
    pub annualized_return: Option<f64>,
    /// `annualized_return / max_drawdown`, or `None` when either the
    /// annualized return or a non-zero drawdown is unavailable.
    pub annualized_ratio: Option<f64>,
}

impl WfCalmar {
    /// True when the series lost money overall, whatever the ratio.
    pub fn is_losing(&self) -> bool {
        self.total_return < 0.0
    }

    /// Maximum drawdown as a percentage of the peak (e.g. `25.0`).
    pub fn max_drawdown_percent(&self) -> f64 {
        self.max_drawdown * 100.0
    }
}

/// Plain Calmar ratio from a return and a drawdown fraction.
///
/// Returns `None` for non-finite inputs, a return below `-1.0`
/// (impossible for long-only unleveraged equity), a drawdown outside
/// `[0.0, 1.0]`, or a zero drawdown.
pub fn calmar_ratio(total_return: f64, max_drawdown: f64) -> Option<f64> {
    let usable = total_return.is_finite()
        && total_return >= -1.0
        && max_drawdown.is_finite()
        && (0.0..=1.0).contains(&max_drawdown);
    if usable && max_drawdown > 0.0 {
        Some(total_return / max_drawdown)
    } else {
        None
    }
}

/// Compound annual growth rate implied by `total_return` earned over
/// `intervals` bar intervals at `bars_per_year` bars per year:
/// `(1 + total_return) ^ (bars_per_year / intervals) - 1`.
///
/// Returns `None` for a non-finite or below-`-1.0` return, zero
/// intervals, or a non-finite or non-positive bar rate. A total loss
/// (`-1.0`) annualizes to `-1.0`. This is an extrapolation of the
/// measured window, not an observed yearly return.
pub fn annualized_return(total_return: f64, intervals: usize, bars_per_year: f64) -> Option<f64> {
    let usable = total_return.is_finite()
        && total_return >= -1.0
        && intervals > 0
        && bars_per_year.is_finite()
        && bars_per_year > 0.0;
    if !usable {
        return None;
    }
    if total_return <= -1.0 {
        return Some(-1.0);
    }
    let years = intervals as f64 / bars_per_year;
    Some((1.0 + total_return).powf(1.0 / years) - 1.0)
}

/// Annualized Calmar ratio: CAGR over maximum drawdown. Same
/// validity rules as [`annualized_return`] plus drawdown in
/// `(0.0, 1.0]`; see module docs on short-window extrapolation.
pub fn annualized_calmar(
    total_return: f64,
    max_drawdown: f64,
    intervals: usize,
    bars_per_year: f64,
) -> Option<f64> {
    let cagr = annualized_return(total_return, intervals, bars_per_year)?;
    calmar_ratio(cagr, max_drawdown)
}

/// Largest fractional peak-to-trough decline of a valid equity
/// series, or `None` when the series is empty, starts at or below
/// zero, or contains a non-finite or negative sample.
pub fn max_drawdown_fraction(equity: &[f64]) -> Option<f64> {
    let first = *equity.first()?;
    if !first.is_finite() || first <= 0.0 {
        return None;
    }
    let mut peak = first;
    let mut worst = 0.0_f64;
    for &value in equity {
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        if value > peak {
            peak = value;
        }
        worst = worst.max((peak - value) / peak);
    }
    Some(worst)
}

/// Calmar measurement of one equity series, oldest first.
///
/// The annualized fields stay `None`; use
/// [`calmar_from_equity_annualized`] to fill them. Returns `None`
/// for an invalid series (see [`max_drawdown_fraction`]).
pub fn calmar_from_equity(equity: &[f64]) -> Option<WfCalmar> {
    let max_drawdown = max_drawdown_fraction(equity)?;
    let total_return = equity.last()? / equity.first()? - 1.0;
    Some(WfCalmar {
        samples: equity.len(),
        total_return,
        max_drawdown,
        ratio: calmar_ratio(total_return, max_drawdown),
        annualized_return: None,
        annualized_ratio: None,
    })
}

/// Calmar measurement with annualized fields filled in.
///
/// `bars_per_year` should match the bar interval of the series
/// ([`BARS_PER_YEAR_15M`] for the recorded 15m data). An invalid bar
/// rate leaves the annualized fields `None` rather than voiding the
/// plain measurement. A single-sample series has no interval to
/// annualize over, so its annualized fields are `None` too.
pub fn calmar_from_equity_annualized(equity: &[f64], bars_per_year: f64) -> Option<WfCalmar> {
    let mut measured = calmar_from_equity(equity)?;
    let intervals = equity.len().saturating_sub(1);
    measured.annualized_return = annualized_return(measured.total_return, intervals, bars_per_year);
    measured.annualized_ratio = measured
        .annualized_return
        .and_then(|cagr| calmar_ratio(cagr, measured.max_drawdown));
    Some(measured)
}

/// Calmar measurement of every fold's OOS equity curve, in fold
/// order. Invalid folds stay `None` in place so indices never shift.
pub fn per_fold_calmar(folds: &[&[f64]]) -> Vec<Option<WfCalmar>> {
    folds
        .iter()
        .map(|curve| calmar_from_equity(curve))
        .collect()
}

/// Formats a Calmar ratio for reports, e.g. `-0.72`, or `n/a` when
/// the ratio is undefined or non-finite, so a report never prints
/// `inf` or `NaN` as if it were a score.
pub fn format_ratio(ratio: Option<f64>) -> String {
    match ratio {
        Some(value) if value.is_finite() => {
            let normalized = if value == 0.0 { 0.0 } else { value };
            format!("{normalized:.2}")
        }
        _ => "n/a".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn plain_ratio_is_return_over_drawdown() {
        // +20% total with a 25% worst decline: 0.20 / 0.25 = 0.8.
        let equity = [100.0, 120.0, 90.0, 120.0];
        let measured = calmar_from_equity(&equity).unwrap();
        assert_eq!(measured.samples, 4);
        assert_close(measured.total_return, 0.20);
        assert_close(measured.max_drawdown, 0.25);
        assert_close(measured.max_drawdown_percent(), 25.0);
        assert_close(measured.ratio.unwrap(), 0.8);
        assert!(!measured.is_losing());
        assert_eq!(measured.annualized_return, None);
        assert_eq!(measured.annualized_ratio, None);
    }

    #[test]
    fn losing_series_reports_negative_ratio() {
        // Measured Step 4 shape: about -18% OOS. With a 25% maximum
        // drawdown the ratio is -0.72, still a loss, not a success.
        let equity = [100.0, 100.0, 75.0, 82.0];
        let measured = calmar_from_equity(&equity).unwrap();
        assert_close(measured.total_return, -0.18);
        assert_close(measured.max_drawdown, 0.25);
        assert_close(measured.ratio.unwrap(), -0.72);
        assert!(measured.is_losing());
        assert_eq!(format_ratio(measured.ratio), "-0.72");
    }

    #[test]
    fn zero_drawdown_ratio_is_undefined_not_infinite() {
        // Flat (never traded) and monotonically rising curves both
        // have zero drawdown; neither earns an infinite score.
        let flat = calmar_from_equity(&[100.0, 100.0, 100.0]).unwrap();
        assert_close(flat.max_drawdown, 0.0);
        assert_eq!(flat.ratio, None);
        assert_eq!(format_ratio(flat.ratio), "n/a");

        let rising = calmar_from_equity(&[100.0, 110.0, 121.0]).unwrap();
        assert_close(rising.total_return, 0.21);
        assert_eq!(rising.ratio, None);

        let single = calmar_from_equity(&[100.0]).unwrap();
        assert_close(single.total_return, 0.0);
        assert_eq!(single.ratio, None);
    }

    #[test]
    fn drawdown_uses_running_peak_not_start() {
        // Peak is 200 mid-series; trough 100 is a 50% decline even
        // though the series ends back at its starting value.
        let equity = [100.0, 200.0, 100.0, 100.0];
        assert_close(max_drawdown_fraction(&equity).unwrap(), 0.5);
        let measured = calmar_from_equity(&equity).unwrap();
        assert_close(measured.total_return, 0.0);
        assert_close(measured.ratio.unwrap(), 0.0);
        assert_eq!(format_ratio(measured.ratio), "0.00");
    }

    #[test]
    fn invalid_series_and_inputs_are_rejected() {
        assert_eq!(calmar_from_equity(&[]), None);
        assert_eq!(calmar_from_equity(&[0.0, 100.0]), None);
        assert_eq!(calmar_from_equity(&[-100.0, 100.0]), None);
        assert_eq!(calmar_from_equity(&[100.0, -1.0]), None);
        assert_eq!(calmar_from_equity(&[100.0, f64::NAN]), None);
        assert_eq!(calmar_from_equity(&[100.0, f64::INFINITY]), None);

        assert_eq!(calmar_ratio(0.10, 0.0), None);
        assert_eq!(calmar_ratio(0.10, -0.1), None);
        assert_eq!(calmar_ratio(0.10, 1.1), None);
        assert_eq!(calmar_ratio(-1.5, 0.5), None);
        assert_eq!(calmar_ratio(f64::NAN, 0.5), None);
        assert_close(calmar_ratio(-1.0, 1.0).unwrap(), -1.0);
    }

    #[test]
    fn wiped_out_series_has_ratio_minus_one() {
        let measured = calmar_from_equity(&[100.0, 60.0, 0.0]).unwrap();
        assert_close(measured.total_return, -1.0);
        assert_close(measured.max_drawdown, 1.0);
        assert_close(measured.ratio.unwrap(), -1.0);
        assert!(measured.is_losing());
    }

    #[test]
    fn annualized_return_compounds_over_years() {
        // +21% over two years is +10% per year.
        let cagr = annualized_return(0.21, 2, 1.0).unwrap();
        assert_close(cagr, 0.10);
        // One full year of 15m bars at +10% annualizes to +10%.
        let year = annualized_return(0.10, 35_040, BARS_PER_YEAR_15M).unwrap();
        assert_close(year, 0.10);
        assert_close(annualized_return(-1.0, 10, 252.0).unwrap(), -1.0);
        assert_eq!(annualized_return(0.10, 0, 252.0), None);
        assert_eq!(annualized_return(0.10, 10, 0.0), None);
        assert_eq!(annualized_return(0.10, 10, f64::NAN), None);
        assert_eq!(annualized_return(-1.5, 10, 252.0), None);
    }

    #[test]
    fn annualized_calmar_from_equity() {
        // Two intervals at one bar per year: CAGR of +21% is +10%,
        // drawdown from 121 to 90.75 is 25%, ratio 0.10 / 0.25 = 0.4.
        let equity = [100.0, 121.0, 90.75, 121.0];
        let measured = calmar_from_equity_annualized(&equity, 1.5).unwrap();
        // 3 intervals at 1.5 bars/year is exactly two years.
        assert_close(measured.annualized_return.unwrap(), 0.10);
        assert_close(measured.annualized_ratio.unwrap(), 0.4);
        assert_close(annualized_calmar(0.21, 0.25, 3, 1.5).unwrap(), 0.4);
        assert_eq!(annualized_calmar(0.21, 0.0, 3, 1.5), None);

        // Invalid bar rate voids only the annualized fields.
        let plain = calmar_from_equity_annualized(&equity, 0.0).unwrap();
        assert_eq!(plain.annualized_return, None);
        assert!(plain.ratio.is_some());
    }

    #[test]
    fn per_fold_calmar_keeps_indices() {
        let fold_a: &[f64] = &[100.0, 120.0, 90.0, 120.0];
        let fold_b: &[f64] = &[120.0, 90.0, 98.4];
        let fold_bad: &[f64] = &[];
        let folds = per_fold_calmar(&[fold_a, fold_b, fold_bad]);
        assert_eq!(folds.len(), 3);
        assert_close(folds[0].unwrap().ratio.unwrap(), 0.8);
        // Fold B: -18% total, 25% drawdown.
        assert_close(folds[1].unwrap().ratio.unwrap(), -0.72);
        assert_eq!(folds[2], None);
    }

    #[test]
    fn format_ratio_handles_undefined_and_negative_zero() {
        assert_eq!(format_ratio(Some(1.234)), "1.23");
        assert_eq!(format_ratio(Some(-0.0)), "0.00");
        assert_eq!(format_ratio(None), "n/a");
        assert_eq!(format_ratio(Some(f64::INFINITY)), "n/a");
        assert_eq!(format_ratio(Some(f64::NAN)), "n/a");
    }
}
