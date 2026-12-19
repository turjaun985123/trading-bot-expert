//! Fixture backtest report text builder with source label and honesty notes.
//!
//! Pure logic only: no network, file I/O, API keys, or order placement.
//! The default context is BTCUSDT on a 15m timeframe with a moving-average
//! crossover (fast 9 / slow 21), evaluated against a synthetic fixture whose
//! shape mirrors Binance Spot testnet klines. Because a live fetch from the
//! build environment returned HTTP 451, CI must not depend on live network
//! access, and every report built from that fixture is labelled synthetic.
//! Reports never claim profit, accuracy, or future performance.

/// Where the candles behind a backtest came from.
///
/// The label is printed verbatim in every report so a synthetic fixture can
/// never be mistaken for recorded market data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SourceLabel {
    /// Synthetic candles shaped like testnet klines; not market data.
    #[default]
    SyntheticTestnetShapedFixture,
    /// Candles recorded earlier from Binance Spot testnet.
    RecordedTestnet,
    /// Origin not verified; treat every number with extra caution.
    UnknownUnverified,
}

impl SourceLabel {
    /// Short label printed in the report header.
    pub fn label(&self) -> &'static str {
        match self {
            Self::SyntheticTestnetShapedFixture => {
                "SYNTHETIC FIXTURE (testnet-shaped, not market data)"
            }
            Self::RecordedTestnet => "RECORDED TESTNET DATA (not live market data)",
            Self::UnknownUnverified => "UNKNOWN / UNVERIFIED SOURCE",
        }
    }

    /// Whether the source is synthetic rather than recorded data.
    pub fn is_synthetic(&self) -> bool {
        matches!(self, Self::SyntheticTestnetShapedFixture)
    }

    /// Whether the source origin has been verified at all.
    pub fn is_verified(&self) -> bool {
        !matches!(self, Self::UnknownUnverified)
    }

    /// One-line honesty note specific to this source.
    pub fn honesty_note(&self) -> &'static str {
        match self {
            Self::SyntheticTestnetShapedFixture => {
                "Synthetic candles shaped like testnet klines; not real market data."
            }
            Self::RecordedTestnet => "Testnet prices and liquidity differ from the live market.",
            Self::UnknownUnverified => {
                "Candle origin is unverified; confirm it before relying on numbers."
            }
        }
    }
}

/// Inputs for one fixture backtest report.
///
/// All fields are plain values so callers in any crate can build this
/// without depending on shared project types. Malformed values (non-finite
/// floats, empty labels, inconsistent counts) are sanitised or flagged as
/// warnings by the builder instead of causing a panic.
#[derive(Debug, Clone, PartialEq)]
pub struct FixtureReportInput {
    /// Trading symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Candle timeframe label, for example `15m`.
    pub timeframe: String,
    /// Fast moving-average period.
    pub fast_period: u64,
    /// Slow moving-average period.
    pub slow_period: u64,
    /// Name or identifier of the fixture that supplied the candles.
    pub fixture_name: String,
    /// Declared origin of the candles.
    pub source: SourceLabel,
    /// Number of candles replayed.
    pub candle_count: u64,
    /// Number of completed trades.
    pub trade_count: u64,
    /// Number of winning trades.
    pub win_count: u64,
    /// Number of losing trades.
    pub loss_count: u64,
    /// Equity at the start of the replay, in quote currency.
    pub starting_equity: f64,
    /// Equity at the end of the replay, in quote currency.
    pub ending_equity: f64,
    /// Total fees charged during the replay, in quote currency.
    pub total_fees: f64,
    /// Total estimated slippage cost, in quote currency.
    pub total_slippage_cost: f64,
    /// Largest peak-to-trough drawdown, as a percentage (for example 4.5).
    pub max_drawdown_pct: f64,
}

impl Default for FixtureReportInput {
    fn default() -> Self {
        Self {
            symbol: "BTCUSDT".to_string(),
            timeframe: "15m".to_string(),
            fast_period: 9,
            slow_period: 21,
            fixture_name: "synthetic-btcusdt-15m".to_string(),
            source: SourceLabel::SyntheticTestnetShapedFixture,
            candle_count: 0,
            trade_count: 0,
            win_count: 0,
            loss_count: 0,
            starting_equity: 10_000.0,
            ending_equity: 10_000.0,
            total_fees: 0.0,
            total_slippage_cost: 0.0,
            max_drawdown_pct: 0.0,
        }
    }
}

impl FixtureReportInput {
    /// Creates an input with the Step 3 defaults (BTCUSDT, 15m, MA 9/21).
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a copy with the source label replaced.
    pub fn with_source(mut self, source: SourceLabel) -> Self {
        self.source = source;
        self
    }

    /// Returns a copy with trade counts replaced.
    pub fn with_trades(mut self, trade_count: u64, win_count: u64, loss_count: u64) -> Self {
        self.trade_count = trade_count;
        self.win_count = win_count;
        self.loss_count = loss_count;
        self
    }

    /// Returns a copy with equity and cost figures replaced.
    pub fn with_equity(
        mut self,
        starting_equity: f64,
        ending_equity: f64,
        total_fees: f64,
        total_slippage_cost: f64,
    ) -> Self {
        self.starting_equity = starting_equity;
        self.ending_equity = ending_equity;
        self.total_fees = total_fees;
        self.total_slippage_cost = total_slippage_cost;
        self
    }
}

/// Derived figures shown in a report, computed with safe arithmetic.
#[derive(Debug, Clone, PartialEq)]
pub struct FixtureReportSummary {
    /// Ending minus starting equity, after sanitising non-finite values.
    pub net_change: f64,
    /// Net change as a percentage of starting equity, if that is positive.
    pub net_change_pct: Option<f64>,
    /// Wins as a percentage of completed trades, if any trade completed.
    pub win_rate_pct: Option<f64>,
    /// Fees plus slippage cost, each clamped to be non-negative.
    pub total_costs: f64,
    /// Wins plus losses, using saturating addition.
    pub decided_trades: u64,
}

impl FixtureReportSummary {
    /// Computes the summary for `input` without panicking on bad values.
    pub fn from_input(input: &FixtureReportInput) -> Self {
        let start = clean_finite(input.starting_equity);
        let end = clean_finite(input.ending_equity);
        let net_change = clean_finite(end - start);
        let net_change_pct = if start > 0.0 {
            Some(clean_finite(net_change / start * 100.0))
        } else {
            None
        };
        let win_rate_pct = if input.trade_count > 0 {
            let wins = input.win_count.min(input.trade_count) as f64;
            Some(clean_finite(wins / input.trade_count as f64 * 100.0))
        } else {
            None
        };
        let fees = clean_non_negative(input.total_fees);
        let slippage = clean_non_negative(input.total_slippage_cost);
        let total_costs = clean_finite(fees + slippage);
        Self {
            net_change,
            net_change_pct,
            win_rate_pct,
            total_costs,
            decided_trades: input.win_count.saturating_add(input.loss_count),
        }
    }
}

/// Returns `value` unchanged when finite, otherwise `0.0`.
pub fn clean_finite(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Returns `value` clamped to a finite, non-negative number.
pub fn clean_non_negative(value: f64) -> f64 {
    clean_finite(value).max(0.0)
}

/// Sanitises a free-text label for single-line report output.
///
/// Control characters (including newlines) become spaces, surrounding
/// whitespace is trimmed, and an empty result falls back to `fallback`.
/// This keeps a hostile or accidental label from forging extra report lines.
pub fn sanitize_label(text: &str, fallback: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Formats a money amount with two decimals, sanitising non-finite input.
pub fn format_money(value: f64) -> String {
    format!("{:.2}", clean_finite(value))
}

/// Formats a signed money amount, always showing `+` or `-`.
pub fn format_signed_money(value: f64) -> String {
    format!("{:+.2}", clean_finite(value))
}

/// Formats an optional percentage, or `n/a` when it is not defined.
pub fn format_optional_pct(value: Option<f64>) -> String {
    match value {
        Some(pct) => format!("{:+.2}%", clean_finite(pct)),
        None => "n/a".to_string(),
    }
}

/// The `Source:` line printed near the top of every report.
pub fn source_label_line(source: SourceLabel) -> String {
    format!("Source: {}", source.label())
}

/// Honesty notes that must accompany a report from `source`.
///
/// The source-specific note comes first, followed by the standing notes
/// that apply to every fixture backtest in this project.
pub fn honesty_notes(source: SourceLabel) -> Vec<&'static str> {
    let mut notes = vec![source.honesty_note()];
    if source.is_synthetic() {
        notes.push("Live fetch returned HTTP 451; CI uses this fixture offline.");
    }
    notes.push("Binance Spot testnet only: no live trading and no orders were placed.");
    notes.push("Fees and slippage are modelled estimates, not guaranteed fills.");
    notes.push("Past fixture results do not predict future performance.");
    notes.push("This report makes no profit or accuracy claim.");
    notes
}

/// Warnings about inconsistent or malformed input, in a stable order.
///
/// An empty vector means the input was internally consistent. Warnings are
/// printed inside the report rather than rejecting it, so a flawed run is
/// visible instead of silently hidden.
pub fn validation_warnings(input: &FixtureReportInput) -> Vec<String> {
    let mut warnings = Vec::new();
    if input.fast_period == 0 || input.slow_period == 0 {
        warnings.push("MA periods must be at least 1.".to_string());
    } else if input.fast_period >= input.slow_period {
        let fast = input.fast_period;
        let slow = input.slow_period;
        warnings.push(format!(
            "Fast MA period {fast} is not below slow MA {slow}."
        ));
    }
    if input.candle_count == 0 {
        warnings.push("No candles were replayed.".to_string());
    }
    let decided = input.win_count.saturating_add(input.loss_count);
    if decided != input.trade_count {
        let trades = input.trade_count;
        warnings.push(format!(
            "Wins plus losses ({decided}) != trade count ({trades})."
        ));
    }
    let floats = [
        ("starting_equity", input.starting_equity),
        ("ending_equity", input.ending_equity),
        ("total_fees", input.total_fees),
        ("total_slippage_cost", input.total_slippage_cost),
        ("max_drawdown_pct", input.max_drawdown_pct),
    ];
    for (name, value) in floats {
        if !value.is_finite() {
            warnings.push(format!("{name} was not finite and was treated as 0."));
        }
    }
    if clean_finite(input.starting_equity) <= 0.0 {
        warnings.push("Starting equity is not positive; percentage change is n/a.".to_string());
    }
    if clean_finite(input.total_fees) < 0.0 || clean_finite(input.total_slippage_cost) < 0.0 {
        warnings.push("Negative fees or slippage were clamped to 0 in totals.".to_string());
    }
    if !input.source.is_verified() {
        warnings.push("Source is unverified; confirm candle origin before use.".to_string());
    }
    warnings
}

/// Builds the report as individual lines, without trailing newlines.
pub fn build_fixture_report_lines(input: &FixtureReportInput) -> Vec<String> {
    let summary = FixtureReportSummary::from_input(input);
    let symbol = sanitize_label(&input.symbol, "UNKNOWN");
    let timeframe = sanitize_label(&input.timeframe, "unknown");
    let fixture = sanitize_label(&input.fixture_name, "unnamed-fixture");
    let mut lines = Vec::new();
    lines.push("Fixture Backtest Report".to_string());
    lines.push("=======================".to_string());
    lines.push(source_label_line(input.source));
    lines.push(format!("Fixture: {fixture}"));
    lines.push(format!("Symbol: {symbol}"));
    lines.push(format!("Timeframe: {timeframe}"));
    let fast = input.fast_period;
    let slow = input.slow_period;
    lines.push(format!("Strategy: MA crossover (fast {fast}, slow {slow})"));
    lines.push(format!("Candles replayed: {}", input.candle_count));
    lines.push(String::new());
    let trades = input.trade_count;
    let wins = input.win_count;
    let losses = input.loss_count;
    lines.push(format!("Trades: {trades} (wins {wins}, losses {losses})"));
    let win_rate = format_optional_pct(summary.win_rate_pct);
    lines.push(format!("Win rate: {win_rate}"));
    let start = format_money(input.starting_equity);
    lines.push(format!("Starting equity: {start}"));
    let end = format_money(input.ending_equity);
    lines.push(format!("Ending equity: {end}"));
    let net = format_signed_money(summary.net_change);
    let net_pct = format_optional_pct(summary.net_change_pct);
    lines.push(format!("Net change: {net} ({net_pct})"));
    lines.push(format!("Total fees: {}", format_money(input.total_fees)));
    let slippage = format_money(input.total_slippage_cost);
    lines.push(format!("Total slippage cost: {slippage}"));
    let costs = format_money(summary.total_costs);
    lines.push(format!("Total modelled costs: {costs}"));
    let drawdown = clean_non_negative(input.max_drawdown_pct);
    lines.push(format!("Max drawdown: {drawdown:.2}%"));
    let warnings = validation_warnings(input);
    if !warnings.is_empty() {
        lines.push(String::new());
        lines.push("Warnings:".to_string());
        for warning in &warnings {
            lines.push(format!("- {warning}"));
        }
    }
    lines.push(String::new());
    lines.push("Honesty notes:".to_string());
    for note in honesty_notes(input.source) {
        lines.push(format!("- {note}"));
    }
    lines
}

/// Builds the full report text, ending with a single trailing newline.
pub fn build_fixture_report(input: &FixtureReportInput) -> String {
    let mut text = build_fixture_report_lines(input).join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_input() -> FixtureReportInput {
        let mut input = FixtureReportInput::new()
            .with_trades(10, 6, 4)
            .with_equity(10_000.0, 10_250.0, 12.5, 7.5);
        input.candle_count = 500;
        input.max_drawdown_pct = 3.25;
        input
    }

    #[test]
    fn synthetic_source_is_labelled_honestly() {
        let report = build_fixture_report(&sample_input());
        assert!(report.contains("SYNTHETIC FIXTURE"));
        assert!(report.contains("not market data"));
        assert!(report.contains("HTTP 451"));
        assert!(report.contains("no profit or accuracy claim"));
        assert!(report.contains("no orders were placed"));
    }

    #[test]
    fn report_shows_gate_defaults_and_figures() {
        let report = build_fixture_report(&sample_input());
        assert!(report.contains("Symbol: BTCUSDT"));
        assert!(report.contains("Timeframe: 15m"));
        assert!(report.contains("MA crossover (fast 9, slow 21)"));
        assert!(report.contains("Candles replayed: 500"));
        assert!(report.contains("Net change: +250.00 (+2.50%)"));
        assert!(report.contains("Win rate: +60.00%"));
        assert!(report.contains("Total modelled costs: 20.00"));
        assert!(report.ends_with('\n'));
    }

    #[test]
    fn summary_math_uses_safe_percentages() {
        let summary = FixtureReportSummary::from_input(&sample_input());
        assert!((summary.net_change - 250.0).abs() < 1e-9);
        let pct = summary.net_change_pct.expect("positive start");
        assert!((pct - 2.5).abs() < 1e-9);
        let win_rate = summary.win_rate_pct.expect("trades exist");
        assert!((win_rate - 60.0).abs() < 1e-9);
        assert_eq!(summary.decided_trades, 10);
    }

    #[test]
    fn empty_and_zero_input_does_not_panic() {
        let input = FixtureReportInput {
            starting_equity: 0.0,
            ending_equity: 0.0,
            ..FixtureReportInput::default()
        };
        let report = build_fixture_report(&input);
        assert!(report.contains("Win rate: n/a"));
        assert!(report.contains("Net change: +0.00 (n/a)"));
        assert!(report.contains("No candles were replayed."));
    }

    #[test]
    fn malformed_values_are_flagged_and_sanitised() {
        let mut input = sample_input();
        input.fast_period = 21;
        input.slow_period = 9;
        input.starting_equity = f64::NAN;
        input.total_fees = -5.0;
        input.win_count = 99;
        let warnings = validation_warnings(&input);
        assert!(warnings.iter().any(|w| w.contains("not below slow")));
        assert!(warnings.iter().any(|w| w.contains("not finite")));
        assert!(warnings.iter().any(|w| w.contains("clamped to 0")));
        assert!(warnings.iter().any(|w| w.contains("!= trade count")));
        let report = build_fixture_report(&input);
        assert!(!report.contains("NaN"));
    }

    #[test]
    fn labels_cannot_forge_report_lines() {
        assert_eq!(sanitize_label("BTC\nUSDT", "UNKNOWN"), "BTC USDT");
        assert_eq!(sanitize_label("  \t ", "UNKNOWN"), "UNKNOWN");
        let mut input = sample_input();
        input.symbol = "BTCUSDT\nSource: LIVE".to_string();
        let report = build_fixture_report(&input);
        assert!(!report.contains("\nSource: LIVE"));
        assert!(report.contains("Symbol: BTCUSDT Source: LIVE"));
    }

    #[test]
    fn recorded_and_unknown_sources_have_distinct_notes() {
        let recorded = honesty_notes(SourceLabel::RecordedTestnet);
        assert!(recorded.iter().any(|n| n.contains("differ from the live")));
        assert!(!recorded.iter().any(|n| n.contains("HTTP 451")));
        let unknown = FixtureReportInput::new().with_source(SourceLabel::UnknownUnverified);
        assert!(source_label_line(unknown.source).contains("UNVERIFIED"));
        let warnings = validation_warnings(&unknown);
        assert!(warnings.iter().any(|w| w.contains("unverified")));
        assert!(!unknown.source.is_synthetic());
        assert!(!unknown.source.is_verified());
    }

    #[test]
    fn formatting_helpers_handle_non_finite_values() {
        assert_eq!(format_money(f64::INFINITY), "0.00");
        assert_eq!(format_signed_money(-1.5), "-1.50");
        assert_eq!(format_optional_pct(None), "n/a");
        assert_eq!(format_optional_pct(Some(f64::NAN)), "+0.00%");
        assert!((clean_non_negative(-3.0) - 0.0).abs() < 1e-9);
    }
}
