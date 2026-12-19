//! Backtest metrics panel view-model.
//!
//! Pure formatting logic for the GUI backtest panel: it turns raw backtest
//! numbers (for example a BTCUSDT, 15m, MA-crossover run) into display-ready
//! label/value rows with a semantic tone per row. No network, file, or
//! windowing I/O happens here; the egui layer only renders the rows.
//!
//! Conventions:
//! - Fields ending in `_pct` are already in percent units: `12.5` means
//!   `12.5%`, not `1250%`.
//! - `gross_loss` is a positive magnitude (money lost), not a negative sum.
//! - Non-finite inputs (`NaN`, infinities) render as `n/a` instead of
//!   panicking or printing misleading numbers.
//! - Nothing here claims profitability or accuracy; it only formats the
//!   numbers a backtest produced, fees and drawdown included.

/// Semantic tone of a panel row, mapped to colours by the GUI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowTone {
    /// Section heading row.
    Header,
    /// Plain informational value.
    Neutral,
    /// Value is favourable (for example positive net P&L).
    Positive,
    /// Value is unfavourable (for example a loss or a drawdown).
    Negative,
    /// Value deserves attention but is not itself a loss (for example fees).
    Warning,
}

impl RowTone {
    /// Stable lowercase name for logs, snapshots, and tests.
    pub fn as_str(self) -> &'static str {
        match self {
            RowTone::Header => "header",
            RowTone::Neutral => "neutral",
            RowTone::Positive => "positive",
            RowTone::Negative => "negative",
            RowTone::Warning => "warning",
        }
    }
}

/// Honesty footnote shown under every backtest panel.
pub const BACKTEST_FOOTNOTE: &str =
    "Backtest only — past simulated results do not predict future returns. Fees and slippage assumptions affect every figure above.";

/// One display-ready row of the backtest panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelRow {
    /// Left-hand label, for example `Net P&L`.
    pub label: String,
    /// Right-hand formatted value, for example `+1,234.50 USDT`.
    pub value: String,
    /// Optional secondary explanation shown under or beside the value.
    pub detail: Option<String>,
    /// Semantic tone used for colouring.
    pub tone: RowTone,
}

impl PanelRow {
    /// Creates a row with no detail text.
    pub fn new(label: impl Into<String>, value: impl Into<String>, tone: RowTone) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            detail: None,
            tone,
        }
    }

    /// Creates a row with detail text; blank detail text is dropped.
    pub fn with_detail(
        label: impl Into<String>,
        value: impl Into<String>,
        detail: impl Into<String>,
        tone: RowTone,
    ) -> Self {
        let detail = detail.into();
        let detail = if detail.trim().is_empty() {
            None
        } else {
            Some(detail)
        };
        Self {
            label: label.into(),
            value: value.into(),
            detail,
            tone,
        }
    }

    /// Renders the row as one plain-text line: `Label: Value (detail)`.
    pub fn to_line(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}: {} ({detail})", self.label, self.value),
            None => format!("{}: {}", self.label, self.value),
        }
    }
}

/// Raw backtest numbers supplied by the engine layer.
///
/// All fields are public so callers can fill the struct literally; use
/// [`BacktestMetrics::default`] and override what a run produced.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BacktestMetrics {
    /// Instrument symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Timeframe label, for example `15m`.
    pub timeframe_label: String,
    /// Strategy label, for example `MA crossover`.
    pub strategy_label: String,
    /// Fast moving-average period; `0` hides the periods row detail.
    pub fast_period: u32,
    /// Slow moving-average period; `0` hides the periods row detail.
    pub slow_period: u32,
    /// Number of candles the backtest consumed.
    pub bars: u64,
    /// Number of closed trades.
    pub trades: u64,
    /// Number of winning trades.
    pub wins: u64,
    /// Number of losing trades.
    pub losses: u64,
    /// Net profit/loss after fees, in quote currency.
    pub net_pnl: f64,
    /// Sum of winning trades before fees, as a positive amount.
    pub gross_profit: f64,
    /// Sum of losing trades before fees, as a positive magnitude.
    pub gross_loss: f64,
    /// Total fees paid during the run.
    pub fees_paid: f64,
    /// Equity at the start of the run.
    pub initial_equity: f64,
    /// Equity at the end of the run.
    pub final_equity: f64,
    /// Worst peak-to-trough drawdown, in percent units.
    pub max_drawdown_pct: f64,
    /// Fraction of bars spent in a position, in percent units.
    pub exposure_pct: f64,
    /// Sharpe ratio if the engine computed one.
    pub sharpe_ratio: Option<f64>,
    /// Profit factor if the engine computed one; otherwise derived from
    /// gross profit and gross loss when possible.
    pub profit_factor: Option<f64>,
}

impl BacktestMetrics {
    /// Creates empty metrics; identical to [`BacktestMetrics::default`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Win rate in percent units, or `None` when no trade outcome is known.
    ///
    /// The denominator is `wins + losses`, raised to at least `trades` when
    /// the caller reports more trades than outcomes, so malformed input can
    /// never produce a rate above 100%.
    pub fn win_rate_pct(&self) -> Option<f64> {
        let outcomes = self.wins.saturating_add(self.losses);
        let denominator = outcomes.max(self.trades);
        if denominator == 0 {
            None
        } else {
            Some(self.wins as f64 / denominator as f64 * 100.0)
        }
    }

    /// Total return in percent units, or `None` without a positive,
    /// finite starting equity.
    pub fn return_pct(&self) -> Option<f64> {
        let valid = self.initial_equity.is_finite()
            && self.initial_equity > 0.0
            && self.net_pnl.is_finite();
        if valid {
            Some(self.net_pnl / self.initial_equity * 100.0)
        } else {
            None
        }
    }

    /// Average net P&L per closed trade, or `None` when there were none.
    pub fn average_trade_pnl(&self) -> Option<f64> {
        if self.trades == 0 || !self.net_pnl.is_finite() {
            None
        } else {
            Some(self.net_pnl / self.trades as f64)
        }
    }

    /// Effective profit factor: the engine-supplied value when finite,
    /// otherwise `gross_profit / gross_loss` when that is well defined.
    pub fn effective_profit_factor(&self) -> Option<f64> {
        if let Some(value) = self.profit_factor.filter(|value| value.is_finite()) {
            return Some(value);
        }
        let derivable = self.gross_profit.is_finite()
            && self.gross_loss.is_finite()
            && self.gross_loss > f64::EPSILON;
        if derivable {
            Some(self.gross_profit / self.gross_loss)
        } else {
            None
        }
    }
}

/// Display options for building a panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacktestPanelConfig {
    /// Quote-currency label appended to money values, for example `USDT`.
    pub currency_label: String,
    /// Decimal places for money values; clamped to `0..=8` when used.
    pub money_decimals: u8,
    /// Decimal places for percent values; clamped to `0..=4` when used.
    pub percent_decimals: u8,
    /// Whether to include the gross profit / gross loss / fees rows.
    pub show_breakdown: bool,
    /// Whether to include the Sharpe ratio row when a value exists.
    pub show_sharpe: bool,
}

impl Default for BacktestPanelConfig {
    fn default() -> Self {
        Self {
            currency_label: "USDT".to_string(),
            money_decimals: 2,
            percent_decimals: 2,
            show_breakdown: true,
            show_sharpe: true,
        }
    }
}

impl BacktestPanelConfig {
    /// Creates the default configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Money decimals clamped to a sane display range.
    pub fn clamped_money_decimals(&self) -> usize {
        usize::from(self.money_decimals.min(8))
    }

    /// Percent decimals clamped to a sane display range.
    pub fn clamped_percent_decimals(&self) -> usize {
        usize::from(self.percent_decimals.min(4))
    }
}

/// A fully formatted backtest panel ready for rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacktestPanel {
    /// Panel title, for example `BTCUSDT · 15m`.
    pub title: String,
    /// Panel subtitle, for example `MA crossover (9 / 21)`.
    pub subtitle: String,
    /// Ordered display rows.
    pub rows: Vec<PanelRow>,
    /// Honesty footnote shown under the rows.
    pub footnote: String,
}

impl BacktestPanel {
    /// Number of rows in the panel.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the panel has no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Finds the first row with the given label, if any.
    pub fn row(&self, label: &str) -> Option<&PanelRow> {
        self.rows.iter().find(|row| row.label == label)
    }

    /// Counts rows carrying the given tone.
    pub fn count_tone(&self, tone: RowTone) -> usize {
        self.rows.iter().filter(|row| row.tone == tone).count()
    }

    /// Renders title, subtitle, rows, and footnote as plain-text lines.
    pub fn to_lines(&self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.rows.len().saturating_add(3));
        lines.push(self.title.clone());
        if !self.subtitle.is_empty() {
            lines.push(self.subtitle.clone());
        }
        for row in &self.rows {
            lines.push(row.to_line());
        }
        if !self.footnote.is_empty() {
            lines.push(self.footnote.clone());
        }
        lines
    }
}

/// Trims a label, substitutes `fallback` when blank, and caps its length
/// at 64 characters (counted as Unicode scalar values) with an ellipsis.
pub fn clean_label(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let chosen = if trimmed.is_empty() {
        fallback.trim()
    } else {
        trimmed
    };
    if chosen.chars().count() <= 64 {
        chosen.to_string()
    } else {
        let head: String = chosen.chars().take(63).collect();
        format!("{head}…")
    }
}

/// Formats an integer count with thousands separators, for example `12,345`.
pub fn format_count(value: u64) -> String {
    group_digits(&value.to_string())
}

/// Groups the digits of a non-negative integer string in threes.
pub fn group_digits(digits: &str) -> String {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return digits.to_string();
    }
    let bytes = digits.as_bytes();
    if bytes.len() <= 3 {
        return digits.to_string();
    }
    let mut grouped = String::with_capacity(bytes.len() + bytes.len() / 3);
    let first = bytes.len() % 3;
    if first > 0 {
        grouped.push_str(&digits[..first]);
    }
    let mut index = first;
    while index < bytes.len() {
        if !grouped.is_empty() {
            grouped.push(',');
        }
        grouped.push_str(&digits[index..index + 3]);
        index += 3;
    }
    grouped
}

/// Formats a money amount with grouping and a currency label, without an
/// explicit sign for positive values. Non-finite amounts render as `n/a`.
pub fn format_money(amount: f64, currency_label: &str, decimals: usize) -> String {
    format_money_inner(amount, currency_label, decimals, false)
}

/// Like [`format_money`], but positive amounts get an explicit `+` sign.
pub fn format_signed_money(amount: f64, currency_label: &str, decimals: usize) -> String {
    format_money_inner(amount, currency_label, decimals, true)
}

fn format_money_inner(amount: f64, currency_label: &str, decimals: usize, signed: bool) -> String {
    if !amount.is_finite() {
        return "n/a".to_string();
    }
    let decimals = decimals.min(8);
    let sign = if amount < 0.0 {
        "-"
    } else if signed && amount > 0.0 {
        "+"
    } else {
        ""
    };
    let rendered = format!("{:.*}", decimals, amount.abs());
    let grouped = match rendered.split_once('.') {
        Some((whole, fraction)) => format!("{}.{fraction}", group_digits(whole)),
        None => group_digits(&rendered),
    };
    let currency = currency_label.trim();
    if currency.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped} {currency}")
    }
}

/// Formats a percent-units value, for example `12.50%`. When `signed` is
/// true, positive values get an explicit `+`. Non-finite renders as `n/a`.
pub fn format_percent(pct: f64, decimals: usize, signed: bool) -> String {
    if !pct.is_finite() {
        return "n/a".to_string();
    }
    let decimals = decimals.min(4);
    let sign = if signed && pct > 0.0 { "+" } else { "" };
    format!("{sign}{pct:.decimals$}%")
}

/// Formats an optional ratio with two decimals; `None` or non-finite
/// values render as `n/a`.
pub fn format_ratio(value: Option<f64>) -> String {
    match value {
        Some(inner) if inner.is_finite() => format!("{inner:.2}"),
        _ => "n/a".to_string(),
    }
}

/// Picks the tone for a signed money/percent value: positive, negative,
/// or neutral at (or indistinguishably near) zero and for non-finite input.
pub fn tone_for_signed(value: f64) -> RowTone {
    if !value.is_finite() || value.abs() <= f64::EPSILON {
        RowTone::Neutral
    } else if value > 0.0 {
        RowTone::Positive
    } else {
        RowTone::Negative
    }
}

/// Builds the display panel for one backtest run.
pub fn build_backtest_panel(
    metrics: &BacktestMetrics,
    config: &BacktestPanelConfig,
) -> BacktestPanel {
    let symbol = clean_label(&metrics.symbol, "—");
    let timeframe = clean_label(&metrics.timeframe_label, "");
    let title = if timeframe.is_empty() {
        symbol
    } else {
        format!("{symbol} · {timeframe}")
    };

    let strategy = clean_label(&metrics.strategy_label, "Backtest");
    let subtitle = if metrics.fast_period > 0 && metrics.slow_period > 0 {
        format!(
            "{strategy} (fast {} / slow {})",
            metrics.fast_period, metrics.slow_period
        )
    } else {
        strategy
    };

    let money_decimals = config.clamped_money_decimals();
    let percent_decimals = config.clamped_percent_decimals();
    let currency = config.currency_label.trim();

    let mut rows: Vec<PanelRow> = Vec::new();

    rows.push(PanelRow::new("Overview", "", RowTone::Header));
    rows.push(PanelRow::new(
        "Bars",
        format_count(metrics.bars),
        RowTone::Neutral,
    ));
    rows.push(PanelRow::with_detail(
        "Trades",
        format_count(metrics.trades),
        format!(
            "{} wins · {} losses",
            format_count(metrics.wins),
            format_count(metrics.losses)
        ),
        RowTone::Neutral,
    ));
    rows.push(PanelRow::new(
        "Win rate",
        match metrics.win_rate_pct() {
            Some(rate) => format_percent(rate, percent_decimals, false),
            None => "n/a".to_string(),
        },
        RowTone::Neutral,
    ));
    rows.push(PanelRow::new(
        "Exposure",
        format_percent(metrics.exposure_pct, percent_decimals, false),
        RowTone::Neutral,
    ));

    rows.push(PanelRow::new("Performance", "", RowTone::Header));
    rows.push(PanelRow::new(
        "Net P&L",
        format_signed_money(metrics.net_pnl, currency, money_decimals),
        tone_for_signed(metrics.net_pnl),
    ));
    rows.push(PanelRow::new(
        "Return",
        match metrics.return_pct() {
            Some(pct) => format_percent(pct, percent_decimals, true),
            None => "n/a".to_string(),
        },
        metrics
            .return_pct()
            .map_or(RowTone::Neutral, tone_for_signed),
    ));
    rows.push(PanelRow::new(
        "Final equity",
        format_money(metrics.final_equity, currency, money_decimals),
        RowTone::Neutral,
    ));
    rows.push(PanelRow::new(
        "Avg trade",
        match metrics.average_trade_pnl() {
            Some(avg) => format_signed_money(avg, currency, money_decimals),
            None => "n/a".to_string(),
        },
        metrics
            .average_trade_pnl()
            .map_or(RowTone::Neutral, tone_for_signed),
    ));
    rows.push(PanelRow::new(
        "Profit factor",
        format_ratio(metrics.effective_profit_factor()),
        match metrics.effective_profit_factor() {
            Some(factor) if factor >= 1.0 => RowTone::Positive,
            Some(_) => RowTone::Negative,
            None => RowTone::Neutral,
        },
    ));

    if config.show_breakdown {
        rows.push(PanelRow::new(
            "Gross profit",
            format_money(metrics.gross_profit, currency, money_decimals),
            tone_for_signed(metrics.gross_profit),
        ));
        let loss_magnitude = if metrics.gross_loss.is_finite() {
            -metrics.gross_loss.abs()
        } else {
            metrics.gross_loss
        };
        rows.push(PanelRow::new(
            "Gross loss",
            format_signed_money(loss_magnitude, currency, money_decimals),
            tone_for_signed(loss_magnitude),
        ));
        let fees_tone = if metrics.fees_paid.is_finite() && metrics.fees_paid > f64::EPSILON {
            RowTone::Warning
        } else {
            RowTone::Neutral
        };
        rows.push(PanelRow::new(
            "Fees paid",
            format_money(metrics.fees_paid, currency, money_decimals),
            fees_tone,
        ));
    }

    rows.push(PanelRow::new("Risk", "", RowTone::Header));
    let drawdown = if metrics.max_drawdown_pct.is_finite() {
        -metrics.max_drawdown_pct.abs()
    } else {
        metrics.max_drawdown_pct
    };
    rows.push(PanelRow::new(
        "Max drawdown",
        format_percent(drawdown, percent_decimals, false),
        tone_for_signed(drawdown),
    ));
    if config.show_sharpe && metrics.sharpe_ratio.is_some() {
        rows.push(PanelRow::new(
            "Sharpe ratio",
            format_ratio(metrics.sharpe_ratio),
            metrics
                .sharpe_ratio
                .map_or(RowTone::Neutral, tone_for_signed),
        ));
    }

    BacktestPanel {
        title,
        subtitle,
        rows,
        footnote: BACKTEST_FOOTNOTE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_metrics() -> BacktestMetrics {
        BacktestMetrics {
            symbol: "BTCUSDT".to_string(),
            timeframe_label: "15m".to_string(),
            strategy_label: "MA crossover".to_string(),
            fast_period: 9,
            slow_period: 21,
            bars: 12_345,
            trades: 40,
            wins: 22,
            losses: 18,
            net_pnl: 1_234.5,
            gross_profit: 2_000.0,
            gross_loss: 700.0,
            fees_paid: 65.5,
            initial_equity: 10_000.0,
            final_equity: 11_234.5,
            max_drawdown_pct: 8.25,
            exposure_pct: 35.0,
            sharpe_ratio: Some(1.42),
            profit_factor: None,
        }
    }

    #[test]
    fn money_formatting_groups_and_signs() {
        assert_eq!(format_money(1_234_567.891, "USDT", 2), "1,234,567.89 USDT");
        assert_eq!(format_signed_money(42.0, "USDT", 2), "+42.00 USDT");
        assert_eq!(format_signed_money(-42.5, "USDT", 2), "-42.50 USDT");
        assert_eq!(format_signed_money(0.0, "USDT", 2), "0.00 USDT");
        assert_eq!(format_money(100.0, "  ", 0), "100");
        assert_eq!(format_count(1_000_000), "1,000,000");
        assert_eq!(format_count(7), "7");
    }

    #[test]
    fn non_finite_values_render_as_na() {
        assert_eq!(format_money(f64::NAN, "USDT", 2), "n/a");
        assert_eq!(format_signed_money(f64::INFINITY, "USDT", 2), "n/a");
        assert_eq!(format_percent(f64::NEG_INFINITY, 2, true), "n/a");
        assert_eq!(format_ratio(None), "n/a");
        assert_eq!(format_ratio(Some(f64::NAN)), "n/a");
        assert_eq!(tone_for_signed(f64::NAN), RowTone::Neutral);
    }

    #[test]
    fn percent_and_ratio_formatting() {
        assert_eq!(format_percent(12.5, 2, true), "+12.50%");
        assert_eq!(format_percent(-3.0, 1, true), "-3.0%");
        assert_eq!(format_percent(0.0, 2, true), "0.00%");
        assert_eq!(format_ratio(Some(2.857_142)), "2.86");
    }

    #[test]
    fn derived_metrics_are_computed() {
        let metrics = sample_metrics();
        let win_rate = metrics.win_rate_pct().unwrap_or(0.0);
        assert!((win_rate - 55.0).abs() < 1e-9);
        let ret = metrics.return_pct().unwrap_or(0.0);
        assert!((ret - 12.345).abs() < 1e-9);
        let avg = metrics.average_trade_pnl().unwrap_or(0.0);
        assert!((avg - 30.8625).abs() < 1e-9);
        let factor = metrics.effective_profit_factor().unwrap_or(0.0);
        assert!((factor - 2.0 / 0.7).abs() < 1e-9);
    }

    #[test]
    fn panel_rows_carry_values_and_tones() {
        let panel = build_backtest_panel(&sample_metrics(), &BacktestPanelConfig::default());
        assert_eq!(panel.title, "BTCUSDT · 15m");
        assert_eq!(panel.subtitle, "MA crossover (fast 9 / slow 21)");
        assert!(!panel.is_empty());
        assert_eq!(panel.len(), panel.rows.len());

        let net = panel.row("Net P&L").expect("net pnl row");
        assert_eq!(net.value, "+1,234.50 USDT");
        assert_eq!(net.tone, RowTone::Positive);

        let drawdown = panel.row("Max drawdown").expect("drawdown row");
        assert_eq!(drawdown.value, "-8.25%");
        assert_eq!(drawdown.tone, RowTone::Negative);

        let fees = panel.row("Fees paid").expect("fees row");
        assert_eq!(fees.tone, RowTone::Warning);

        let trades = panel.row("Trades").expect("trades row");
        assert_eq!(trades.value, "40");
        assert_eq!(trades.detail.as_deref(), Some("22 wins · 18 losses"));

        assert!(panel.count_tone(RowTone::Header) >= 3);
        assert!(panel.row("Sharpe ratio").is_some());
    }

    #[test]
    fn losing_run_gets_negative_tones() {
        let mut metrics = sample_metrics();
        metrics.net_pnl = -500.0;
        metrics.final_equity = 9_500.0;
        metrics.gross_profit = 300.0;
        metrics.gross_loss = 800.0;
        let panel = build_backtest_panel(&metrics, &BacktestPanelConfig::default());
        assert_eq!(
            panel.row("Net P&L").map(|row| row.tone),
            Some(RowTone::Negative)
        );
        assert_eq!(
            panel.row("Profit factor").map(|row| row.tone),
            Some(RowTone::Negative)
        );
        assert_eq!(
            panel.row("Gross loss").map(|row| row.value.as_str()),
            Some("-800.00 USDT")
        );
    }

    #[test]
    fn empty_and_malformed_input_never_panics() {
        let metrics = BacktestMetrics::new();
        let panel = build_backtest_panel(&metrics, &BacktestPanelConfig::new());
        assert_eq!(panel.title, "—");
        assert_eq!(panel.subtitle, "Backtest");
        assert_eq!(
            panel.row("Win rate").map(|row| row.value.as_str()),
            Some("n/a")
        );
        assert_eq!(
            panel.row("Return").map(|row| row.value.as_str()),
            Some("n/a")
        );
        assert!(panel.row("Sharpe ratio").is_none());

        let mut weird = sample_metrics();
        weird.net_pnl = f64::NAN;
        weird.wins = 90;
        weird.losses = 90;
        weird.trades = 10;
        let rate = weird.win_rate_pct().unwrap_or(0.0);
        assert!(rate <= 100.0);
        let panel = build_backtest_panel(&weird, &BacktestPanelConfig::default());
        assert_eq!(
            panel.row("Net P&L").map(|row| row.value.as_str()),
            Some("n/a")
        );
    }

    #[test]
    fn config_controls_breakdown_sharpe_and_decimals() {
        let config = BacktestPanelConfig {
            currency_label: "USD".to_string(),
            money_decimals: 99,
            percent_decimals: 99,
            show_breakdown: false,
            show_sharpe: false,
        };
        assert_eq!(config.clamped_money_decimals(), 8);
        assert_eq!(config.clamped_percent_decimals(), 4);
        let panel = build_backtest_panel(&sample_metrics(), &config);
        assert!(panel.row("Fees paid").is_none());
        assert!(panel.row("Sharpe ratio").is_none());
        let net = panel.row("Net P&L").expect("net pnl row");
        assert!(net.value.ends_with(" USD"));
    }

    #[test]
    fn labels_are_cleaned_and_lines_render() {
        assert_eq!(clean_label("  BTCUSDT ", "—"), "BTCUSDT");
        assert_eq!(clean_label("   ", "fallback"), "fallback");
        let long = "x".repeat(100);
        assert_eq!(clean_label(&long, "—").chars().count(), 64);

        let panel = build_backtest_panel(&sample_metrics(), &BacktestPanelConfig::default());
        let lines = panel.to_lines();
        assert_eq!(lines.first().map(String::as_str), Some("BTCUSDT · 15m"));
        assert!(lines.iter().any(|line| line.starts_with("Net P&L: +")));
        assert!(lines
            .last()
            .is_some_and(|line| line.contains("do not predict")));
        assert_eq!(RowTone::Warning.as_str(), "warning");
    }
}
