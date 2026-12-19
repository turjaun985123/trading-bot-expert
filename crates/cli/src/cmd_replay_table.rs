//! Plain-text formatting for the replay signal table.
//!
//! Step 3 replays candles for one symbol/timeframe pair (the owner gate is
//! BTCUSDT on the 15m timeframe with a fast 9 / slow 21 moving-average
//! crossover) and prints, per candle, the close, both moving averages, their
//! spread, and the resulting signal. This module owns only that rendering:
//! it is pure logic with no network or file I/O, places no orders, and makes
//! no claim about future prices. Callers supply already-computed rows; this
//! module formats them into a fixed-width ASCII table that stays readable in
//! any terminal and in CI logs.
//!
//! Malformed input is rendered, never panicked on: non-finite numbers become
//! `n/a`, empty input produces an explicit "no candles" line, labels are
//! sanitised so embedded newlines cannot break the table, and row limiting
//! keeps the most recent rows while reporting how many were omitted.

/// Default symbol for the Step 3 owner gate.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
/// Default timeframe label for the Step 3 owner gate.
pub const DEFAULT_TIMEFRAME: &str = "15m";
/// Default fast moving-average period.
pub const DEFAULT_FAST_PERIOD: usize = 9;
/// Default slow moving-average period.
pub const DEFAULT_SLOW_PERIOD: usize = 21;
/// Default number of decimal places used for prices.
pub const DEFAULT_PRICE_DECIMALS: usize = 2;
/// Upper bound on price decimal places; larger requests are clamped.
pub const MAX_PRICE_DECIMALS: usize = 8;
/// Upper bound on label length (symbol / timeframe) in the header.
pub const MAX_LABEL_CHARS: usize = 24;
/// Placeholder rendered for missing or non-finite numbers.
pub const NOT_AVAILABLE: &str = "n/a";

/// Signal attached to one replayed candle by the strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SignalKind {
    /// Fast average crossed above the slow average: enter long.
    Buy,
    /// Fast average crossed below the slow average: exit / go flat.
    Sell,
    /// No crossover on this candle.
    #[default]
    Hold,
}

impl SignalKind {
    /// Short uppercase label used in the signal column.
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalKind::Buy => "BUY",
            SignalKind::Sell => "SELL",
            SignalKind::Hold => "HOLD",
        }
    }

    /// Whether this signal is an actionable crossover (buy or sell).
    pub fn is_actionable(&self) -> bool {
        matches!(self, SignalKind::Buy | SignalKind::Sell)
    }
}

/// One replayed candle with its moving averages and signal.
///
/// `fast_ma` / `slow_ma` are `None` during the warm-up period before enough
/// candles exist to compute them.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayRow {
    /// Zero-based position of the candle in the replayed series.
    pub index: usize,
    /// Candle open time as Unix epoch milliseconds (UTC).
    pub timestamp_ms: i64,
    /// Candle close price.
    pub close: f64,
    /// Fast moving average at this candle, if warmed up.
    pub fast_ma: Option<f64>,
    /// Slow moving average at this candle, if warmed up.
    pub slow_ma: Option<f64>,
    /// Signal produced at this candle.
    pub signal: SignalKind,
}

impl ReplayRow {
    /// Builds a row from its parts.
    pub fn new(
        index: usize,
        timestamp_ms: i64,
        close: f64,
        fast_ma: Option<f64>,
        slow_ma: Option<f64>,
        signal: SignalKind,
    ) -> Self {
        Self {
            index,
            timestamp_ms,
            close,
            fast_ma,
            slow_ma,
            signal,
        }
    }

    /// Builds a hold row with no moving averages yet (warm-up candle).
    pub fn warmup(index: usize, timestamp_ms: i64, close: f64) -> Self {
        Self::new(index, timestamp_ms, close, None, None, SignalKind::Hold)
    }

    /// Fast minus slow average, when both exist and are finite.
    pub fn spread(&self) -> Option<f64> {
        match (self.fast_ma, self.slow_ma) {
            (Some(fast), Some(slow)) if fast.is_finite() && slow.is_finite() => {
                let spread = fast - slow;
                if spread.is_finite() {
                    Some(spread)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Whether this row carries an actionable crossover signal.
    pub fn is_signal(&self) -> bool {
        self.signal.is_actionable()
    }
}

/// Display options for the replay table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayTableConfig {
    /// Symbol label shown in the header, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Timeframe label shown in the header, e.g. `15m`.
    pub timeframe: String,
    /// Fast moving-average period named in the header.
    pub fast_period: usize,
    /// Slow moving-average period named in the header.
    pub slow_period: usize,
    /// Decimal places for prices and averages (clamped to
    /// [`MAX_PRICE_DECIMALS`] when rendering).
    pub price_decimals: usize,
    /// When set, only the most recent this-many visible rows are printed.
    /// `Some(0)` prints no data rows. `None` prints every visible row.
    pub max_rows: Option<usize>,
    /// When false, hold rows are hidden (the summary still counts them).
    pub show_hold: bool,
}

impl Default for ReplayTableConfig {
    fn default() -> Self {
        Self {
            symbol: DEFAULT_SYMBOL.to_string(),
            timeframe: DEFAULT_TIMEFRAME.to_string(),
            fast_period: DEFAULT_FAST_PERIOD,
            slow_period: DEFAULT_SLOW_PERIOD,
            price_decimals: DEFAULT_PRICE_DECIMALS,
            max_rows: None,
            show_hold: true,
        }
    }
}

impl ReplayTableConfig {
    /// Config for an explicit symbol/timeframe pair with default periods.
    pub fn new(symbol: &str, timeframe: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            timeframe: timeframe.to_string(),
            ..Self::default()
        }
    }

    /// Returns a copy that prints at most `max_rows` most-recent rows.
    pub fn with_max_rows(mut self, max_rows: usize) -> Self {
        self.max_rows = Some(max_rows);
        self
    }

    /// Returns a copy that hides hold rows.
    pub fn without_hold(mut self) -> Self {
        self.show_hold = false;
        self
    }

    /// Returns a copy with the given price decimal places.
    pub fn with_price_decimals(mut self, price_decimals: usize) -> Self {
        self.price_decimals = price_decimals;
        self
    }

    /// Human-readable problems with this config; empty when it is sound.
    ///
    /// Rendering still succeeds for an unsound config (values are clamped or
    /// replaced), so callers can surface these as warnings instead of
    /// failing the replay.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.symbol.trim().is_empty() {
            problems.push("symbol is empty".to_string());
        }
        if self.timeframe.trim().is_empty() {
            problems.push("timeframe is empty".to_string());
        }
        if self.fast_period == 0 {
            problems.push("fast period is 0; treated as 1".to_string());
        }
        if self.slow_period == 0 {
            problems.push("slow period is 0; treated as 1".to_string());
        }
        if self.fast_period > 0 && self.slow_period > 0 && self.fast_period >= self.slow_period {
            problems.push(format!(
                "fast period {} should be smaller than slow period {}",
                self.fast_period, self.slow_period
            ));
        }
        if self.price_decimals > MAX_PRICE_DECIMALS {
            problems.push(format!(
                "price decimals {} exceed the maximum {MAX_PRICE_DECIMALS}; clamped",
                self.price_decimals
            ));
        }
        if self.max_rows == Some(0) {
            problems.push("max_rows is 0; no data rows will be shown".to_string());
        }
        problems
    }

    /// A rendering-safe copy: labels sanitised, periods at least 1, price
    /// decimals clamped. `max_rows` and `show_hold` pass through unchanged.
    pub fn normalized(&self) -> Self {
        Self {
            symbol: sanitize_label(&self.symbol, "UNKNOWN", MAX_LABEL_CHARS),
            timeframe: sanitize_label(&self.timeframe, "?", MAX_LABEL_CHARS),
            fast_period: self.fast_period.max(1),
            slow_period: self.slow_period.max(1),
            price_decimals: self.price_decimals.min(MAX_PRICE_DECIMALS),
            max_rows: self.max_rows,
            show_hold: self.show_hold,
        }
    }
}

/// Aggregate counts and close movement over a set of replay rows.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplaySummary {
    /// Total rows summarised.
    pub total: usize,
    /// Rows with a buy signal.
    pub buy: usize,
    /// Rows with a sell signal.
    pub sell: usize,
    /// Rows with a hold signal.
    pub hold: usize,
    /// First finite close, if any.
    pub first_close: Option<f64>,
    /// Last finite close, if any.
    pub last_close: Option<f64>,
    /// Percent change from first to last finite close, when the first close
    /// is positive and the result is finite.
    pub change_pct: Option<f64>,
    /// Timestamp of the first row, if any.
    pub first_timestamp_ms: Option<i64>,
    /// Timestamp of the last row, if any.
    pub last_timestamp_ms: Option<i64>,
}

impl ReplaySummary {
    /// Number of actionable crossover signals (buy + sell).
    pub fn signal_count(&self) -> usize {
        self.buy.saturating_add(self.sell)
    }

    /// Whether any actionable signal occurred.
    pub fn has_signals(&self) -> bool {
        self.signal_count() > 0
    }
}

/// Summarises rows in order; non-finite closes are skipped for the
/// first/last close and the percent change.
pub fn summarize(rows: &[ReplayRow]) -> ReplaySummary {
    let mut summary = ReplaySummary {
        total: rows.len(),
        buy: 0,
        sell: 0,
        hold: 0,
        first_close: None,
        last_close: None,
        change_pct: None,
        first_timestamp_ms: rows.first().map(|row| row.timestamp_ms),
        last_timestamp_ms: rows.last().map(|row| row.timestamp_ms),
    };
    for row in rows {
        match row.signal {
            SignalKind::Buy => summary.buy = summary.buy.saturating_add(1),
            SignalKind::Sell => summary.sell = summary.sell.saturating_add(1),
            SignalKind::Hold => summary.hold = summary.hold.saturating_add(1),
        }
        if row.close.is_finite() {
            if summary.first_close.is_none() {
                summary.first_close = Some(row.close);
            }
            summary.last_close = Some(row.close);
        }
    }
    if let (Some(first), Some(last)) = (summary.first_close, summary.last_close) {
        if first > 0.0 {
            let change = (last - first) / first * 100.0;
            if change.is_finite() {
                summary.change_pct = Some(change);
            }
        }
    }
    summary
}

/// Cleans a label for single-line display: control characters are dropped,
/// whitespace runs collapse to one space, and the result is truncated to
/// `max_chars` characters. An empty result yields `fallback`.
pub fn sanitize_label(input: &str, fallback: &str, max_chars: usize) -> String {
    let cleaned: String = input.chars().filter(|ch| !ch.is_control()).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(max_chars).collect();
    let trimmed = truncated.trim_end();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Formats a price with `decimals` places (clamped to
/// [`MAX_PRICE_DECIMALS`]). Non-finite values render as [`NOT_AVAILABLE`]
/// and negative zero renders as positive zero.
pub fn format_price(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let precision = decimals.min(MAX_PRICE_DECIMALS);
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:.precision$}")
}

/// Like [`format_price`] but always shows an explicit sign; used for the
/// spread column. A spread that rounds to zero keeps the sign of the raw
/// value, which is the honest reading of a near-zero crossover gap.
pub fn format_signed_price(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let precision = decimals.min(MAX_PRICE_DECIMALS);
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:+.precision$}")
}

/// Formats an optional moving average; `None` renders as [`NOT_AVAILABLE`].
pub fn format_optional_price(value: Option<f64>, decimals: usize) -> String {
    match value {
        Some(inner) => format_price(inner, decimals),
        None => NOT_AVAILABLE.to_string(),
    }
}

/// Formats Unix epoch milliseconds as `YYYY-MM-DD HH:MM:SS` in UTC.
///
/// Implemented with the civil-from-days algorithm so the module needs no
/// date crate. Sub-second milliseconds are truncated toward the start of
/// their second, including for pre-epoch timestamps.
pub fn format_timestamp_ms(timestamp_ms: i64) -> String {
    let total_seconds = timestamp_ms.div_euclid(1_000);
    let days = total_seconds.div_euclid(86_400);
    let seconds_of_day = total_seconds.rem_euclid(86_400);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;

    // Howard Hinnant's civil_from_days, in i128 so extreme timestamps
    // cannot overflow intermediate products.
    let z = i128::from(days) + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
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

    let year_text = if (0..=9_999).contains(&year) {
        format!("{year:04}")
    } else {
        format!("{year}")
    };
    format!("{year_text}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// One row rendered to display strings, ready for column padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedReplayRow {
    /// Candle index as text.
    pub index: String,
    /// UTC timestamp text.
    pub time: String,
    /// Close price text.
    pub close: String,
    /// Fast moving-average text.
    pub fast_ma: String,
    /// Slow moving-average text.
    pub slow_ma: String,
    /// Signed spread text.
    pub spread: String,
    /// Signal label text.
    pub signal: String,
}

impl FormattedReplayRow {
    /// The seven cells in column order.
    pub fn cells(&self) -> [&str; 7] {
        [
            &self.index,
            &self.time,
            &self.close,
            &self.fast_ma,
            &self.slow_ma,
            &self.spread,
            &self.signal,
        ]
    }
}

/// Column headers for the replay table, in display order.
pub fn table_headers() -> [&'static str; 7] {
    [
        "#",
        "Time (UTC)",
        "Close",
        "Fast MA",
        "Slow MA",
        "Spread",
        "Signal",
    ]
}

/// Whether each column is right-aligned (numeric columns) or left-aligned.
pub fn column_right_align() -> [bool; 7] {
    [true, false, true, true, true, true, false]
}

/// Renders one row's cells to display strings under `config`'s precision.
pub fn format_row(row: &ReplayRow, config: &ReplayTableConfig) -> FormattedReplayRow {
    let decimals = config.price_decimals.min(MAX_PRICE_DECIMALS);
    FormattedReplayRow {
        index: row.index.to_string(),
        time: format_timestamp_ms(row.timestamp_ms),
        close: format_price(row.close, decimals),
        fast_ma: format_optional_price(row.fast_ma, decimals),
        slow_ma: format_optional_price(row.slow_ma, decimals),
        spread: match row.spread() {
            Some(spread) => format_signed_price(spread, decimals),
            None => NOT_AVAILABLE.to_string(),
        },
        signal: row.signal.as_str().to_string(),
    }
}

/// Joins cells into one padded line: `cell | cell | cell`.
///
/// Cells longer than their width are printed in full (the line simply grows);
/// mismatched slice lengths truncate to the shortest, never panic.
pub fn render_table_line(cells: &[&str], widths: &[usize], right_align: &[bool]) -> String {
    let parts: Vec<String> = cells
        .iter()
        .zip(widths.iter())
        .zip(right_align.iter())
        .map(|((cell, width), align_right)| {
            if *align_right {
                format!("{cell:>width$}")
            } else {
                format!("{cell:<width$}")
            }
        })
        .collect();
    parts.join(" | ").trim_end().to_string()
}

/// The dashed separator line matching the given column widths.
pub fn render_separator(widths: &[usize]) -> String {
    widths
        .iter()
        .map(|width| "-".repeat(*width))
        .collect::<Vec<_>>()
        .join("-+-")
}

/// One-line summary footer, e.g.
/// `Summary: 3 rows | buy 1 | sell 1 | hold 1 | close 100.00 -> 110.00 (+10.00%)`.
pub fn format_summary(summary: &ReplaySummary, price_decimals: usize) -> String {
    let mut line = format!(
        "Summary: {} rows | buy {} | sell {} | hold {}",
        summary.total, summary.buy, summary.sell, summary.hold
    );
    if let (Some(first), Some(last)) = (summary.first_close, summary.last_close) {
        line.push_str(&format!(
            " | close {} -> {}",
            format_price(first, price_decimals),
            format_price(last, price_decimals)
        ));
        if let Some(change) = summary.change_pct {
            let change = if change == 0.0 { 0.0 } else { change };
            line.push_str(&format!(" ({change:+.2}%)"));
        }
    }
    line
}

/// Formats the full replay table: header, column titles, separator, visible
/// rows, any omission notes, and the summary footer. The result ends with a
/// trailing newline.
///
/// The summary always covers every input row, even when hold rows are hidden
/// or `max_rows` trims the printed rows; the notes state exactly what was
/// left out so the printed table never silently disagrees with the summary.
pub fn format_replay_table(rows: &[ReplayRow], config: &ReplayTableConfig) -> String {
    let config = config.normalized();
    let summary = summarize(rows);

    let mut out = String::new();
    out.push_str(&format!(
        "{} {} replay - MA crossover (fast {} / slow {})\n",
        config.symbol, config.timeframe, config.fast_period, config.slow_period
    ));
    out.push_str("Replay only: signals are shown for review; no orders are placed.\n");

    let visible: Vec<&ReplayRow> = rows
        .iter()
        .filter(|row| config.show_hold || row.signal != SignalKind::Hold)
        .collect();
    let hidden_hold = rows.len().saturating_sub(visible.len());

    let shown: &[&ReplayRow] = match config.max_rows {
        Some(limit) if visible.len() > limit => &visible[visible.len() - limit..],
        _ => &visible,
    };
    let omitted = visible.len().saturating_sub(shown.len());

    let formatted: Vec<FormattedReplayRow> =
        shown.iter().map(|row| format_row(row, &config)).collect();

    let headers = table_headers();
    let mut widths: Vec<usize> = headers.iter().map(|header| header.len()).collect();
    for row in &formatted {
        for (width, cell) in widths.iter_mut().zip(row.cells().iter()) {
            *width = (*width).max(cell.len());
        }
    }
    let align = column_right_align();

    out.push_str(&render_table_line(&headers, &widths, &align));
    out.push('\n');
    out.push_str(&render_separator(&widths));
    out.push('\n');

    if formatted.is_empty() {
        if rows.is_empty() {
            out.push_str("(no candles to replay)\n");
        } else {
            out.push_str("(no rows to show)\n");
        }
    } else {
        for row in &formatted {
            out.push_str(&render_table_line(&row.cells(), &widths, &align));
            out.push('\n');
        }
    }

    if omitted > 0 {
        out.push_str(&format!(
            "(showing last {} of {} visible rows; {omitted} earlier rows omitted)\n",
            shown.len(),
            visible.len()
        ));
    }
    if hidden_hold > 0 {
        out.push_str(&format!("({hidden_hold} hold rows hidden)\n"));
    }

    out.push_str(&format_summary(&summary, config.price_decimals));
    out.push('\n');
    out
}

/// Convenience wrapper using the default BTCUSDT 15m configuration.
pub fn format_replay_table_default(rows: &[ReplayRow]) -> String {
    format_replay_table(rows, &ReplayTableConfig::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<ReplayRow> {
        vec![
            ReplayRow::warmup(0, 1_704_067_200_000, 42_000.0),
            ReplayRow::new(
                1,
                1_704_068_100_000,
                42_150.5,
                Some(42_100.0),
                Some(42_050.0),
                SignalKind::Buy,
            ),
            ReplayRow::new(
                2,
                1_704_069_000_000,
                42_090.25,
                Some(42_080.0),
                Some(42_095.0),
                SignalKind::Sell,
            ),
        ]
    }

    #[test]
    fn default_config_matches_owner_gate() {
        let config = ReplayTableConfig::default();
        assert_eq!(config.symbol, "BTCUSDT");
        assert_eq!(config.timeframe, "15m");
        assert_eq!(config.fast_period, 9);
        assert_eq!(config.slow_period, 21);
        assert!(config.validate().is_empty());
    }

    #[test]
    fn table_has_header_rows_and_summary() {
        let text = format_replay_table_default(&sample_rows());
        assert!(text.starts_with("BTCUSDT 15m replay - MA crossover (fast 9 / slow 21)\n"));
        assert!(text.contains("no orders are placed"));
        assert!(text.contains("Time (UTC)"));
        assert!(text.contains("2024-01-01 00:00:00"));
        assert!(text.contains("2024-01-01 00:15:00"));
        assert!(text.contains("BUY"));
        assert!(text.contains("SELL"));
        assert!(text.contains("HOLD"));
        assert!(text.contains("+50.00"));
        assert!(text.contains("-15.00"));
        assert!(text.contains("Summary: 3 rows | buy 1 | sell 1 | hold 1"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn header_and_separator_lines_have_equal_width() {
        let text = format_replay_table_default(&sample_rows());
        let lines: Vec<&str> = text.lines().collect();
        let header = lines[2];
        let separator = lines[3];
        assert_eq!(header.len(), separator.len());
        assert!(separator.chars().all(|ch| ch == '-' || ch == '+'));
        for row_line in &lines[4..7] {
            // Trailing padding on the last column is trimmed, so a data
            // line may be shorter than the header but never longer.
            assert!(row_line.len() <= header.len());
            assert!(row_line.contains('|'));
        }
    }

    #[test]
    fn empty_input_is_explicit_not_blank() {
        let text = format_replay_table_default(&[]);
        assert!(text.contains("(no candles to replay)"));
        assert!(text.contains("Summary: 0 rows | buy 0 | sell 0 | hold 0"));
    }

    #[test]
    fn hold_rows_can_be_hidden_but_still_counted() {
        let config = ReplayTableConfig::default().without_hold();
        let text = format_replay_table(&sample_rows(), &config);
        assert!(!text.contains("HOLD"));
        assert!(text.contains("(1 hold rows hidden)"));
        assert!(text.contains("Summary: 3 rows | buy 1 | sell 1 | hold 1"));
    }

    #[test]
    fn max_rows_keeps_most_recent_and_reports_omission() {
        let config = ReplayTableConfig::default().with_max_rows(2);
        let text = format_replay_table(&sample_rows(), &config);
        assert!(!text.contains("2024-01-01 00:00:00"));
        assert!(text.contains("2024-01-01 00:30:00"));
        assert!(text.contains("(showing last 2 of 3 visible rows; 1 earlier rows omitted)"));
    }

    #[test]
    fn max_rows_zero_shows_no_data_rows() {
        let config = ReplayTableConfig::default().with_max_rows(0);
        let text = format_replay_table(&sample_rows(), &config);
        assert!(text.contains("(no rows to show)"));
        assert!(text.contains("3 earlier rows omitted"));
        assert!(!config.validate().is_empty());
    }

    #[test]
    fn timestamps_format_in_utc_including_pre_epoch() {
        assert_eq!(format_timestamp_ms(0), "1970-01-01 00:00:00");
        assert_eq!(format_timestamp_ms(-1_000), "1969-12-31 23:59:00");
        assert_eq!(
            format_timestamp_ms(1_704_067_200_000),
            "2024-01-01 00:00:00"
        );
        assert_eq!(
            format_timestamp_ms(1_704_153_599_000),
            "2024-01-01 23:59:59"
        );
    }

    #[test]
    fn non_finite_and_missing_values_render_as_na() {
        assert_eq!(format_price(f64::NAN, 2), "n/a");
        assert_eq!(format_price(f64::INFINITY, 2), "n/a");
        assert_eq!(format_optional_price(None, 2), "n/a");
        assert_eq!(format_price(-0.0, 2), "0.00");
        assert_eq!(format_signed_price(0.0, 2), "+0.00");
        assert_eq!(format_price(1.5, 99), "1.50000000");

        let rows = vec![ReplayRow::new(
            0,
            0,
            f64::NAN,
            Some(f64::INFINITY),
            Some(1.0),
            SignalKind::Hold,
        )];
        let text = format_replay_table_default(&rows);
        assert!(text.contains("n/a"));
        assert!(rows[0].spread().is_none());
    }

    #[test]
    fn summary_counts_and_change_use_epsilon() {
        let rows = vec![
            ReplayRow::warmup(0, 0, 100.0),
            ReplayRow::new(1, 900_000, 110.0, None, None, SignalKind::Buy),
        ];
        let summary = summarize(&rows);
        assert_eq!(summary.total, 2);
        assert_eq!(summary.signal_count(), 1);
        assert!(summary.has_signals());
        let change = summary.change_pct.expect("change present");
        assert!((change - 10.0).abs() < 1e-9);
        assert_eq!(
            format_summary(&summary, 2),
            "Summary: 2 rows | buy 1 | sell 0 | hold 1 | close 100.00 -> 110.00 (+10.00%)"
        );
    }

    #[test]
    fn labels_are_sanitised_against_newlines() {
        assert_eq!(sanitize_label("BTC\nUSDT", "UNKNOWN", 24), "BTCUSDT");
        assert_eq!(sanitize_label("  a   b  ", "UNKNOWN", 24), "a b");
        assert_eq!(sanitize_label("", "UNKNOWN", 24), "UNKNOWN");
        assert_eq!(sanitize_label("abcdefghij", "UNKNOWN", 4), "abcd");

        let config = ReplayTableConfig::new("BTC\nUSDT", "15m");
        let text = format_replay_table(&sample_rows(), &config);
        assert!(text.starts_with("BTCUSDT 15m replay"));
    }

    #[test]
    fn validate_flags_bad_periods_and_decimals() {
        let config = ReplayTableConfig {
            fast_period: 21,
            slow_period: 9,
            price_decimals: 42,
            ..ReplayTableConfig::default()
        };
        let problems = config.validate();
        assert_eq!(problems.len(), 2);
        let normalized = config.normalized();
        assert_eq!(normalized.price_decimals, MAX_PRICE_DECIMALS);
    }
}
