//! Profit-and-loss (P&L) number formatting with an explicit sign.
//!
//! This module is a self-contained, `std`-only formatting helper for the
//! GUI. It renders monetary P&L values, percentages, basis points, and
//! compact magnitudes with a leading `+` for gains and `-` for losses, so
//! the direction of a result is readable at a glance in tables, cards, and
//! tooltips. It performs no I/O, holds no state, and makes no claim about
//! future performance: it only formats numbers it is given.
//!
//! Non-finite inputs (`NaN`, infinities) render as [`NON_FINITE_LABEL`]
//! rather than leaking `NaN`/`inf` into the interface, and negative zero
//! is normalised so a flat result never shows as `-0.00`.

/// Label shown when a P&L value is `NaN` or infinite.
pub const NON_FINITE_LABEL: &str = "n/a";

/// Maximum number of fractional digits any formatter will emit.
///
/// Requests above this are clamped instead of producing unreadably long
/// strings (or relying on meaningless binary-float precision).
pub const MAX_DECIMALS: u8 = 12;

/// Default fractional digits for monetary P&L values.
pub const DEFAULT_DECIMALS: u8 = 2;

/// Direction of a P&L value, relative to a caller-supplied tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PnlDirection {
    /// Value is greater than the tolerance.
    Profit,
    /// Value is less than the negated tolerance.
    Loss,
    /// Value is within the tolerance of zero (including non-finite input).
    Breakeven,
}

impl PnlDirection {
    /// Short lowercase label: `"profit"`, `"loss"`, or `"breakeven"`.
    pub fn label(self) -> &'static str {
        match self {
            PnlDirection::Profit => "profit",
            PnlDirection::Loss => "loss",
            PnlDirection::Breakeven => "breakeven",
        }
    }

    /// Sign character for the direction: `'+'`, `'-'`, or `'='` for flat.
    pub fn sign_char(self) -> char {
        match self {
            PnlDirection::Profit => '+',
            PnlDirection::Loss => '-',
            PnlDirection::Breakeven => '=',
        }
    }

    /// Whether this direction represents a gain.
    pub fn is_profit(self) -> bool {
        matches!(self, PnlDirection::Profit)
    }

    /// Whether this direction represents a loss.
    pub fn is_loss(self) -> bool {
        matches!(self, PnlDirection::Loss)
    }
}

/// Options controlling how a signed P&L value is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PnlFormatOptions {
    /// Fractional digits to show; clamped to [`MAX_DECIMALS`].
    pub decimals: u8,
    /// Show a leading `+` on positive values.
    pub show_plus_sign: bool,
    /// Group the integer part with `,` thousands separators.
    pub thousands_separator: bool,
    /// Render negatives in accounting style: `(1,234.56)` with no minus.
    pub accounting_parentheses: bool,
    /// Give an exactly-flat result a `+` sign as well (`+0.00`).
    pub sign_zero: bool,
}

impl Default for PnlFormatOptions {
    fn default() -> Self {
        PnlFormatOptions {
            decimals: DEFAULT_DECIMALS,
            show_plus_sign: true,
            thousands_separator: true,
            accounting_parentheses: false,
            sign_zero: false,
        }
    }
}

impl PnlFormatOptions {
    /// Options with the given number of fractional digits, rest default.
    pub fn with_decimals(decimals: u8) -> Self {
        PnlFormatOptions {
            decimals,
            ..PnlFormatOptions::default()
        }
    }

    /// Accounting-style options: negatives in parentheses, no plus sign.
    pub fn accounting(decimals: u8) -> Self {
        PnlFormatOptions {
            decimals,
            show_plus_sign: false,
            thousands_separator: true,
            accounting_parentheses: true,
            sign_zero: false,
        }
    }
}

/// Classify a P&L value using `epsilon` as the breakeven tolerance.
///
/// A negative or non-finite `epsilon` is treated as zero. Non-finite
/// values classify as [`PnlDirection::Breakeven`] so they never render
/// with a misleading gain/loss sign.
pub fn classify_pnl(value: f64, epsilon: f64) -> PnlDirection {
    if !value.is_finite() {
        return PnlDirection::Breakeven;
    }
    let tolerance = if epsilon.is_finite() && epsilon > 0.0 {
        epsilon
    } else {
        0.0
    };
    if value > tolerance {
        PnlDirection::Profit
    } else if value < -tolerance {
        PnlDirection::Loss
    } else {
        PnlDirection::Breakeven
    }
}

/// Insert `,` thousands separators into a string of decimal digits.
///
/// Non-digit input is returned unchanged, and an empty string stays
/// empty, so callers never need to pre-validate.
pub fn group_thousands(integer_part: &str) -> String {
    if integer_part.is_empty() || !integer_part.bytes().all(|b| b.is_ascii_digit()) {
        return integer_part.to_string();
    }
    let digits = integer_part.as_bytes();
    let first_group = match digits.len() % 3 {
        0 => 3,
        remainder => remainder,
    };
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, byte) in digits.iter().enumerate() {
        if index >= first_group && index > 0 && (index - first_group) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(char::from(*byte));
    }
    grouped
}

/// Format a magnitude (no sign) with fixed decimals and optional grouping.
pub fn format_magnitude(magnitude: f64, decimals: u8, thousands_separator: bool) -> String {
    if !magnitude.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    let places = usize::from(decimals.min(MAX_DECIMALS));
    let raw = format!("{:.*}", places, magnitude.abs());
    if !thousands_separator {
        return raw;
    }
    match raw.split_once('.') {
        Some((integer, fraction)) => format!("{}.{fraction}", group_thousands(integer)),
        None => group_thousands(&raw),
    }
}

/// Format a P&L value with the given options.
///
/// Examples: `+1,234.50`, `-42.00`, `0.00`, or `(42.00)` in accounting
/// style. A value that rounds to zero at the requested precision is shown
/// unsigned (unless `sign_zero` is set), so `-0.001` at two decimals reads
/// `0.00`, not `-0.00`.
pub fn format_pnl_with_options(value: f64, options: PnlFormatOptions) -> String {
    if !value.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    let magnitude = format_magnitude(value, options.decimals, options.thousands_separator);
    let rounds_to_zero = magnitude
        .bytes()
        .all(|b| b == b'0' || b == b'.' || b == b',');
    if rounds_to_zero {
        if options.sign_zero && options.show_plus_sign {
            return format!("+{magnitude}");
        }
        return magnitude;
    }
    if value < 0.0 {
        if options.accounting_parentheses {
            format!("({magnitude})")
        } else {
            format!("-{magnitude}")
        }
    } else if options.show_plus_sign {
        format!("+{magnitude}")
    } else {
        magnitude
    }
}

/// Format a P&L value with default options: `+1,234.50`, `-42.00`, `0.00`.
pub fn format_pnl(value: f64) -> String {
    format_pnl_with_options(value, PnlFormatOptions::default())
}

/// Format a P&L value with a fixed number of fractional digits.
pub fn format_pnl_decimals(value: f64, decimals: u8) -> String {
    format_pnl_with_options(value, PnlFormatOptions::with_decimals(decimals))
}

/// Format a P&L value with a currency/unit prefix, e.g. `+$1,234.50`.
///
/// The prefix is placed after the sign (accounting convention). An empty
/// prefix behaves exactly like [`format_pnl_decimals`].
pub fn format_pnl_currency(value: f64, prefix: &str, decimals: u8) -> String {
    if !value.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    let signed = format_pnl_decimals(value, decimals);
    match signed.strip_prefix(['+', '-']) {
        Some(rest) => {
            let sign = &signed[..1];
            format!("{sign}{prefix}{rest}")
        }
        None => format!("{prefix}{signed}"),
    }
}

/// Format a fractional return as a signed percentage.
///
/// `0.1234` becomes `+12.34%`; `-0.05` becomes `-5.00%` at two decimals.
pub fn format_pnl_percent(fraction: f64, decimals: u8) -> String {
    if !fraction.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    let percent = fraction * 100.0;
    if !percent.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    format!("{}%", format_pnl_decimals(percent, decimals))
}

/// Format a fractional return in signed basis points (`1 bp = 0.01%`).
///
/// `0.0123` becomes `+123.0 bps` at one decimal.
pub fn format_pnl_bps(fraction: f64, decimals: u8) -> String {
    if !fraction.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    let bps = fraction * 10_000.0;
    if !bps.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    format!("{} bps", format_pnl_decimals(bps, decimals))
}

/// Format a P&L value compactly with a `K`/`M`/`B`/`T` suffix.
///
/// `1_234_567.0` becomes `+1.23M` at two decimals; values below one
/// thousand are shown in full. A scaled value that would round up to
/// `1000` is promoted to the next suffix (`999_999.0` → `+1.00M`).
pub fn format_pnl_compact(value: f64, decimals: u8) -> String {
    if !value.is_finite() {
        return NON_FINITE_LABEL.to_string();
    }
    const SCALES: [(f64, &str); 4] = [
        (1_000_000_000_000.0, "T"),
        (1_000_000_000.0, "B"),
        (1_000_000.0, "M"),
        (1_000.0, "K"),
    ];
    let places = decimals.min(MAX_DECIMALS);
    let magnitude = value.abs();
    for (index, (scale, suffix)) in SCALES.iter().enumerate() {
        if magnitude < *scale {
            continue;
        }
        let scaled = value / scale;
        let factor = 10_f64.powi(i32::from(places));
        let rounded = (scaled.abs() * factor).round() / factor;
        if rounded >= 1000.0 && index > 0 {
            let (next_scale, next_suffix) = SCALES[index - 1];
            let promoted = format_pnl_decimals(value / next_scale, places);
            return format!("{promoted}{next_suffix}");
        }
        let body = format_pnl_decimals(scaled, places);
        return format!("{body}{suffix}");
    }
    format_pnl_decimals(value, places)
}

/// Signed P&L plus its direction, for callers that also pick a colour.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormattedPnl {
    /// Rendered text, e.g. `+1,234.50`.
    pub text: String,
    /// Direction the text represents.
    pub direction: PnlDirection,
}

impl FormattedPnl {
    /// Format `value` with `options`, classifying with zero tolerance.
    ///
    /// The direction follows what is displayed: a value that rounds to
    /// zero at the requested precision is reported as breakeven.
    pub fn new(value: f64, options: PnlFormatOptions) -> Self {
        let text = format_pnl_with_options(value, options);
        let direction = if text.starts_with('-') || text.starts_with('(') {
            PnlDirection::Loss
        } else if text.starts_with('+') && classify_pnl(value, 0.0).is_profit() {
            PnlDirection::Profit
        } else {
            PnlDirection::Breakeven
        };
        FormattedPnl { text, direction }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_signed_values_with_grouping() {
        assert_eq!(format_pnl(1_234.5), "+1,234.50");
        assert_eq!(format_pnl(-42.0), "-42.00");
        assert_eq!(format_pnl(1_000_000.25), "+1,000,000.25");
        assert_eq!(format_pnl_decimals(3.12345, 3), "+3.123");
        assert_eq!(format_pnl_decimals(-3.12345, 0), "-3");
    }

    #[test]
    fn zero_and_rounding_to_zero_are_unsigned() {
        assert_eq!(format_pnl(0.0), "0.00");
        assert_eq!(format_pnl(-0.0), "0.00");
        assert_eq!(format_pnl(-0.001), "0.00");
        assert_eq!(format_pnl(0.004), "0.00");
        let signed_zero = PnlFormatOptions {
            sign_zero: true,
            ..PnlFormatOptions::default()
        };
        assert_eq!(format_pnl_with_options(0.0, signed_zero), "+0.00");
    }

    #[test]
    fn options_control_plus_grouping_and_accounting() {
        let no_plus = PnlFormatOptions {
            show_plus_sign: false,
            ..PnlFormatOptions::default()
        };
        assert_eq!(format_pnl_with_options(99.5, no_plus), "99.50");
        let ungrouped = PnlFormatOptions {
            thousands_separator: false,
            ..PnlFormatOptions::default()
        };
        assert_eq!(format_pnl_with_options(12_345.6, ungrouped), "+12345.60");
        let accounting = PnlFormatOptions::accounting(2);
        assert_eq!(format_pnl_with_options(-1_234.5, accounting), "(1,234.50)");
        assert_eq!(format_pnl_with_options(1_234.5, accounting), "1,234.50");
        assert_eq!(format_pnl_with_options(0.0, accounting), "0.00");
    }

    #[test]
    fn currency_percent_and_bps_place_sign_first() {
        assert_eq!(format_pnl_currency(1_234.5, "$", 2), "+$1,234.50");
        assert_eq!(format_pnl_currency(-9.5, "USDT ", 2), "-USDT 9.50");
        assert_eq!(format_pnl_currency(0.0, "$", 2), "$0.00");
        assert_eq!(format_pnl_currency(5.0, "", 1), "+5.0");
        assert_eq!(format_pnl_percent(0.1234, 2), "+12.34%");
        assert_eq!(format_pnl_percent(-0.05, 2), "-5.00%");
        assert_eq!(format_pnl_percent(0.0, 2), "0.00%");
        assert_eq!(format_pnl_bps(0.0123, 1), "+123.0 bps");
        assert_eq!(format_pnl_bps(-0.0005, 0), "-5 bps");
    }

    #[test]
    fn compact_uses_suffixes_and_promotes_on_rounding() {
        assert_eq!(format_pnl_compact(950.0, 2), "+950.00");
        assert_eq!(format_pnl_compact(1_500.0, 2), "+1.50K");
        assert_eq!(format_pnl_compact(-2_340_000.0, 2), "-2.34M");
        assert_eq!(format_pnl_compact(5_600_000_000.0, 1), "+5.6B");
        assert_eq!(format_pnl_compact(999_999.0, 2), "+1.00M");
        assert_eq!(format_pnl_compact(0.0, 2), "0.00");
    }

    #[test]
    fn non_finite_values_never_leak_into_the_ui() {
        assert_eq!(format_pnl(f64::NAN), NON_FINITE_LABEL);
        assert_eq!(format_pnl(f64::INFINITY), NON_FINITE_LABEL);
        assert_eq!(format_pnl(f64::NEG_INFINITY), NON_FINITE_LABEL);
        assert_eq!(format_pnl_currency(f64::NAN, "$", 2), NON_FINITE_LABEL);
        assert_eq!(format_pnl_percent(f64::INFINITY, 2), NON_FINITE_LABEL);
        assert_eq!(format_pnl_compact(f64::NAN, 2), NON_FINITE_LABEL);
        assert_eq!(classify_pnl(f64::NAN, 0.0), PnlDirection::Breakeven);
    }

    #[test]
    fn classification_respects_tolerance() {
        assert_eq!(classify_pnl(0.01, 0.005), PnlDirection::Profit);
        assert_eq!(classify_pnl(-0.01, 0.005), PnlDirection::Loss);
        assert_eq!(classify_pnl(0.001, 0.005), PnlDirection::Breakeven);
        assert_eq!(classify_pnl(1.0, -3.0), PnlDirection::Profit);
        assert_eq!(PnlDirection::Profit.sign_char(), '+');
        assert_eq!(PnlDirection::Loss.label(), "loss");
        assert!(PnlDirection::Profit.is_profit());
        assert!(PnlDirection::Loss.is_loss());
    }

    #[test]
    fn grouping_and_formatted_pnl_edge_cases() {
        assert_eq!(group_thousands(""), "");
        assert_eq!(group_thousands("7"), "7");
        assert_eq!(group_thousands("1234567"), "1,234,567");
        assert_eq!(group_thousands("12a34"), "12a34");
        let gain = FormattedPnl::new(10.0, PnlFormatOptions::default());
        assert_eq!(gain.text, "+10.00");
        assert_eq!(gain.direction, PnlDirection::Profit);
        let flat = FormattedPnl::new(-0.001, PnlFormatOptions::default());
        assert_eq!(flat.text, "0.00");
        assert_eq!(flat.direction, PnlDirection::Breakeven);
        let loss = FormattedPnl::new(-10.0, PnlFormatOptions::accounting(2));
        assert_eq!(loss.direction, PnlDirection::Loss);
        // Excessive precision requests are clamped, not honoured blindly.
        let clamped = format_pnl_decimals(1.5, 200);
        assert_eq!(clamped.len(), "+1.".len() + usize::from(MAX_DECIMALS));
    }
}
