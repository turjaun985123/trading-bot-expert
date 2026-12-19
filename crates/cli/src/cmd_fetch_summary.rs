//! Fetch-result summary formatting for the Trading Bot Expert CLI.
//!
//! Pure, standalone logic: given the open times of fetched candles (for
//! example BTCUSDT 15m candles from a testnet fetch) it computes the count,
//! first/last times, span, expected count, duplicates, out-of-order entries
//! and gaps, then renders a one-line or multi-line human summary.
//!
//! No network, file I/O, API keys, or external crates are used. Timestamps
//! are Unix milliseconds rendered as UTC. Malformed input (empty slices,
//! non-positive intervals, duplicates, reversed times) never panics.

/// Milliseconds in one minute.
pub const MINUTE_MS: i64 = 60_000;
/// Milliseconds in fifteen minutes, the Step 3 timeframe.
pub const FIFTEEN_MINUTES_MS: i64 = 15 * MINUTE_MS;
/// Milliseconds in one hour.
pub const HOUR_MS: i64 = 60 * MINUTE_MS;
/// Milliseconds in one day.
pub const DAY_MS: i64 = 24 * HOUR_MS;
/// Maximum number of gap lines shown by default in a summary block.
pub const DEFAULT_MAX_GAP_LINES: usize = 5;
/// Maximum length, in characters, of a sanitized symbol/interval label.
pub const MAX_LABEL_CHARS: usize = 32;

/// Open and close timestamps of one fetched candle, in Unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CandleStamp {
    /// Candle open time in Unix milliseconds.
    pub open_time_ms: i64,
    /// Candle close time in Unix milliseconds.
    pub close_time_ms: i64,
}

impl CandleStamp {
    /// Create a stamp from open and close times in Unix milliseconds.
    pub fn new(open_time_ms: i64, close_time_ms: i64) -> Self {
        Self {
            open_time_ms,
            close_time_ms,
        }
    }

    /// Candle duration in milliseconds, saturating and never negative.
    pub fn duration_ms(&self) -> i64 {
        self.close_time_ms.saturating_sub(self.open_time_ms).max(0)
    }
}

/// One gap between two consecutive fetched candles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gap {
    /// Index of the candle immediately before the gap.
    pub after_index: usize,
    /// Open time of the candle before the gap, in Unix milliseconds.
    pub previous_open_ms: i64,
    /// Open time of the candle after the gap, in Unix milliseconds.
    pub next_open_ms: i64,
    /// Open time the next candle was expected at (`previous + interval`).
    pub expected_open_ms: i64,
    /// Actual step from the previous candle to the next, in milliseconds.
    pub step_ms: i64,
    /// Amount by which the step exceeds one interval, in milliseconds.
    pub excess_ms: i64,
    /// Number of interval slots strictly between the two candles.
    pub missing_count: u64,
}

impl Gap {
    /// Render this gap as a single human-readable line.
    pub fn format_line(&self) -> String {
        let after = self.after_index;
        let expected = format_timestamp_ms(self.expected_open_ms);
        let actual = format_timestamp_ms(self.next_open_ms);
        let missing = self.missing_count;
        let excess = format_duration_ms(self.excess_ms);
        format!(
            "gap after candle {after}: expected {expected}, got {actual}, \
             missing {missing}, excess {excess}"
        )
    }
}

/// Summary of one fetch result: count, time range, and gap analysis.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FetchSummary {
    /// Number of candles in the fetch result.
    pub count: usize,
    /// Open time of the first candle as returned, if any.
    pub first_open_ms: Option<i64>,
    /// Open time of the last candle as returned, if any.
    pub last_open_ms: Option<i64>,
    /// Earliest open time present, if any.
    pub earliest_open_ms: Option<i64>,
    /// Latest open time present, if any.
    pub latest_open_ms: Option<i64>,
    /// Close time of the last candle, when stamps were supplied.
    pub last_close_ms: Option<i64>,
    /// Expected interval between candles in milliseconds; `0` if unknown.
    pub interval_ms: i64,
    /// `latest - earliest` in milliseconds; `0` for fewer than two candles.
    pub span_ms: i64,
    /// Candles expected across the earliest..=latest range at the interval.
    pub expected_count: u64,
    /// Total missing interval slots across all gaps.
    pub missing_total: u64,
    /// Adjacent pairs with identical open times.
    pub duplicate_count: usize,
    /// Adjacent pairs whose open time goes backwards.
    pub out_of_order_count: usize,
    /// Every detected gap, in input order.
    pub gaps: Vec<Gap>,
}

impl FetchSummary {
    /// Number of candles summarized.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the fetch returned no candles.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether any gap was detected.
    pub fn has_gaps(&self) -> bool {
        !self.gaps.is_empty()
    }

    /// Whether the result is non-empty with no gaps, duplicates, or
    /// out-of-order candles.
    pub fn is_contiguous(&self) -> bool {
        self.count > 0
            && self.gaps.is_empty()
            && self.duplicate_count == 0
            && self.out_of_order_count == 0
    }

    /// Fraction of expected candles present, clamped to `0.0..=1.0`.
    ///
    /// Returns `0.0` for an empty result.
    pub fn coverage_ratio(&self) -> f64 {
        if self.count == 0 || self.expected_count == 0 {
            return 0.0;
        }
        let ratio = self.count as f64 / self.expected_count as f64;
        ratio.clamp(0.0, 1.0)
    }

    /// Coverage as a percentage in `0.0..=100.0`.
    pub fn coverage_percent(&self) -> f64 {
        self.coverage_ratio() * 100.0
    }

    /// One-line summary, e.g.
    /// `BTCUSDT 15m: 96 candles, 1970-01-01T00:00:00.000Z to ..., gaps 0`.
    pub fn format_one_line(&self, symbol: &str, interval_label: &str) -> String {
        let symbol = sanitize_label(symbol);
        let interval_label = sanitize_label(interval_label);
        if self.is_empty() {
            return format!("{symbol} {interval_label}: 0 candles (no data)");
        }
        let count = self.count;
        let first = format_optional_timestamp(self.first_open_ms);
        let last = format_optional_timestamp(self.last_open_ms);
        let gap_count = self.gaps.len();
        let missing = self.missing_total;
        let duplicates = self.duplicate_count;
        let out_of_order = self.out_of_order_count;
        format!(
            "{symbol} {interval_label}: {count} candles, {first} to {last}, \
             gaps {gap_count} (missing {missing}), duplicates {duplicates}, \
             out-of-order {out_of_order}"
        )
    }

    /// Gap lines, showing at most `max_shown` gaps plus a remainder line.
    pub fn format_gap_lines(&self, max_shown: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for gap in self.gaps.iter().take(max_shown) {
            lines.push(gap.format_line());
        }
        if self.gaps.len() > max_shown {
            let remaining = self.gaps.len() - max_shown;
            lines.push(format!("... and {remaining} more gap(s)"));
        }
        lines
    }

    /// Multi-line summary block with one field per line.
    pub fn format_block(&self, symbol: &str, interval_label: &str) -> String {
        let symbol = sanitize_label(symbol);
        let interval_label = sanitize_label(interval_label);
        let count = self.count;
        let first = format_optional_timestamp(self.first_open_ms);
        let last = format_optional_timestamp(self.last_open_ms);
        let span = format_duration_ms(self.span_ms);
        let span_ms = self.span_ms;
        let expected = self.expected_count;
        let interval = if self.interval_ms > 0 {
            format_duration_ms(self.interval_ms)
        } else {
            "unknown".to_string()
        };
        let gap_count = self.gaps.len();
        let missing = self.missing_total;
        let duplicates = self.duplicate_count;
        let out_of_order = self.out_of_order_count;
        let coverage = self.coverage_percent();
        let mut lines = vec![
            format!("{symbol} {interval_label} fetch summary"),
            format!("  candles: {count}"),
            format!("  first: {first}"),
            format!("  last: {last}"),
            format!("  span: {span} ({span_ms} ms)"),
            format!("  expected: {expected} (interval {interval})"),
            format!("  gaps: {gap_count} (missing {missing})"),
            format!("  duplicates: {duplicates}"),
            format!("  out-of-order: {out_of_order}"),
            format!("  coverage: {coverage:.1}%"),
        ];
        if let Some(close_ms) = self.last_close_ms {
            let close = format_timestamp_ms(close_ms);
            lines.push(format!("  last close: {close}"));
        }
        for gap_line in self.format_gap_lines(DEFAULT_MAX_GAP_LINES) {
            lines.push(format!("  {gap_line}"));
        }
        lines.join("\n")
    }
}

/// Trim a label, replace control characters with spaces, cap its length,
/// and fall back to `"?"` when nothing printable remains.
pub fn sanitize_label(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .take(MAX_LABEL_CHARS)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "?".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Number of interval slots strictly between two open times.
///
/// Returns `0` when the interval is non-positive or the step does not
/// exceed one interval.
pub fn count_missing_between(previous_open_ms: i64, next_open_ms: i64, interval_ms: i64) -> u64 {
    if interval_ms <= 0 {
        return 0;
    }
    let step = next_open_ms.saturating_sub(previous_open_ms);
    if step <= interval_ms {
        return 0;
    }
    // Slots at previous+interval, previous+2*interval, ... before next.
    ((step - 1) / interval_ms) as u64
}

/// Candles expected from `first_open_ms` to `last_open_ms` inclusive at the
/// given interval. Returns `0` for an empty/invalid range and `1` when the
/// interval is unknown but the range is a single instant or reversed-safe.
pub fn expected_count_for_range(first_open_ms: i64, last_open_ms: i64, interval_ms: i64) -> u64 {
    if last_open_ms < first_open_ms {
        return 0;
    }
    if interval_ms <= 0 {
        return 1;
    }
    let span = last_open_ms.saturating_sub(first_open_ms);
    (span / interval_ms) as u64 + 1
}

/// Summarize fetched candle open times at an expected interval.
///
/// A non-positive `interval_ms` means "unknown": no gaps are reported and
/// the expected count falls back to the actual count.
pub fn summarize_open_times(open_times_ms: &[i64], interval_ms: i64) -> FetchSummary {
    summarize_inner(open_times_ms, None, interval_ms)
}

/// Summarize fetched candle stamps; also records the last close time.
pub fn summarize_stamps(stamps: &[CandleStamp], interval_ms: i64) -> FetchSummary {
    let open_times: Vec<i64> = stamps.iter().map(|stamp| stamp.open_time_ms).collect();
    let last_close = stamps.last().map(|stamp| stamp.close_time_ms);
    summarize_inner(&open_times, last_close, interval_ms)
}

/// Shared summarization core. `last_close_ms` is `None` for open-time input.
pub fn summarize_inner(
    open_times_ms: &[i64],
    last_close_ms: Option<i64>,
    interval_ms: i64,
) -> FetchSummary {
    let interval = if interval_ms > 0 { interval_ms } else { 0 };
    let count = open_times_ms.len();
    let first = open_times_ms.first().copied();
    let last = open_times_ms.last().copied();
    let earliest = open_times_ms.iter().copied().min();
    let latest = open_times_ms.iter().copied().max();
    let span_ms = match (earliest, latest) {
        (Some(low), Some(high)) => high.saturating_sub(low).max(0),
        _ => 0,
    };

    let mut gaps = Vec::new();
    let mut missing_total: u64 = 0;
    let mut duplicate_count: usize = 0;
    let mut out_of_order_count: usize = 0;
    for (index, pair) in open_times_ms.windows(2).enumerate() {
        let previous = pair[0];
        let next = pair[1];
        let step = next.saturating_sub(previous);
        if step == 0 {
            duplicate_count = duplicate_count.saturating_add(1);
        } else if step < 0 {
            out_of_order_count = out_of_order_count.saturating_add(1);
        } else if interval > 0 && step > interval {
            let missing = count_missing_between(previous, next, interval);
            missing_total = missing_total.saturating_add(missing);
            gaps.push(Gap {
                after_index: index,
                previous_open_ms: previous,
                next_open_ms: next,
                expected_open_ms: previous.saturating_add(interval),
                step_ms: step,
                excess_ms: step.saturating_sub(interval),
                missing_count: missing,
            });
        }
    }

    let expected_count = match (earliest, latest) {
        (Some(low), Some(high)) if interval > 0 => expected_count_for_range(low, high, interval),
        _ => count as u64,
    };

    FetchSummary {
        count,
        first_open_ms: first,
        last_open_ms: last,
        earliest_open_ms: earliest,
        latest_open_ms: latest,
        last_close_ms,
        interval_ms: interval,
        span_ms,
        expected_count,
        missing_total,
        duplicate_count,
        out_of_order_count,
        gaps,
    }
}

/// Render an optional timestamp, or `"none"` when absent.
pub fn format_optional_timestamp(open_time_ms: Option<i64>) -> String {
    match open_time_ms {
        Some(ms) => format_timestamp_ms(ms),
        None => "none".to_string(),
    }
}

/// Format Unix milliseconds as UTC `YYYY-MM-DDTHH:MM:SS.mmmZ`.
///
/// Uses the civil-from-days algorithm; correct for negative timestamps.
pub fn format_timestamp_ms(unix_ms: i64) -> String {
    let days = unix_ms.div_euclid(DAY_MS);
    let day_ms = unix_ms.rem_euclid(DAY_MS);
    let hour = day_ms / HOUR_MS;
    let minute = (day_ms % HOUR_MS) / MINUTE_MS;
    let second = (day_ms % MINUTE_MS) / 1_000;
    let millis = day_ms % 1_000;

    // Howard Hinnant's civil_from_days, shifted so day 0 is 1970-01-01.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let mut year_of_era = day_of_era - day_of_era / 1_460;
    year_of_era += day_of_era / 36_524 - day_of_era / 146_096;
    year_of_era /= 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Format a duration in milliseconds compactly, e.g. `15m`, `1d 2h 3m`,
/// `1s 500ms`, `250ms`, or `-5m` for negative values.
pub fn format_duration_ms(duration_ms: i64) -> String {
    if duration_ms == 0 {
        return "0s".to_string();
    }
    let sign = if duration_ms < 0 { "-" } else { "" };
    let total = duration_ms.unsigned_abs();
    if total < 1_000 {
        return format!("{sign}{total}ms");
    }
    let days = total / DAY_MS as u64;
    let hours = (total % DAY_MS as u64) / HOUR_MS as u64;
    let minutes = (total % HOUR_MS as u64) / MINUTE_MS as u64;
    let seconds = (total % MINUTE_MS as u64) / 1_000;
    let millis = total % 1_000;
    let mut parts: Vec<String> = Vec::new();
    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hours > 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    if seconds > 0 {
        parts.push(format!("{seconds}s"));
    }
    if millis > 0 {
        parts.push(format!("{millis}ms"));
    }
    if parts.is_empty() {
        return format!("{sign}0s");
    }
    format!("{sign}{}", parts.join(" "))
}

/// Convenience: summarize open times and render the one-line form.
pub fn format_fetch_summary(
    symbol: &str,
    interval_label: &str,
    open_times_ms: &[i64],
    interval_ms: i64,
) -> String {
    summarize_open_times(open_times_ms, interval_ms).format_one_line(symbol, interval_label)
}

/// Convenience: summarize open times and render the multi-line block.
pub fn format_fetch_summary_block(
    symbol: &str,
    interval_label: &str,
    open_times_ms: &[i64],
    interval_ms: i64,
) -> String {
    summarize_open_times(open_times_ms, interval_ms).format_block(symbol, interval_label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_is_safe() {
        let summary = summarize_open_times(&[], FIFTEEN_MINUTES_MS);
        assert!(summary.is_empty());
        assert_eq!(summary.len(), 0);
        assert_eq!(summary.first_open_ms, None);
        assert_eq!(summary.expected_count, 0);
        assert!(!summary.has_gaps());
        assert!(!summary.is_contiguous());
        assert!(summary.coverage_ratio().abs() < f64::EPSILON);
        assert_eq!(
            summary.format_one_line("BTCUSDT", "15m"),
            "BTCUSDT 15m: 0 candles (no data)"
        );
        assert!(summary
            .format_block("BTCUSDT", "15m")
            .contains("first: none"));
    }

    #[test]
    fn contiguous_fifteen_minute_candles_have_no_gaps() {
        let times = [0, 900_000, 1_800_000, 2_700_000];
        let summary = summarize_open_times(&times, FIFTEEN_MINUTES_MS);
        assert_eq!(summary.count, 4);
        assert_eq!(summary.first_open_ms, Some(0));
        assert_eq!(summary.last_open_ms, Some(2_700_000));
        assert_eq!(summary.span_ms, 2_700_000);
        assert_eq!(summary.expected_count, 4);
        assert_eq!(summary.missing_total, 0);
        assert!(summary.is_contiguous());
        assert!((summary.coverage_ratio() - 1.0).abs() < f64::EPSILON);
        let line = summary.format_one_line("BTCUSDT", "15m");
        assert!(line.contains("4 candles"));
        assert!(line.contains("1970-01-01T00:00:00.000Z"));
        assert!(line.contains("gaps 0 (missing 0)"));
    }

    #[test]
    fn gap_counts_missing_slots() {
        // Candles at 0, 15m, then 60m: the 30m and 45m slots are missing.
        let times = [0, 900_000, 3_600_000];
        let summary = summarize_open_times(&times, FIFTEEN_MINUTES_MS);
        assert_eq!(summary.gaps.len(), 1);
        assert_eq!(summary.missing_total, 2);
        assert_eq!(summary.expected_count, 5);
        assert!(!summary.is_contiguous());
        let gap = summary.gaps[0];
        assert_eq!(gap.after_index, 1);
        assert_eq!(gap.expected_open_ms, 1_800_000);
        assert_eq!(gap.missing_count, 2);
        assert_eq!(count_missing_between(0, 900_000, FIFTEEN_MINUTES_MS), 0);
        assert_eq!(count_missing_between(0, 1_000_000, FIFTEEN_MINUTES_MS), 1);
        assert!((summary.coverage_percent() - 60.0).abs() < 1e-9);
        assert!(gap.format_line().contains("missing 2"));
    }

    #[test]
    fn duplicates_and_out_of_order_are_counted_not_gaps() {
        let times = [0, 900_000, 900_000, 450_000];
        let summary = summarize_open_times(&times, FIFTEEN_MINUTES_MS);
        assert_eq!(summary.duplicate_count, 1);
        assert_eq!(summary.out_of_order_count, 1);
        assert!(summary.gaps.is_empty());
        assert_eq!(summary.earliest_open_ms, Some(0));
        assert_eq!(summary.latest_open_ms, Some(900_000));
        assert!(!summary.is_contiguous());
    }

    #[test]
    fn timestamp_formatting_known_values() {
        assert_eq!(format_timestamp_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_timestamp_ms(1_700_000_000_000),
            "2023-11-14T22:13:20.000Z"
        );
        assert_eq!(format_timestamp_ms(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(format_optional_timestamp(None), "none");
    }

    #[test]
    fn duration_formatting_cases() {
        assert_eq!(format_duration_ms(0), "0s");
        assert_eq!(format_duration_ms(250), "250ms");
        assert_eq!(format_duration_ms(1_500), "1s 500ms");
        assert_eq!(format_duration_ms(FIFTEEN_MINUTES_MS), "15m");
        assert_eq!(format_duration_ms(DAY_MS + HOUR_MS), "1d 1h");
        assert_eq!(format_duration_ms(-300_000), "-5m");
    }

    #[test]
    fn unknown_interval_reports_no_gaps() {
        let times = [0, 10, 999_999_999];
        for interval in [0, -15] {
            let summary = summarize_open_times(&times, interval);
            assert_eq!(summary.interval_ms, 0);
            assert!(summary.gaps.is_empty());
            assert_eq!(summary.expected_count, 3);
            assert!(summary.format_block("BTCUSDT", "15m").contains("unknown"));
        }
        assert_eq!(expected_count_for_range(100, 50, FIFTEEN_MINUTES_MS), 0);
        assert_eq!(expected_count_for_range(50, 50, 0), 1);
    }

    #[test]
    fn stamps_record_last_close_and_block_fields() {
        let stamps = [
            CandleStamp::new(0, 899_999),
            CandleStamp::new(900_000, 1_799_999),
        ];
        assert_eq!(stamps[0].duration_ms(), 899_999);
        assert_eq!(CandleStamp::new(10, 5).duration_ms(), 0);
        let summary = summarize_stamps(&stamps, FIFTEEN_MINUTES_MS);
        assert_eq!(summary.last_close_ms, Some(1_799_999));
        let block = summary.format_block("BTCUSDT", "15m");
        assert!(block.contains("candles: 2"));
        assert!(block.contains("coverage: 100.0%"));
        assert!(block.contains("last close: 1970-01-01T00:29:59.999Z"));
    }

    #[test]
    fn labels_are_sanitized() {
        assert_eq!(sanitize_label("  BTCUSDT\n"), "BTCUSDT");
        assert_eq!(sanitize_label(""), "?");
        assert_eq!(sanitize_label(" \t "), "?");
        assert_eq!(sanitize_label("A\tB"), "A B");
        assert_eq!(sanitize_label(&"X".repeat(64)).chars().count(), 32);
    }

    #[test]
    fn gap_lines_truncate_with_remainder() {
        let step = FIFTEEN_MINUTES_MS;
        let times = [0, 3 * step, 6 * step, 9 * step];
        let summary = summarize_open_times(&times, step);
        assert_eq!(summary.gaps.len(), 3);
        let lines = summary.format_gap_lines(2);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2], "... and 1 more gap(s)");
        assert_eq!(summary.format_gap_lines(0).len(), 1);
        let rendered = format_fetch_summary("BTCUSDT", "15m", &times, step);
        assert!(rendered.contains("gaps 3 (missing 6)"));
        assert!(format_fetch_summary_block("BTCUSDT", "15m", &times, step)
            .contains("gaps: 3 (missing 6)"));
    }
}
