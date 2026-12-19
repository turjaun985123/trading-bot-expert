//! Status line formatter for the Trading Bot Expert CLI.
//!
//! Renders a single, terminal-friendly status line (plus a detailed
//! multi-line variant) from a plain snapshot of bot state. The module is
//! deliberately market-agnostic and side-effect free: callers gather the
//! state, this module only formats it. It performs no network access,
//! holds no credentials, and makes no claims about trading outcomes.
//! Modes cover paper trading, exchange testnet, backtesting, and idle;
//! there is intentionally no live-trading mode in this foundation step.

use std::fmt;

/// Overall health of the bot / its data feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Health {
    /// Everything nominal.
    Ok,
    /// Running, but something is impaired (stale data, retries, ...).
    Degraded,
    /// Not running or unable to reach required services.
    Down,
    /// Health has not been determined yet.
    Unknown,
}

impl Health {
    /// Short uppercase label, e.g. `"OK"`.
    pub fn label(self) -> &'static str {
        match self {
            Health::Ok => "OK",
            Health::Degraded => "DEGRADED",
            Health::Down => "DOWN",
            Health::Unknown => "UNKNOWN",
        }
    }

    /// Single-character ASCII marker safe for any terminal.
    pub fn marker(self) -> char {
        match self {
            Health::Ok => '+',
            Health::Degraded => '!',
            Health::Down => 'x',
            Health::Unknown => '?',
        }
    }

    /// Whether the bot should be considered operational.
    pub fn is_operational(self) -> bool {
        matches!(self, Health::Ok | Health::Degraded)
    }

    /// Parse a label case-insensitively; unrecognised input is `Unknown`.
    pub fn parse(text: &str) -> Health {
        match text.trim().to_ascii_lowercase().as_str() {
            "ok" | "healthy" | "up" => Health::Ok,
            "degraded" | "warn" | "warning" => Health::Degraded,
            "down" | "error" | "offline" => Health::Down,
            _ => Health::Unknown,
        }
    }
}

impl fmt::Display for Health {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Operating mode shown in the status line. No live mode exists yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Simulated fills against real or replayed prices.
    Paper,
    /// Exchange testnet (for Binance Spot: testnet.binance.vision).
    Testnet,
    /// Offline historical replay.
    Backtest,
    /// Process up, strategy not running.
    Idle,
}

impl Mode {
    /// Short uppercase label, e.g. `"TESTNET"`.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Paper => "PAPER",
            Mode::Testnet => "TESTNET",
            Mode::Backtest => "BACKTEST",
            Mode::Idle => "IDLE",
        }
    }

    /// Parse a label case-insensitively; unrecognised input is `Idle`.
    pub fn parse(text: &str) -> Mode {
        match text.trim().to_ascii_lowercase().as_str() {
            "paper" => Mode::Paper,
            "testnet" | "test" => Mode::Testnet,
            "backtest" | "back" => Mode::Backtest,
            _ => Mode::Idle,
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A point-in-time snapshot of bot state to render.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusSnapshot {
    /// Operating mode.
    pub mode: Mode,
    /// Overall health.
    pub health: Health,
    /// Instrument symbol, e.g. `"BTCUSDT"`; empty means none selected.
    pub symbol: String,
    /// Last known price, if any.
    pub price: Option<f64>,
    /// Percentage change over the caller's window, if known.
    pub change_pct: Option<f64>,
    /// Account equity in quote currency, if known.
    pub equity: Option<f64>,
    /// Number of currently open positions.
    pub open_positions: usize,
    /// Seconds since the process (or session) started.
    pub uptime_secs: u64,
    /// Last measured round-trip latency in milliseconds, if any.
    pub latency_ms: Option<u64>,
    /// Optional free-text note; control characters are stripped.
    pub message: String,
}

impl StatusSnapshot {
    /// An idle, unknown-health snapshot with no market data.
    pub fn idle() -> StatusSnapshot {
        StatusSnapshot {
            mode: Mode::Idle,
            health: Health::Unknown,
            symbol: String::new(),
            price: None,
            change_pct: None,
            equity: None,
            open_positions: 0,
            uptime_secs: 0,
            latency_ms: None,
            message: String::new(),
        }
    }
}

impl Default for StatusSnapshot {
    fn default() -> StatusSnapshot {
        StatusSnapshot::idle()
    }
}

/// Presentation options for [`format_status_line`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusStyle {
    /// Maximum line width in characters; `0` means unlimited.
    pub max_width: usize,
    /// Decimal places for price / equity values (clamped to 12).
    pub precision: usize,
    /// Field separator.
    pub separator: String,
    /// Whether to prefix the line with the health marker.
    pub show_marker: bool,
}

impl Default for StatusStyle {
    fn default() -> StatusStyle {
        StatusStyle {
            max_width: 120,
            precision: 2,
            separator: " | ".to_string(),
            show_marker: true,
        }
    }
}

/// Strip control characters (including newlines) and collapse whitespace
/// runs to single spaces, so untrusted text cannot break the line layout.
pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_was_space = true;
    for ch in text.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Truncate `text` to at most `max_width` characters, ending with `"..."`
/// when truncated and there is room for the ellipsis. `0` means no limit.
/// Counts Unicode scalar values, never splits a character.
pub fn truncate(text: &str, max_width: usize) -> String {
    if max_width == 0 || text.chars().count() <= max_width {
        return text.to_string();
    }
    if max_width <= 3 {
        return text.chars().take(max_width).collect();
    }
    let keep = max_width.saturating_sub(3);
    let mut out: String = text.chars().take(keep).collect();
    out.push_str("...");
    out
}

/// Pad `text` with trailing spaces to `width` characters; longer text is
/// returned unchanged (see [`truncate`] to bound it first).
pub fn pad_to_width(text: &str, width: usize) -> String {
    let len = text.chars().count();
    match width.checked_sub(len) {
        Some(0) | None => text.to_string(),
        Some(extra) => {
            let mut out = String::with_capacity(text.len().saturating_add(extra));
            out.push_str(text);
            out.extend(std::iter::repeat(' ').take(extra));
            out
        }
    }
}

/// Format a duration in seconds compactly: `45s`, `12m05s`, `3h07m`,
/// `2d04h`. Uses checked arithmetic throughout.
pub fn format_uptime(total_secs: u64) -> String {
    let days = total_secs / 86_400;
    let hours = total_secs.checked_rem(86_400).unwrap_or(0) / 3_600;
    let mins = total_secs.checked_rem(3_600).unwrap_or(0) / 60;
    let secs = total_secs.checked_rem(60).unwrap_or(0);
    if days > 0 {
        format!("{days}d{hours:02}h")
    } else if hours > 0 {
        format!("{hours}h{mins:02}m")
    } else if mins > 0 {
        format!("{mins}m{secs:02}s")
    } else {
        format!("{secs}s")
    }
}

/// Format an optional monetary/price value with `precision` decimals
/// (clamped to 12). Missing or non-finite values render as `"--"`.
pub fn format_value(value: Option<f64>, precision: usize) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:.prec$}", prec = precision.min(12)),
        _ => "--".to_string(),
    }
}

/// Format an optional percentage change with an explicit sign, e.g.
/// `+1.25%` / `-0.50%`. Missing or non-finite values render as `"--"`.
pub fn format_change_pct(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:+.2}%"),
        _ => "--".to_string(),
    }
}

/// Format optional latency: `12ms`, or `"--"` when unknown.
pub fn format_latency(latency_ms: Option<u64>) -> String {
    match latency_ms {
        Some(ms) => format!("{ms}ms"),
        None => "--".to_string(),
    }
}

/// Render the one-line status summary, e.g.
/// `[+] TESTNET OK | BTCUSDT 67234.50 (+1.25%) | eq 10000.00 | pos 1 |
/// up 3h07m | 42ms`. The message, when present, is appended last.
/// The result respects `style.max_width` (see [`truncate`]).
pub fn format_status_line(snapshot: &StatusSnapshot, style: &StatusStyle) -> String {
    let sep = if style.separator.is_empty() {
        " | "
    } else {
        style.separator.as_str()
    };
    let mut fields: Vec<String> = Vec::new();
    let head = if style.show_marker {
        format!(
            "[{}] {} {}",
            snapshot.health.marker(),
            snapshot.mode.label(),
            snapshot.health.label()
        )
    } else {
        format!("{} {}", snapshot.mode.label(), snapshot.health.label())
    };
    fields.push(head);

    let symbol = sanitize(&snapshot.symbol);
    if !symbol.is_empty() || snapshot.price.is_some() {
        let name = if symbol.is_empty() { "--" } else { &symbol };
        fields.push(format!(
            "{name} {} ({})",
            format_value(snapshot.price, style.precision),
            format_change_pct(snapshot.change_pct)
        ));
    }
    if snapshot.equity.is_some() {
        fields.push(format!(
            "eq {}",
            format_value(snapshot.equity, style.precision)
        ));
    }
    fields.push(format!("pos {}", snapshot.open_positions));
    fields.push(format!("up {}", format_uptime(snapshot.uptime_secs)));
    if snapshot.latency_ms.is_some() {
        fields.push(format_latency(snapshot.latency_ms));
    }
    let message = sanitize(&snapshot.message);
    if !message.is_empty() {
        fields.push(message);
    }
    truncate(&fields.join(sep), style.max_width)
}

/// Render a labelled multi-line status block for `status --verbose`.
/// Every field is shown, with `"--"` for unknown values.
pub fn format_status_detailed(snapshot: &StatusSnapshot, style: &StatusStyle) -> String {
    let symbol = sanitize(&snapshot.symbol);
    let symbol = if symbol.is_empty() { "--" } else { &symbol };
    let message = sanitize(&snapshot.message);
    let message = if message.is_empty() { "--" } else { &message };
    let rows: [(&str, String); 10] = [
        ("mode", snapshot.mode.label().to_string()),
        ("health", snapshot.health.label().to_string()),
        ("symbol", symbol.to_string()),
        ("price", format_value(snapshot.price, style.precision)),
        ("change", format_change_pct(snapshot.change_pct)),
        ("equity", format_value(snapshot.equity, style.precision)),
        ("positions", snapshot.open_positions.to_string()),
        ("uptime", format_uptime(snapshot.uptime_secs)),
        ("latency", format_latency(snapshot.latency_ms)),
        ("message", message.to_string()),
    ];
    rows.iter()
        .map(|(label, value)| format!("{label:<10} {value}"))
        .collect::<Vec<String>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> StatusSnapshot {
        StatusSnapshot {
            mode: Mode::Testnet,
            health: Health::Ok,
            symbol: "BTCUSDT".to_string(),
            price: Some(67_234.5),
            change_pct: Some(1.25),
            equity: Some(10_000.0),
            open_positions: 1,
            uptime_secs: 11_220,
            latency_ms: Some(42),
            message: String::new(),
        }
    }

    #[test]
    fn status_line_contains_core_fields() {
        let line = format_status_line(&sample(), &StatusStyle::default());
        assert!(line.contains("[+] TESTNET OK"), "line: {line}");
        assert!(line.contains("BTCUSDT 67234.50 (+1.25%)"), "line: {line}");
        assert!(line.contains("eq 10000.00"), "line: {line}");
        assert!(line.contains("pos 1"), "line: {line}");
        assert!(line.contains("up 3h07m"), "line: {line}");
        assert!(line.contains("42ms"), "line: {line}");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn idle_snapshot_and_missing_values_do_not_panic() {
        let line = format_status_line(&StatusSnapshot::idle(), &StatusStyle::default());
        assert!(line.contains("IDLE UNKNOWN"), "line: {line}");
        assert!(line.contains("pos 0"), "line: {line}");
        assert_eq!(format_value(None, 2), "--");
        assert_eq!(format_value(Some(f64::NAN), 2), "--");
        assert_eq!(format_value(Some(f64::INFINITY), 2), "--");
        assert_eq!(format_change_pct(None), "--");
        assert_eq!(format_change_pct(Some(-0.5)), "-0.50%");
        assert_eq!(format_latency(None), "--");
    }

    #[test]
    fn uptime_formats_each_scale() {
        assert_eq!(format_uptime(0), "0s");
        assert_eq!(format_uptime(45), "45s");
        assert_eq!(format_uptime(725), "12m05s");
        assert_eq!(format_uptime(11_220), "3h07m");
        assert_eq!(format_uptime(187_200), "2d04h");
        assert!(format_uptime(u64::MAX).contains('d'));
    }

    #[test]
    fn sanitize_and_truncate_bound_the_line() {
        assert_eq!(sanitize("  a\n b\t\tc\u{7} "), "a b c");
        assert_eq!(sanitize(""), "");
        assert_eq!(truncate("hello world", 8), "hello...");
        assert_eq!(truncate("hi", 8), "hi");
        assert_eq!(truncate("hello", 0), "hello");
        assert_eq!(truncate("hello", 2), "he");
        assert_eq!(pad_to_width("ab", 5), "ab   ");
        assert_eq!(pad_to_width("abcdef", 3), "abcdef");

        let mut snap = sample();
        snap.message = "line one\nline two".to_string();
        let style = StatusStyle {
            max_width: 40,
            ..StatusStyle::default()
        };
        let line = format_status_line(&snap, &style);
        assert!(line.chars().count() <= 40, "line: {line}");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn parse_and_detailed_view_round_trip() {
        assert_eq!(Health::parse(" OK "), Health::Ok);
        assert_eq!(Health::parse("nonsense"), Health::Unknown);
        assert!(Health::Degraded.is_operational());
        assert!(!Health::Down.is_operational());
        assert_eq!(Mode::parse("testnet"), Mode::Testnet);
        assert_eq!(Mode::parse(""), Mode::Idle);

        let detailed = format_status_detailed(&sample(), &StatusStyle::default());
        assert_eq!(detailed.lines().count(), 10);
        assert!(detailed.contains("mode       TESTNET"));
        assert!(detailed.contains("health     OK"));
        // Price precision is honoured within an epsilon-free string check.
        let priced = format_value(Some(1.005), 2);
        let parsed: f64 = priced.parse().expect("numeric output");
        assert!((parsed - 1.0).abs() < 0.01, "parsed: {parsed}");
    }
}
