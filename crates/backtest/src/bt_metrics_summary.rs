//! Backtest summary record and deterministic `key=value` formatting.
//!
//! A summary describes what one historical replay measured. It is a report
//! of past simulated activity only: it makes no claim about future results,
//! profitability, or accuracy, and every formatted summary carries a note
//! saying so. This module is pure logic with no network or file I/O.

use std::fmt;

/// Note appended to formatted summaries, stating the limits of a backtest.
pub const NO_PROFIT_CLAIM_NOTE: &str = "historical_backtest_only_no_profit_or_accuracy_guarantee";

/// Maximum number of fractional digits used when formatting floats.
pub const MAX_FLOAT_PRECISION: usize = 12;

/// Default number of fractional digits used when formatting floats.
pub const DEFAULT_FLOAT_PRECISION: usize = 6;

/// Measured outcome of one backtest replay.
///
/// Percentages are expressed in percent units: `12.5` means 12.5%, not a
/// fraction of `0.125`. Optional metrics are `None` when the replay did not
/// produce enough data to define them (for example a Sharpe ratio with no
/// return variance), rather than being reported as a misleading zero.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BacktestSummary {
    /// Instrument symbol the replay ran on, for example `BTCUSDT`.
    pub symbol: String,
    /// Bar timeframe label, for example `15m`.
    pub timeframe: String,
    /// Strategy label, for example `ma_crossover_9_21`.
    pub strategy: String,
    /// Where the bars came from, for example a synthetic fixture label.
    pub data_source: String,
    /// Number of bars fed through the replay.
    pub bars_processed: u64,
    /// Number of completed trades.
    pub trades: u64,
    /// Completed trades that ended above their entry cost.
    pub wins: u64,
    /// Completed trades that ended below their entry cost.
    pub losses: u64,
    /// Completed trades that ended exactly flat after costs.
    pub breakeven: u64,
    /// Equity at the start of the replay, in quote currency units.
    pub starting_equity: f64,
    /// Equity at the end of the replay, in quote currency units.
    pub ending_equity: f64,
    /// Measured total return over the replay, in percent.
    pub total_return_pct: f64,
    /// Largest peak-to-trough equity decline, in percent (0 to 100).
    pub max_drawdown_pct: f64,
    /// Share of completed trades that were wins, in percent (0 to 100).
    pub win_rate_pct: Option<f64>,
    /// Gross winning amount divided by gross losing amount, when defined.
    pub profit_factor: Option<f64>,
    /// Annualised Sharpe ratio of bar returns, when defined.
    pub sharpe_ratio: Option<f64>,
    /// Total fees charged by the replay, in quote currency units.
    pub fees_paid: f64,
    /// Total slippage cost modelled by the replay, in quote currency units.
    pub slippage_cost: f64,
    /// Share of bars with an open position, in percent (0 to 100).
    pub exposure_pct: f64,
}

impl BacktestSummary {
    /// Creates an empty summary labelled with the given identity fields.
    ///
    /// All measured values start at zero and optional metrics at `None`;
    /// fill them in directly or with the `with_*` builder methods.
    pub fn new(symbol: &str, timeframe: &str, strategy: &str) -> Self {
        Self {
            symbol: sanitize_value(symbol),
            timeframe: sanitize_value(timeframe),
            strategy: sanitize_value(strategy),
            ..Self::default()
        }
    }

    /// Sets the data source label, for example a synthetic fixture label.
    pub fn with_data_source(mut self, data_source: &str) -> Self {
        self.data_source = sanitize_value(data_source);
        self
    }

    /// Sets the bar and trade counters.
    pub fn with_counts(
        mut self,
        bars_processed: u64,
        trades: u64,
        wins: u64,
        losses: u64,
        breakeven: u64,
    ) -> Self {
        self.bars_processed = bars_processed;
        self.trades = trades;
        self.wins = wins;
        self.losses = losses;
        self.breakeven = breakeven;
        self
    }

    /// Sets starting and ending equity and derives the total return.
    pub fn with_equity(mut self, starting_equity: f64, ending_equity: f64) -> Self {
        self.starting_equity = finite_or_zero(starting_equity);
        self.ending_equity = finite_or_zero(ending_equity);
        self.total_return_pct = self.computed_return_pct().unwrap_or(0.0);
        self
    }

    /// Sets the cost totals charged during the replay.
    pub fn with_costs(mut self, fees_paid: f64, slippage_cost: f64) -> Self {
        self.fees_paid = finite_or_zero(fees_paid);
        self.slippage_cost = finite_or_zero(slippage_cost);
        self
    }

    /// Net equity change over the replay: ending minus starting equity.
    ///
    /// This is a measured historical difference, not a forecast. Returns
    /// zero if either equity value is not finite.
    pub fn net_change(&self) -> f64 {
        if self.starting_equity.is_finite() && self.ending_equity.is_finite() {
            finite_or_zero(self.ending_equity - self.starting_equity)
        } else {
            0.0
        }
    }

    /// Total return in percent derived from the equity values.
    ///
    /// Returns `None` when starting equity is zero or not finite, because a
    /// percentage change from a zero base is undefined.
    pub fn computed_return_pct(&self) -> Option<f64> {
        if !self.starting_equity.is_finite() || self.starting_equity == 0.0 {
            return None;
        }
        let pct = self.net_change() / self.starting_equity * 100.0;
        if pct.is_finite() {
            Some(pct)
        } else {
            None
        }
    }

    /// Win rate in percent derived from the trade counters.
    ///
    /// Returns `None` when no trades completed.
    pub fn computed_win_rate_pct(&self) -> Option<f64> {
        if self.trades == 0 {
            return None;
        }
        Some(self.wins as f64 / self.trades as f64 * 100.0)
    }

    /// Average net equity change per completed trade.
    ///
    /// Returns `None` when no trades completed.
    pub fn average_trade_net(&self) -> Option<f64> {
        if self.trades == 0 {
            return None;
        }
        let avg = self.net_change() / self.trades as f64;
        if avg.is_finite() {
            Some(avg)
        } else {
            None
        }
    }

    /// Total modelled costs: fees plus slippage.
    pub fn total_costs(&self) -> f64 {
        finite_or_zero(finite_or_zero(self.fees_paid) + finite_or_zero(self.slippage_cost))
    }

    /// Checks the summary for internal inconsistencies.
    ///
    /// An empty result means the record is self-consistent; it says nothing
    /// about whether the underlying strategy is any good.
    pub fn validate(&self) -> Vec<SummaryIssue> {
        let mut issues = Vec::new();
        if self.symbol.trim().is_empty() {
            issues.push(SummaryIssue::EmptySymbol);
        }
        if self.timeframe.trim().is_empty() {
            issues.push(SummaryIssue::EmptyTimeframe);
        }
        if self.strategy.trim().is_empty() {
            issues.push(SummaryIssue::EmptyStrategy);
        }
        let classified = self
            .wins
            .saturating_add(self.losses)
            .saturating_add(self.breakeven);
        if classified != self.trades {
            issues.push(SummaryIssue::TradeCountMismatch {
                trades: self.trades,
                classified,
            });
        }
        if !self.starting_equity.is_finite() || !self.ending_equity.is_finite() {
            issues.push(SummaryIssue::NonFiniteEquity);
        }
        if self.starting_equity.is_finite() && self.starting_equity < 0.0 {
            issues.push(SummaryIssue::NegativeStartingEquity);
        }
        if !self.total_return_pct.is_finite() {
            issues.push(SummaryIssue::NonFiniteReturn);
        }
        if !percent_in_range(self.max_drawdown_pct) {
            issues.push(SummaryIssue::DrawdownOutOfRange);
        }
        if !percent_in_range(self.exposure_pct) {
            issues.push(SummaryIssue::ExposureOutOfRange);
        }
        if let Some(win_rate) = self.win_rate_pct {
            if !percent_in_range(win_rate) {
                issues.push(SummaryIssue::WinRateOutOfRange);
            }
        }
        if let Some(factor) = self.profit_factor {
            if !factor.is_finite() || factor < 0.0 {
                issues.push(SummaryIssue::InvalidProfitFactor);
            }
        }
        if let Some(sharpe) = self.sharpe_ratio {
            if !sharpe.is_finite() {
                issues.push(SummaryIssue::NonFiniteSharpe);
            }
        }
        if !self.fees_paid.is_finite() || !self.slippage_cost.is_finite() {
            issues.push(SummaryIssue::NonFiniteCosts);
        }
        issues
    }

    /// Returns `true` when [`BacktestSummary::validate`] finds no issues.
    pub fn is_consistent(&self) -> bool {
        self.validate().is_empty()
    }

    /// Returns a copy with non-finite numbers replaced by zero, percentages
    /// clamped to 0..=100, and label fields stripped of `=` and newlines so
    /// the result is always safe to format as `key=value` lines.
    pub fn sanitized(&self) -> Self {
        Self {
            symbol: sanitize_value(&self.symbol),
            timeframe: sanitize_value(&self.timeframe),
            strategy: sanitize_value(&self.strategy),
            data_source: sanitize_value(&self.data_source),
            bars_processed: self.bars_processed,
            trades: self.trades,
            wins: self.wins,
            losses: self.losses,
            breakeven: self.breakeven,
            starting_equity: finite_or_zero(self.starting_equity),
            ending_equity: finite_or_zero(self.ending_equity),
            total_return_pct: finite_or_zero(self.total_return_pct),
            max_drawdown_pct: clamp_percent(self.max_drawdown_pct),
            win_rate_pct: self.win_rate_pct.map(clamp_percent),
            profit_factor: self
                .profit_factor
                .filter(|factor| factor.is_finite() && *factor >= 0.0),
            sharpe_ratio: self.sharpe_ratio.filter(|sharpe| sharpe.is_finite()),
            fees_paid: finite_or_zero(self.fees_paid),
            slippage_cost: finite_or_zero(self.slippage_cost),
            exposure_pct: clamp_percent(self.exposure_pct),
        }
    }

    /// Formats the summary as ordered `key=value` lines.
    ///
    /// The order is fixed so output is diff-friendly. Optional metrics that
    /// are `None` are written as `none`. The final line is always the
    /// no-profit-claim note unless the format disables it.
    pub fn to_key_value_lines(&self, format: &SummaryFormat) -> Vec<String> {
        let clean = self.sanitized();
        let precision = format.effective_precision();
        let mut lines = vec![
            format!("symbol={}", clean.symbol),
            format!("timeframe={}", clean.timeframe),
            format!("strategy={}", clean.strategy),
            format!("data_source={}", clean.data_source),
            format!("bars_processed={}", clean.bars_processed),
            format!("trades={}", clean.trades),
            format!("wins={}", clean.wins),
            format!("losses={}", clean.losses),
            format!("breakeven={}", clean.breakeven),
            format!(
                "starting_equity={}",
                format_float(clean.starting_equity, precision)
            ),
            format!(
                "ending_equity={}",
                format_float(clean.ending_equity, precision)
            ),
            format!("net_change={}", format_float(clean.net_change(), precision)),
            format!(
                "total_return_pct={}",
                format_float(clean.total_return_pct, precision)
            ),
            format!(
                "max_drawdown_pct={}",
                format_float(clean.max_drawdown_pct, precision)
            ),
            format!(
                "win_rate_pct={}",
                format_optional(clean.win_rate_pct, precision)
            ),
            format!(
                "profit_factor={}",
                format_optional(clean.profit_factor, precision)
            ),
            format!(
                "sharpe_ratio={}",
                format_optional(clean.sharpe_ratio, precision)
            ),
            format!("fees_paid={}", format_float(clean.fees_paid, precision)),
            format!(
                "slippage_cost={}",
                format_float(clean.slippage_cost, precision)
            ),
            format!(
                "total_costs={}",
                format_float(clean.total_costs(), precision)
            ),
            format!(
                "exposure_pct={}",
                format_float(clean.exposure_pct, precision)
            ),
        ];
        if format.include_note {
            lines.push(format!("note={NO_PROFIT_CLAIM_NOTE}"));
        }
        lines
    }

    /// Formats the summary as one `key=value` block, lines joined by `\n`
    /// with a trailing newline.
    pub fn to_key_value_string(&self, format: &SummaryFormat) -> String {
        let mut out = self.to_key_value_lines(format).join("\n");
        out.push('\n');
        out
    }

    /// Parses a `key=value` block produced by
    /// [`BacktestSummary::to_key_value_string`].
    ///
    /// Blank lines and `#` comment lines are skipped, unknown keys are
    /// ignored for forward compatibility, and derived keys (`net_change`,
    /// `total_costs`, `note`) are accepted but recomputed rather than
    /// stored. Malformed input returns an error; this never panics.
    pub fn parse_key_value(input: &str) -> Result<Self, SummaryParseError> {
        if input.trim().is_empty() {
            return Err(SummaryParseError::EmptyInput);
        }
        let mut summary = Self::default();
        for (index, raw_line) in input.lines().enumerate() {
            let line_number = index.saturating_add(1);
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(SummaryParseError::MissingEquals { line: line_number });
            };
            let key = key.trim();
            let value = value.trim();
            match key {
                "symbol" => summary.symbol = sanitize_value(value),
                "timeframe" => summary.timeframe = sanitize_value(value),
                "strategy" => summary.strategy = sanitize_value(value),
                "data_source" => summary.data_source = sanitize_value(value),
                "bars_processed" => summary.bars_processed = parse_u64(line_number, key, value)?,
                "trades" => summary.trades = parse_u64(line_number, key, value)?,
                "wins" => summary.wins = parse_u64(line_number, key, value)?,
                "losses" => summary.losses = parse_u64(line_number, key, value)?,
                "breakeven" => summary.breakeven = parse_u64(line_number, key, value)?,
                "starting_equity" => summary.starting_equity = parse_f64(line_number, key, value)?,
                "ending_equity" => summary.ending_equity = parse_f64(line_number, key, value)?,
                "total_return_pct" => {
                    summary.total_return_pct = parse_f64(line_number, key, value)?;
                }
                "max_drawdown_pct" => {
                    summary.max_drawdown_pct = parse_f64(line_number, key, value)?;
                }
                "win_rate_pct" => {
                    summary.win_rate_pct = parse_optional_f64(line_number, key, value)?;
                }
                "profit_factor" => {
                    summary.profit_factor = parse_optional_f64(line_number, key, value)?;
                }
                "sharpe_ratio" => {
                    summary.sharpe_ratio = parse_optional_f64(line_number, key, value)?;
                }
                "fees_paid" => summary.fees_paid = parse_f64(line_number, key, value)?,
                "slippage_cost" => summary.slippage_cost = parse_f64(line_number, key, value)?,
                "exposure_pct" => summary.exposure_pct = parse_f64(line_number, key, value)?,
                _ => {}
            }
        }
        Ok(summary.sanitized())
    }
}

/// Formatting options for `key=value` summary output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryFormat {
    /// Fractional digits for float values; clamped to
    /// [`MAX_FLOAT_PRECISION`] when formatting.
    pub float_precision: usize,
    /// Whether to append the no-profit-claim note line.
    pub include_note: bool,
}

impl Default for SummaryFormat {
    fn default() -> Self {
        Self {
            float_precision: DEFAULT_FLOAT_PRECISION,
            include_note: true,
        }
    }
}

impl SummaryFormat {
    /// Creates a format with the given precision and the note enabled.
    pub fn new(float_precision: usize) -> Self {
        Self {
            float_precision,
            include_note: true,
        }
    }

    /// Returns the precision actually used, clamped to a sane range.
    pub fn effective_precision(&self) -> usize {
        self.float_precision.min(MAX_FLOAT_PRECISION)
    }
}

/// One internal inconsistency found by [`BacktestSummary::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SummaryIssue {
    /// The symbol label is empty.
    EmptySymbol,
    /// The timeframe label is empty.
    EmptyTimeframe,
    /// The strategy label is empty.
    EmptyStrategy,
    /// Wins plus losses plus breakeven does not equal the trade count.
    TradeCountMismatch {
        /// Recorded total trade count.
        trades: u64,
        /// Wins plus losses plus breakeven.
        classified: u64,
    },
    /// Starting or ending equity is NaN or infinite.
    NonFiniteEquity,
    /// Starting equity is below zero.
    NegativeStartingEquity,
    /// Total return is NaN or infinite.
    NonFiniteReturn,
    /// Max drawdown is outside 0..=100 percent or not finite.
    DrawdownOutOfRange,
    /// Exposure is outside 0..=100 percent or not finite.
    ExposureOutOfRange,
    /// Win rate is outside 0..=100 percent or not finite.
    WinRateOutOfRange,
    /// Profit factor is negative or not finite.
    InvalidProfitFactor,
    /// Sharpe ratio is NaN or infinite.
    NonFiniteSharpe,
    /// Fees or slippage cost is NaN or infinite.
    NonFiniteCosts,
}

/// Error returned when parsing a `key=value` summary block fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SummaryParseError {
    /// The input was empty or only whitespace.
    EmptyInput,
    /// A non-empty line had no `=` separator (1-based line number).
    MissingEquals {
        /// 1-based line number of the malformed line.
        line: usize,
    },
    /// A numeric value could not be parsed.
    InvalidNumber {
        /// 1-based line number of the malformed value.
        line: usize,
        /// Key whose value failed to parse.
        key: String,
        /// Raw value text that failed to parse.
        value: String,
    },
}

impl fmt::Display for SummaryParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "summary input is empty"),
            Self::MissingEquals { line } => write!(f, "line {line}: expected key=value"),
            Self::InvalidNumber { line, key, value } => {
                write!(f, "line {line}: invalid number for {key}: {value}")
            }
        }
    }
}

impl std::error::Error for SummaryParseError {}

/// Replaces characters that would break `key=value` lines (`=`, newlines,
/// carriage returns) with underscores and trims surrounding whitespace.
pub fn sanitize_value(value: &str) -> String {
    value
        .trim()
        .chars()
        .map(|ch| match ch {
            '=' | '\n' | '\r' => '_',
            other => other,
        })
        .collect()
}

/// Returns the value unchanged when finite, otherwise zero.
pub fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Clamps a percentage to 0..=100, mapping non-finite values to zero.
pub fn clamp_percent(value: f64) -> f64 {
    finite_or_zero(value).clamp(0.0, 100.0)
}

/// Returns `true` when the value is a finite percentage in 0..=100.
pub fn percent_in_range(value: f64) -> bool {
    value.is_finite() && (0.0..=100.0).contains(&value)
}

/// Formats a float with fixed precision, mapping non-finite values to zero
/// and normalising negative zero to positive zero.
pub fn format_float(value: f64, precision: usize) -> String {
    let precision = precision.min(MAX_FLOAT_PRECISION);
    // Adding zero normalises negative zero to positive zero.
    let clean = finite_or_zero(value) + 0.0;
    format!("{clean:.precision$}")
}

/// Formats an optional float, writing `none` when absent.
pub fn format_optional(value: Option<f64>, precision: usize) -> String {
    match value {
        Some(inner) => format_float(inner, precision),
        None => "none".to_string(),
    }
}

/// Parses an unsigned integer field, tagging failures with line and key.
pub fn parse_u64(line: usize, key: &str, value: &str) -> Result<u64, SummaryParseError> {
    value
        .parse::<u64>()
        .map_err(|_| SummaryParseError::InvalidNumber {
            line,
            key: key.to_string(),
            value: value.to_string(),
        })
}

/// Parses a float field, rejecting non-finite spellings such as `inf`.
pub fn parse_f64(line: usize, key: &str, value: &str) -> Result<f64, SummaryParseError> {
    let parsed = value
        .parse::<f64>()
        .map_err(|_| SummaryParseError::InvalidNumber {
            line,
            key: key.to_string(),
            value: value.to_string(),
        })?;
    if parsed.is_finite() {
        Ok(parsed)
    } else {
        Err(SummaryParseError::InvalidNumber {
            line,
            key: key.to_string(),
            value: value.to_string(),
        })
    }
}

/// Parses an optional float field where `none` means absent.
pub fn parse_optional_f64(
    line: usize,
    key: &str,
    value: &str,
) -> Result<Option<f64>, SummaryParseError> {
    if value.eq_ignore_ascii_case("none") {
        Ok(None)
    } else {
        parse_f64(line, key, value).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> BacktestSummary {
        let mut summary = BacktestSummary::new("BTCUSDT", "15m", "ma_crossover_9_21")
            .with_data_source("synthetic_testnet_shaped_fixture")
            .with_counts(960, 12, 5, 6, 1)
            .with_equity(10_000.0, 9_850.0)
            .with_costs(18.5, 7.25);
        summary.max_drawdown_pct = 4.2;
        summary.win_rate_pct = summary.computed_win_rate_pct();
        summary.profit_factor = Some(0.82);
        summary.sharpe_ratio = None;
        summary.exposure_pct = 37.5;
        summary
    }

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn formats_key_value_lines_with_note() {
        let text = sample().to_key_value_string(&SummaryFormat::default());
        assert!(text.contains("symbol=BTCUSDT\n"));
        assert!(text.contains("timeframe=15m\n"));
        assert!(text.contains("strategy=ma_crossover_9_21\n"));
        assert!(text.contains("data_source=synthetic_testnet_shaped_fixture\n"));
        assert!(text.contains("trades=12\n"));
        assert!(text.contains("net_change=-150.000000\n"));
        assert!(text.contains("sharpe_ratio=none\n"));
        assert!(text.contains("total_costs=25.750000\n"));
        assert!(text.contains(NO_PROFIT_CLAIM_NOTE));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn round_trips_through_key_value_text() {
        let original = sample();
        let text = original.to_key_value_string(&SummaryFormat::new(4));
        let parsed = BacktestSummary::parse_key_value(&text).expect("parse should succeed");
        assert_eq!(parsed.symbol, original.symbol);
        assert_eq!(parsed.timeframe, original.timeframe);
        assert_eq!(parsed.trades, original.trades);
        assert_eq!(parsed.wins, original.wins);
        assert!(close(parsed.starting_equity, original.starting_equity));
        assert!(close(parsed.ending_equity, original.ending_equity));
        assert!(close(parsed.fees_paid, original.fees_paid));
        assert_eq!(parsed.sharpe_ratio, None);
        let factor = parsed.profit_factor.expect("profit factor present");
        assert!((factor - 0.82).abs() < 1e-9);
    }

    #[test]
    fn derived_metrics_handle_zero_trades_and_zero_equity() {
        let empty = BacktestSummary::new("BTCUSDT", "15m", "ma_crossover_9_21");
        assert_eq!(empty.computed_win_rate_pct(), None);
        assert_eq!(empty.average_trade_net(), None);
        assert_eq!(empty.computed_return_pct(), None);
        assert!(close(empty.net_change(), 0.0));
        let summary = sample();
        assert!(close(summary.net_change(), -150.0));
        assert!(close(
            summary.computed_return_pct().expect("return defined"),
            -1.5
        ));
        let win_rate = summary.computed_win_rate_pct().expect("win rate defined");
        assert!((win_rate - (5.0 / 12.0 * 100.0)).abs() < 1e-9);
    }

    #[test]
    fn validate_flags_inconsistencies() {
        assert!(sample().is_consistent());
        let mut broken = sample();
        broken.wins = 99;
        broken.max_drawdown_pct = 140.0;
        broken.symbol = String::new();
        let issues = broken.validate();
        assert!(issues.contains(&SummaryIssue::EmptySymbol));
        assert!(issues.contains(&SummaryIssue::DrawdownOutOfRange));
        assert!(issues
            .iter()
            .any(|issue| matches!(issue, SummaryIssue::TradeCountMismatch { trades: 12, .. })));
    }

    #[test]
    fn sanitized_clamps_and_strips_separators() {
        let mut messy = sample();
        messy.symbol = "BTC=USDT\nX".to_string();
        messy.exposure_pct = 250.0;
        messy.max_drawdown_pct = f64::NAN;
        messy.sharpe_ratio = Some(f64::INFINITY);
        let clean = messy.sanitized();
        assert_eq!(clean.symbol, "BTC_USDT_X");
        assert!(close(clean.exposure_pct, 100.0));
        assert!(close(clean.max_drawdown_pct, 0.0));
        assert_eq!(clean.sharpe_ratio, None);
        let text = clean.to_key_value_string(&SummaryFormat::default());
        assert!(!text.contains("NaN"));
        assert!(!text.contains("inf"));
    }

    #[test]
    fn parse_rejects_malformed_input_without_panicking() {
        assert_eq!(
            BacktestSummary::parse_key_value("  \n"),
            Err(SummaryParseError::EmptyInput)
        );
        assert_eq!(
            BacktestSummary::parse_key_value("symbol BTCUSDT"),
            Err(SummaryParseError::MissingEquals { line: 1 })
        );
        let bad_number = BacktestSummary::parse_key_value("trades=many");
        assert!(matches!(
            bad_number,
            Err(SummaryParseError::InvalidNumber { line: 1, .. })
        ));
        let non_finite = BacktestSummary::parse_key_value("starting_equity=inf");
        assert!(matches!(
            non_finite,
            Err(SummaryParseError::InvalidNumber { .. })
        ));
    }

    #[test]
    fn parse_ignores_comments_and_unknown_keys() {
        let parsed = BacktestSummary::parse_key_value(
            "# fixture run\nsymbol=BTCUSDT\nfuture_metric=42\ntrades=3\n",
        )
        .expect("parse should succeed");
        assert_eq!(parsed.symbol, "BTCUSDT");
        assert_eq!(parsed.trades, 3);
    }

    #[test]
    fn format_precision_is_clamped() {
        let format = SummaryFormat::new(999);
        assert_eq!(format.effective_precision(), MAX_FLOAT_PRECISION);
        assert_eq!(format_float(1.5, 2), "1.50");
        assert_eq!(format_float(-0.0, 2), "0.00");
        assert_eq!(format_float(f64::NAN, 2), "0.00");
        assert_eq!(format_optional(None, 2), "none");
    }
}
