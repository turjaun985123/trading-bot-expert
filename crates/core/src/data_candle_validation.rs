//! Candle OHLCV validation rules.
//!
//! Market-agnostic, standalone validation for a single candle and for an
//! ordered series of candles. Validation is pure and offline: it performs
//! no network access, needs no credentials, and makes no claim about
//! future prices or profitability.
//!
//! Two levels of finding are reported. Errors mean the candle cannot be
//! trusted for downstream calculations (for example a high below the
//! close, a non-finite price, or a close time before the open time).
//! Warnings mean the candle is structurally usable but unusual (for
//! example zero volume, a very wide range, or a gap before it in a
//! series). Callers decide whether warnings are acceptable.

/// Severity of a single validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// The candle or series must not be used as-is.
    Error,
    /// Usable, but unusual enough to surface to the caller.
    Warning,
}

/// Machine-readable kind of a validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssueKind {
    /// A price field was NaN or infinite.
    NonFinitePrice,
    /// A price field was zero or negative.
    NonPositivePrice,
    /// High was below low.
    HighBelowLow,
    /// High was below the open or the close.
    HighBelowOpenOrClose,
    /// Low was above the open or the close.
    LowAboveOpenOrClose,
    /// Volume was NaN, infinite, or negative.
    InvalidVolume,
    /// Quote volume was NaN, infinite, or negative.
    InvalidQuoteVolume,
    /// Taker-buy volume exceeded total volume (beyond tolerance).
    TakerBuyExceedsVolume,
    /// Taker-buy quote volume exceeded quote volume (beyond tolerance).
    TakerBuyQuoteExceedsQuoteVolume,
    /// Open time was not positive.
    NonPositiveOpenTime,
    /// Close time was before open time.
    CloseBeforeOpen,
    /// Candle duration differed from the expected interval.
    UnexpectedDuration,
    /// Open time was not aligned to the expected interval boundary.
    MisalignedOpenTime,
    /// Range exceeded the configured maximum fraction of price.
    ExcessiveRange,
    /// Volume was exactly zero.
    ZeroVolume,
    /// All four prices were equal while volume was non-zero.
    FlatWithVolume,
    /// Series timestamps were not strictly increasing.
    NonIncreasingTimestamp,
    /// Two candles in a series shared the same open time.
    DuplicateTimestamp,
    /// A gap larger than one interval preceded this candle.
    GapInSeries,
    /// The series contained no candles.
    EmptySeries,
}

/// One validation finding, tied to a candle index within its input.
///
/// For single-candle validation the index is always `0`. For an empty
/// series the index is `0` and the kind is [`IssueKind::EmptySeries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    /// Index of the candle the finding belongs to.
    pub index: usize,
    /// Whether this finding blocks use of the data.
    pub severity: Severity,
    /// Machine-readable category.
    pub kind: IssueKind,
    /// Human-readable explanation, safe to show in logs or a UI.
    pub message: String,
}

impl ValidationIssue {
    /// Creates an error-severity issue.
    pub fn error(index: usize, kind: IssueKind, message: String) -> Self {
        Self {
            index,
            severity: Severity::Error,
            kind,
            message,
        }
    }

    /// Creates a warning-severity issue.
    pub fn warning(index: usize, kind: IssueKind, message: String) -> Self {
        Self {
            index,
            severity: Severity::Warning,
            kind,
            message,
        }
    }

    /// Returns `true` when this issue is an error.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// A single OHLCV candle. Times are Unix epoch milliseconds.
///
/// `quote_volume`, `trade_count`, and the taker-buy fields are optional
/// because not every venue or interval supplies them; when present they
/// are validated, and when absent they are simply skipped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time, Unix epoch milliseconds.
    pub open_time_ms: i64,
    /// Candle close time, Unix epoch milliseconds.
    pub close_time_ms: i64,
    /// First traded price in the interval.
    pub open: f64,
    /// Highest traded price in the interval.
    pub high: f64,
    /// Lowest traded price in the interval.
    pub low: f64,
    /// Last traded price in the interval.
    pub close: f64,
    /// Base-asset volume traded in the interval.
    pub volume: f64,
    /// Quote-asset volume, when the venue reports it.
    pub quote_volume: Option<f64>,
    /// Number of trades, when the venue reports it.
    pub trade_count: Option<u64>,
    /// Taker-buy base volume, when the venue reports it.
    pub taker_buy_volume: Option<f64>,
    /// Taker-buy quote volume, when the venue reports it.
    pub taker_buy_quote_volume: Option<f64>,
}

impl Candle {
    /// Creates a candle with only the mandatory fields set.
    pub fn new(
        open_time_ms: i64,
        close_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> Self {
        Self {
            open_time_ms,
            close_time_ms,
            open,
            high,
            low,
            close,
            volume,
            quote_volume: None,
            trade_count: None,
            taker_buy_volume: None,
            taker_buy_quote_volume: None,
        }
    }

    /// Duration in milliseconds, or `None` on overflow / inverted times.
    pub fn duration_ms(&self) -> Option<i64> {
        self.close_time_ms.checked_sub(self.open_time_ms)
    }

    /// High minus low. May be negative or non-finite for invalid input;
    /// validation reports those cases separately.
    pub fn range(&self) -> f64 {
        self.high - self.low
    }

    /// Absolute close-minus-open body size.
    pub fn body(&self) -> f64 {
        (self.close - self.open).abs()
    }

    /// Returns `true` when the close is at or above the open.
    pub fn is_bullish(&self) -> bool {
        self.close >= self.open
    }
}

/// Tunable validation thresholds.
///
/// The default configuration checks structural rules only: no expected
/// interval, no range cap, and gaps reported as warnings. Tighten the
/// fields when the caller knows the interval it requested.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValidationConfig {
    /// Expected interval length in milliseconds, if known. Enables the
    /// duration, alignment, and gap checks.
    pub expected_interval_ms: Option<i64>,
    /// Maximum allowed `(high - low) / low` fraction before an
    /// excessive-range warning is raised. `None` disables the check.
    pub max_range_fraction: Option<f64>,
    /// Absolute tolerance for price-ordering comparisons, absorbing
    /// venue rounding. Must be finite and non-negative to take effect;
    /// otherwise it is treated as zero.
    pub price_tolerance: f64,
    /// Absolute tolerance for volume comparisons, as above.
    pub volume_tolerance: f64,
    /// When `true`, a zero-volume candle is a warning. Venues that emit
    /// flat placeholder candles for quiet intervals may disable this.
    pub warn_on_zero_volume: bool,
    /// When `true`, series gaps are warnings. Only applies when an
    /// expected interval is configured.
    pub warn_on_gaps: bool,
}

impl Default for ValidationConfig {
    fn default() -> Self {
        Self {
            expected_interval_ms: None,
            max_range_fraction: None,
            price_tolerance: 0.0,
            volume_tolerance: 0.0,
            warn_on_zero_volume: true,
            warn_on_gaps: true,
        }
    }
}

impl ValidationConfig {
    /// Creates a configuration for a known interval, e.g. `60_000` for
    /// one-minute candles.
    pub fn for_interval(interval_ms: i64) -> Self {
        Self {
            expected_interval_ms: Some(interval_ms),
            ..Self::default()
        }
    }

    /// Effective price tolerance: the configured value when it is a
    /// usable finite, non-negative number, otherwise zero.
    pub fn effective_price_tolerance(&self) -> f64 {
        sane_tolerance(self.price_tolerance)
    }

    /// Effective volume tolerance, sanitised like the price tolerance.
    pub fn effective_volume_tolerance(&self) -> f64 {
        sane_tolerance(self.volume_tolerance)
    }
}

/// Returns `value` when finite and non-negative, otherwise zero.
pub fn sane_tolerance(value: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        0.0
    }
}

/// Outcome of validating one candle or a whole series.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationReport {
    /// All findings, in input order.
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    /// Creates an empty report (no findings).
    pub fn new() -> Self {
        Self { issues: Vec::new() }
    }

    /// Returns `true` when there are no error-severity findings.
    /// Warnings do not make a report invalid.
    pub fn is_valid(&self) -> bool {
        !self.issues.iter().any(ValidationIssue::is_error)
    }

    /// Returns `true` when there are no findings at all.
    pub fn is_clean(&self) -> bool {
        self.issues.is_empty()
    }

    /// Number of error-severity findings.
    pub fn error_count(&self) -> usize {
        self.issues.iter().filter(|issue| issue.is_error()).count()
    }

    /// Number of warning-severity findings.
    pub fn warning_count(&self) -> usize {
        self.issues.len() - self.error_count()
    }

    /// Indices of candles that carry at least one error, deduplicated
    /// and in ascending order.
    pub fn invalid_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = Vec::new();
        for issue in &self.issues {
            if issue.is_error() && !indices.contains(&issue.index) {
                indices.push(issue.index);
            }
        }
        indices.sort_unstable();
        indices
    }

    /// All findings of one kind, in report order.
    pub fn issues_of_kind(&self, kind: IssueKind) -> Vec<&ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.kind == kind)
            .collect()
    }
}

/// Validates a single candle under the default configuration.
pub fn validate_candle(candle: &Candle) -> ValidationReport {
    validate_candle_with(candle, &ValidationConfig::default())
}

/// Validates a single candle under an explicit configuration.
pub fn validate_candle_with(candle: &Candle, config: &ValidationConfig) -> ValidationReport {
    let mut report = ValidationReport::new();
    validate_one(candle, 0, config, &mut report.issues);
    report
}

/// Validates an ordered series under the default configuration.
///
/// An empty series yields one [`IssueKind::EmptySeries`] error rather
/// than silently passing, so callers notice a missing data fetch.
pub fn validate_series(candles: &[Candle]) -> ValidationReport {
    validate_series_with(candles, &ValidationConfig::default())
}

/// Validates an ordered series under an explicit configuration.
///
/// Beyond per-candle rules this checks that open times strictly
/// increase, flags duplicates, and — when an interval is configured —
/// warns about gaps larger than one interval.
pub fn validate_series_with(candles: &[Candle], config: &ValidationConfig) -> ValidationReport {
    let mut report = ValidationReport::new();
    if candles.is_empty() {
        report.issues.push(ValidationIssue::error(
            0,
            IssueKind::EmptySeries,
            "series contains no candles".to_string(),
        ));
        return report;
    }
    for (index, candle) in candles.iter().enumerate() {
        validate_one(candle, index, config, &mut report.issues);
        if index > 0 {
            validate_adjacent(
                &candles[index - 1],
                candle,
                index,
                config,
                &mut report.issues,
            );
        }
    }
    report
}

/// Returns only the candles of `candles` that carry no error, keeping
/// their original order. Series-level findings (ordering, gaps) still
/// mark the offending candle as invalid.
pub fn filter_valid(candles: &[Candle], config: &ValidationConfig) -> Vec<Candle> {
    let report = validate_series_with(candles, config);
    let invalid = report.invalid_indices();
    candles
        .iter()
        .enumerate()
        .filter(|(index, _)| !invalid.contains(index))
        .map(|(_, candle)| *candle)
        .collect()
}

/// Counts how many intervals are missing between two open times.
///
/// Returns `0` when the times are consecutive, adjacent-but-overlapping,
/// inverted, or when `interval_ms` is not positive. Arithmetic is
/// checked, so extreme timestamps cannot overflow.
pub fn missing_intervals(prev_open_ms: i64, next_open_ms: i64, interval_ms: i64) -> i64 {
    if interval_ms <= 0 {
        return 0;
    }
    let Some(delta) = next_open_ms.checked_sub(prev_open_ms) else {
        return 0;
    };
    if delta <= interval_ms {
        return 0;
    }
    delta / interval_ms - 1
}

/// Core per-candle checks shared by single and series validation.
pub fn validate_one(
    candle: &Candle,
    index: usize,
    config: &ValidationConfig,
    issues: &mut Vec<ValidationIssue>,
) {
    let price_tol = config.effective_price_tolerance();
    let volume_tol = config.effective_volume_tolerance();

    validate_prices(candle, index, price_tol, issues);
    validate_volumes(candle, index, volume_tol, issues);
    validate_times(candle, index, config, issues);

    if config.warn_on_zero_volume && candle.volume.is_finite() && candle.volume <= volume_tol {
        issues.push(ValidationIssue::warning(
            index,
            IssueKind::ZeroVolume,
            format!("candle {index} has zero volume"),
        ));
    }
    if prices_are_finite(candle)
        && candle.volume.is_finite()
        && candle.volume > volume_tol
        && (candle.high - candle.low).abs() <= price_tol
    {
        issues.push(ValidationIssue::warning(
            index,
            IssueKind::FlatWithVolume,
            format!("candle {index} is flat despite non-zero volume"),
        ));
    }
    if let Some(max_fraction) = config.max_range_fraction {
        validate_range_fraction(candle, index, max_fraction, issues);
    }
}

/// Returns `true` when all four prices are finite.
pub fn prices_are_finite(candle: &Candle) -> bool {
    candle.open.is_finite()
        && candle.high.is_finite()
        && candle.low.is_finite()
        && candle.close.is_finite()
}

/// Price finiteness, positivity, and OHLC ordering checks.
pub fn validate_prices(
    candle: &Candle,
    index: usize,
    price_tol: f64,
    issues: &mut Vec<ValidationIssue>,
) {
    let fields = [
        ("open", candle.open),
        ("high", candle.high),
        ("low", candle.low),
        ("close", candle.close),
    ];
    let mut all_finite = true;
    for (name, value) in fields {
        if !value.is_finite() {
            all_finite = false;
            issues.push(ValidationIssue::error(
                index,
                IssueKind::NonFinitePrice,
                format!("candle {index} {name} price is not finite: {value}"),
            ));
        } else if value <= 0.0 {
            issues.push(ValidationIssue::error(
                index,
                IssueKind::NonPositivePrice,
                format!("candle {index} {name} price is not positive: {value}"),
            ));
        }
    }
    if !all_finite {
        // Ordering comparisons against NaN/infinity would only add
        // noise on top of the real problem already reported.
        return;
    }
    if candle.high + price_tol < candle.low {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::HighBelowLow,
            format!(
                "candle {index} high {} is below low {}",
                candle.high, candle.low
            ),
        ));
    }
    let body_high = candle.open.max(candle.close);
    if candle.high + price_tol < body_high {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::HighBelowOpenOrClose,
            format!(
                "candle {index} high {} is below open/close {}",
                candle.high, body_high
            ),
        ));
    }
    let body_low = candle.open.min(candle.close);
    if candle.low - price_tol > body_low {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::LowAboveOpenOrClose,
            format!(
                "candle {index} low {} is above open/close {}",
                candle.low, body_low
            ),
        ));
    }
}

/// Volume, quote-volume, and taker-buy consistency checks.
pub fn validate_volumes(
    candle: &Candle,
    index: usize,
    volume_tol: f64,
    issues: &mut Vec<ValidationIssue>,
) {
    if !candle.volume.is_finite() || candle.volume < 0.0 {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::InvalidVolume,
            format!("candle {index} volume is invalid: {}", candle.volume),
        ));
    }
    if let Some(quote) = candle.quote_volume {
        if !quote.is_finite() || quote < 0.0 {
            issues.push(ValidationIssue::error(
                index,
                IssueKind::InvalidQuoteVolume,
                format!("candle {index} quote volume is invalid: {quote}"),
            ));
        }
    }
    if let Some(taker) = candle.taker_buy_volume {
        if !taker.is_finite() || taker < 0.0 || taker > candle.volume + volume_tol {
            issues.push(ValidationIssue::error(
                index,
                IssueKind::TakerBuyExceedsVolume,
                format!(
                    "candle {index} taker-buy volume {taker} exceeds volume {}",
                    candle.volume
                ),
            ));
        }
    }
    if let (Some(taker_quote), Some(quote)) = (candle.taker_buy_quote_volume, candle.quote_volume) {
        if !taker_quote.is_finite() || taker_quote < 0.0 || taker_quote > quote + volume_tol {
            issues.push(ValidationIssue::error(
                index,
                IssueKind::TakerBuyQuoteExceedsQuoteVolume,
                format!(
                    "candle {index} taker-buy quote volume {taker_quote} \
                     exceeds quote volume {quote}"
                ),
            ));
        }
    }
}

/// Timestamp sanity, plus duration/alignment when an interval is known.
///
/// Venue close times are often `open + interval - 1` (inclusive last
/// millisecond), so both `interval` and `interval - 1` durations pass.
pub fn validate_times(
    candle: &Candle,
    index: usize,
    config: &ValidationConfig,
    issues: &mut Vec<ValidationIssue>,
) {
    if candle.open_time_ms <= 0 {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::NonPositiveOpenTime,
            format!(
                "candle {index} open time is not positive: {}",
                candle.open_time_ms
            ),
        ));
    }
    match candle.duration_ms() {
        Some(duration) if duration < 0 => {
            issues.push(ValidationIssue::error(
                index,
                IssueKind::CloseBeforeOpen,
                format!(
                    "candle {index} closes at {} before opening at {}",
                    candle.close_time_ms, candle.open_time_ms
                ),
            ));
        }
        Some(duration) => {
            if let Some(interval) = config.expected_interval_ms {
                if interval > 0 && duration != interval && duration != interval - 1 {
                    issues.push(ValidationIssue::warning(
                        index,
                        IssueKind::UnexpectedDuration,
                        format!(
                            "candle {index} duration {duration}ms differs \
                             from expected interval {interval}ms"
                        ),
                    ));
                }
            }
        }
        None => {
            issues.push(ValidationIssue::error(
                index,
                IssueKind::CloseBeforeOpen,
                format!("candle {index} timestamps overflow when subtracted"),
            ));
        }
    }
    if let Some(interval) = config.expected_interval_ms {
        if interval > 0 && candle.open_time_ms > 0 && candle.open_time_ms % interval != 0 {
            issues.push(ValidationIssue::warning(
                index,
                IssueKind::MisalignedOpenTime,
                format!(
                    "candle {index} open time {} is not aligned to \
                     {interval}ms boundaries",
                    candle.open_time_ms
                ),
            ));
        }
    }
}

/// Excessive-range warning against a configured maximum fraction.
pub fn validate_range_fraction(
    candle: &Candle,
    index: usize,
    max_fraction: f64,
    issues: &mut Vec<ValidationIssue>,
) {
    if !max_fraction.is_finite() || max_fraction < 0.0 {
        return;
    }
    if !prices_are_finite(candle) || candle.low <= 0.0 {
        return;
    }
    let fraction = candle.range() / candle.low;
    if fraction > max_fraction {
        issues.push(ValidationIssue::warning(
            index,
            IssueKind::ExcessiveRange,
            format!(
                "candle {index} range fraction {fraction:.4} exceeds \
                 configured maximum {max_fraction:.4}"
            ),
        ));
    }
}

/// Ordering, duplicate, and gap checks between neighbouring candles.
pub fn validate_adjacent(
    prev: &Candle,
    next: &Candle,
    index: usize,
    config: &ValidationConfig,
    issues: &mut Vec<ValidationIssue>,
) {
    if next.open_time_ms == prev.open_time_ms {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::DuplicateTimestamp,
            format!("candle {index} duplicates open time {}", next.open_time_ms),
        ));
        return;
    }
    if next.open_time_ms < prev.open_time_ms {
        issues.push(ValidationIssue::error(
            index,
            IssueKind::NonIncreasingTimestamp,
            format!(
                "candle {index} open time {} is before previous {}",
                next.open_time_ms, prev.open_time_ms
            ),
        ));
        return;
    }
    if config.warn_on_gaps {
        if let Some(interval) = config.expected_interval_ms {
            let missing = missing_intervals(prev.open_time_ms, next.open_time_ms, interval);
            if missing > 0 {
                issues.push(ValidationIssue::warning(
                    index,
                    IssueKind::GapInSeries,
                    format!("{missing} interval(s) missing before candle {index}"),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good_candle(open_time_ms: i64) -> Candle {
        Candle::new(
            open_time_ms,
            open_time_ms + 59_999,
            100.0,
            110.0,
            95.0,
            105.0,
            12.5,
        )
    }

    #[test]
    fn valid_candle_and_series_pass_clean() {
        let report = validate_candle(&good_candle(1_700_000_040_000));
        assert!(report.is_valid());
        assert!(report.is_clean());

        let base = 1_700_000_040_000;
        let series = vec![
            good_candle(base),
            good_candle(base + 60_000),
            good_candle(base + 120_000),
        ];
        let config = ValidationConfig::for_interval(60_000);
        let report = validate_series_with(&series, &config);
        assert!(report.is_clean(), "unexpected issues: {:?}", report.issues);
    }

    #[test]
    fn ordering_violations_are_errors() {
        // High below close, low above open.
        let bad = Candle::new(
            1_700_000_040_000,
            1_700_000_099_999,
            100.0,
            101.0,
            99.0,
            105.0,
            1.0,
        );
        let report = validate_candle(&bad);
        assert!(!report.is_valid());
        assert_eq!(
            report.issues_of_kind(IssueKind::HighBelowOpenOrClose).len(),
            1
        );

        let inverted = Candle::new(
            1_700_000_040_000,
            1_700_000_099_999,
            100.0,
            90.0,
            110.0,
            100.0,
            1.0,
        );
        let report = validate_candle(&inverted);
        assert_eq!(report.issues_of_kind(IssueKind::HighBelowLow).len(), 1);
    }

    #[test]
    fn non_finite_and_non_positive_values_are_errors() {
        let mut candle = good_candle(1_700_000_040_000);
        candle.close = f64::NAN;
        candle.volume = -1.0;
        let report = validate_candle(&candle);
        assert_eq!(report.issues_of_kind(IssueKind::NonFinitePrice).len(), 1);
        assert_eq!(report.issues_of_kind(IssueKind::InvalidVolume).len(), 1);

        let mut zero_priced = good_candle(1_700_000_040_000);
        zero_priced.low = 0.0;
        let report = validate_candle(&zero_priced);
        assert_eq!(report.issues_of_kind(IssueKind::NonPositivePrice).len(), 1);
    }

    #[test]
    fn taker_buy_and_time_rules_are_checked() {
        let mut candle = good_candle(1_700_000_040_000);
        candle.quote_volume = Some(1_000.0);
        candle.taker_buy_volume = Some(99.0);
        candle.taker_buy_quote_volume = Some(2_000.0);
        let report = validate_candle(&candle);
        assert_eq!(
            report
                .issues_of_kind(IssueKind::TakerBuyExceedsVolume)
                .len(),
            1
        );
        assert_eq!(
            report
                .issues_of_kind(IssueKind::TakerBuyQuoteExceedsQuoteVolume)
                .len(),
            1
        );

        let backwards = Candle::new(2_000, 1_000, 100.0, 110.0, 95.0, 105.0, 1.0);
        let report = validate_candle(&backwards);
        assert_eq!(report.issues_of_kind(IssueKind::CloseBeforeOpen).len(), 1);
    }

    #[test]
    fn series_gaps_duplicates_and_empty_input() {
        let empty = validate_series(&[]);
        assert!(!empty.is_valid());
        assert_eq!(empty.issues_of_kind(IssueKind::EmptySeries).len(), 1);

        let base = 1_700_000_040_000;
        let config = ValidationConfig::for_interval(60_000);
        let gapped = vec![good_candle(base), good_candle(base + 240_000)];
        let report = validate_series_with(&gapped, &config);
        assert!(report.is_valid());
        assert_eq!(report.issues_of_kind(IssueKind::GapInSeries).len(), 1);
        assert_eq!(missing_intervals(base, base + 240_000, 60_000), 3);
        assert_eq!(missing_intervals(base, base + 60_000, 60_000), 0);
        assert_eq!(missing_intervals(base, base, 0), 0);

        let duplicated = vec![good_candle(base), good_candle(base)];
        let report = validate_series_with(&duplicated, &config);
        assert!(!report.is_valid());
        assert_eq!(report.invalid_indices(), vec![1]);
    }

    #[test]
    fn warnings_do_not_invalidate_and_filter_keeps_good_candles() {
        let base = 1_700_000_040_000;
        let mut quiet = good_candle(base + 60_000);
        quiet.volume = 0.0;
        let mut broken = good_candle(base + 120_000);
        broken.high = 1.0;
        let series = vec![good_candle(base), quiet, broken];

        let report = validate_series(&series);
        assert_eq!(report.warning_count(), 1);
        assert!(report.error_count() >= 1);

        let kept = filter_valid(&series, &ValidationConfig::default());
        assert_eq!(kept.len(), 2);
        assert!((kept[0].close - 105.0).abs() < f64::EPSILON);
    }

    #[test]
    fn tolerance_absorbs_rounding_noise() {
        let mut candle = good_candle(1_700_000_040_000);
        candle.high = candle.close - 0.000_001;
        assert!(!validate_candle(&candle).is_valid());

        let config = ValidationConfig {
            price_tolerance: 0.000_01,
            ..ValidationConfig::default()
        };
        assert!(validate_candle_with(&candle, &config).is_valid());
        assert!((sane_tolerance(f64::NAN) - 0.0).abs() < f64::EPSILON);
        assert!((sane_tolerance(-1.0) - 0.0).abs() < f64::EPSILON);
    }
}
