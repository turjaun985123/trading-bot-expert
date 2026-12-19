//! Safe default configuration values for Trading Bot Expert.
//!
//! The defaults in this module are deliberately conservative: paper/testnet
//! operation only, no API keys, no live endpoints, small position sizing,
//! bounded risk per trade, and rate limits well below exchange ceilings.
//! Nothing here enables live trading, and there is intentionally no live
//! trading mode variant. Callers may tighten these values freely; loosening
//! them past the documented ceilings is rejected by [`SafeDefaults::validate`]
//! or pulled back by [`SafeDefaults::clamped`].
//!
//! This module is market-agnostic and standalone: it uses only `std`, holds
//! no credentials, and performs no network or file I/O.

/// Binance Spot testnet REST base URL. The only Binance URL in this module.
pub const TESTNET_BASE_URL: &str = "https://testnet.binance.vision";

/// Default trading symbol used for examples and paper runs.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Default fraction of equity risked on a single trade (1%).
pub const DEFAULT_RISK_PER_TRADE_FRACTION: f64 = 0.01;

/// Hard ceiling for risk per trade (2% of equity). Never exceed this.
pub const MAX_RISK_PER_TRADE_FRACTION: f64 = 0.02;

/// Default maximum fraction of equity in one position (10%).
pub const DEFAULT_MAX_POSITION_FRACTION: f64 = 0.10;

/// Hard ceiling for a single position (25% of equity).
pub const MAX_POSITION_FRACTION: f64 = 0.25;

/// Default daily loss limit as a fraction of equity (3%); trading halts past it.
pub const DEFAULT_DAILY_LOSS_LIMIT_FRACTION: f64 = 0.03;

/// Hard ceiling for the daily loss limit (5% of equity).
pub const MAX_DAILY_LOSS_LIMIT_FRACTION: f64 = 0.05;

/// Default maximum number of concurrently open positions.
pub const DEFAULT_MAX_OPEN_POSITIONS: u32 = 3;

/// Hard ceiling for concurrently open positions.
pub const MAX_OPEN_POSITIONS: u32 = 10;

/// Default maximum orders submitted per minute.
pub const DEFAULT_MAX_ORDERS_PER_MINUTE: u32 = 10;

/// Hard ceiling for orders per minute, far below exchange rate limits.
pub const MAX_ORDERS_PER_MINUTE: u32 = 60;

/// Default request timeout in milliseconds.
pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 5_000;

/// Minimum sane request timeout in milliseconds.
pub const MIN_REQUEST_TIMEOUT_MS: u64 = 500;

/// Maximum request timeout in milliseconds; a hung request must not stall.
pub const MAX_REQUEST_TIMEOUT_MS: u64 = 30_000;

/// Default delay between polling cycles in milliseconds.
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 1_000;

/// Minimum polling interval in milliseconds, to avoid hammering an API.
pub const MIN_POLL_INTERVAL_MS: u64 = 250;

/// Default maximum reconnect attempts before giving up and halting.
pub const DEFAULT_MAX_RECONNECT_ATTEMPTS: u32 = 5;

/// Hard ceiling for reconnect attempts.
pub const MAX_RECONNECT_ATTEMPTS: u32 = 20;

/// Default slippage tolerance as a fraction of price (0.1%).
pub const DEFAULT_SLIPPAGE_TOLERANCE_FRACTION: f64 = 0.001;

/// Hard ceiling for slippage tolerance (1% of price).
pub const MAX_SLIPPAGE_TOLERANCE_FRACTION: f64 = 0.01;

/// Default starting paper balance, in quote currency units.
pub const DEFAULT_PAPER_BALANCE: f64 = 10_000.0;

/// Operating mode. There is deliberately no live variant: adding one is a
/// separate, explicitly approved decision, not a configuration change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradingMode {
    /// Simulated fills only; no orders leave the process.
    Paper,
    /// Orders go to a testnet venue (for Binance, [`TESTNET_BASE_URL`]).
    Testnet,
}

impl TradingMode {
    /// Returns `true` when orders may leave the process (testnet only).
    pub fn sends_orders(self) -> bool {
        matches!(self, TradingMode::Testnet)
    }

    /// Short stable label for logs and config files.
    pub fn as_str(self) -> &'static str {
        match self {
            TradingMode::Paper => "paper",
            TradingMode::Testnet => "testnet",
        }
    }

    /// Parses a mode label. Unknown labels, including `"live"`, are rejected.
    pub fn parse(label: &str) -> Option<TradingMode> {
        match label.trim().to_ascii_lowercase().as_str() {
            "paper" => Some(TradingMode::Paper),
            "testnet" => Some(TradingMode::Testnet),
            _ => None,
        }
    }
}

/// Log verbosity. The default avoids logging anything sensitive at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LogLevel {
    /// Errors only.
    Error,
    /// Warnings and errors.
    Warn,
    /// Normal operational messages.
    Info,
    /// Verbose diagnostics. Never log credentials at any level.
    Debug,
}

impl LogLevel {
    /// Short stable label for logs and config files.
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
        }
    }

    /// Parses a log-level label, case-insensitively.
    pub fn parse(label: &str) -> Option<LogLevel> {
        match label.trim().to_ascii_lowercase().as_str() {
            "error" => Some(LogLevel::Error),
            "warn" => Some(LogLevel::Warn),
            "info" => Some(LogLevel::Info),
            "debug" => Some(LogLevel::Debug),
            _ => None,
        }
    }
}

/// A single reason a configuration is outside the safe envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConfigIssue {
    /// Symbol was empty or contained unsupported characters.
    InvalidSymbol,
    /// Risk per trade was non-finite, non-positive, or above the ceiling.
    RiskPerTradeOutOfRange,
    /// Maximum position fraction was outside its safe range.
    MaxPositionOutOfRange,
    /// Daily loss limit was outside its safe range.
    DailyLossLimitOutOfRange,
    /// Open-position cap was zero or above the ceiling.
    MaxOpenPositionsOutOfRange,
    /// Order-rate cap was zero or above the ceiling.
    MaxOrdersPerMinuteOutOfRange,
    /// Request timeout was outside its safe range.
    RequestTimeoutOutOfRange,
    /// Poll interval was below the minimum.
    PollIntervalTooSmall,
    /// Reconnect cap was above the ceiling.
    MaxReconnectAttemptsOutOfRange,
    /// Slippage tolerance was outside its safe range.
    SlippageToleranceOutOfRange,
    /// Paper balance was non-finite or non-positive.
    PaperBalanceOutOfRange,
}

impl ConfigIssue {
    /// Human-readable explanation, safe to show to the user.
    pub fn message(self) -> &'static str {
        match self {
            ConfigIssue::InvalidSymbol => "symbol must be non-empty alphanumeric",
            ConfigIssue::RiskPerTradeOutOfRange => "risk per trade must be in (0, 0.02]",
            ConfigIssue::MaxPositionOutOfRange => "max position must be in (0, 0.25]",
            ConfigIssue::DailyLossLimitOutOfRange => "daily loss limit must be in (0, 0.05]",
            ConfigIssue::MaxOpenPositionsOutOfRange => "max open positions must be in 1..=10",
            ConfigIssue::MaxOrdersPerMinuteOutOfRange => "max orders/minute must be in 1..=60",
            ConfigIssue::RequestTimeoutOutOfRange => "request timeout must be 500..=30000 ms",
            ConfigIssue::PollIntervalTooSmall => "poll interval must be at least 250 ms",
            ConfigIssue::MaxReconnectAttemptsOutOfRange => "reconnect attempts must be <= 20",
            ConfigIssue::SlippageToleranceOutOfRange => "slippage tolerance must be in [0, 0.01]",
            ConfigIssue::PaperBalanceOutOfRange => "paper balance must be finite and positive",
        }
    }
}

/// Conservative default configuration for the whole application.
///
/// Construct with [`SafeDefaults::new`] (or `Default`), adjust fields, then
/// call [`SafeDefaults::validate`] before use. No field holds a credential.
#[derive(Debug, Clone, PartialEq)]
pub struct SafeDefaults {
    /// Operating mode; defaults to paper.
    pub mode: TradingMode,
    /// Default symbol, e.g. `"BTCUSDT"`.
    pub symbol: String,
    /// Fraction of equity risked per trade.
    pub risk_per_trade_fraction: f64,
    /// Maximum fraction of equity held in one position.
    pub max_position_fraction: f64,
    /// Daily loss fraction at which trading halts for the day.
    pub daily_loss_limit_fraction: f64,
    /// Maximum concurrently open positions.
    pub max_open_positions: u32,
    /// Maximum orders submitted per minute.
    pub max_orders_per_minute: u32,
    /// Per-request timeout in milliseconds.
    pub request_timeout_ms: u64,
    /// Delay between polling cycles in milliseconds.
    pub poll_interval_ms: u64,
    /// Maximum reconnect attempts before halting.
    pub max_reconnect_attempts: u32,
    /// Slippage tolerance as a fraction of price.
    pub slippage_tolerance_fraction: f64,
    /// Starting paper balance in quote currency units.
    pub paper_balance: f64,
    /// Log verbosity.
    pub log_level: LogLevel,
    /// Whether a kill switch starts engaged. Defaults to `false` in paper
    /// mode; callers should engage it on any doubt.
    pub kill_switch_engaged: bool,
}

impl Default for SafeDefaults {
    fn default() -> SafeDefaults {
        SafeDefaults::new()
    }
}

impl SafeDefaults {
    /// The safe defaults: paper mode, small risk, bounded rates.
    pub fn new() -> SafeDefaults {
        SafeDefaults {
            mode: TradingMode::Paper,
            symbol: DEFAULT_SYMBOL.to_string(),
            risk_per_trade_fraction: DEFAULT_RISK_PER_TRADE_FRACTION,
            max_position_fraction: DEFAULT_MAX_POSITION_FRACTION,
            daily_loss_limit_fraction: DEFAULT_DAILY_LOSS_LIMIT_FRACTION,
            max_open_positions: DEFAULT_MAX_OPEN_POSITIONS,
            max_orders_per_minute: DEFAULT_MAX_ORDERS_PER_MINUTE,
            request_timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
            poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
            max_reconnect_attempts: DEFAULT_MAX_RECONNECT_ATTEMPTS,
            slippage_tolerance_fraction: DEFAULT_SLIPPAGE_TOLERANCE_FRACTION,
            paper_balance: DEFAULT_PAPER_BALANCE,
            log_level: LogLevel::Info,
            kill_switch_engaged: false,
        }
    }

    /// Base URL for the configured mode, if any orders leave the process.
    /// Paper mode returns `None`; testnet returns [`TESTNET_BASE_URL`].
    pub fn base_url(&self) -> Option<&'static str> {
        match self.mode {
            TradingMode::Paper => None,
            TradingMode::Testnet => Some(TESTNET_BASE_URL),
        }
    }

    /// `true` when new orders are permitted by mode and kill switch.
    /// Configuration validity is separate; see [`SafeDefaults::validate`].
    pub fn orders_permitted(&self) -> bool {
        !self.kill_switch_engaged
    }

    /// Collects every issue with this configuration; empty means safe.
    pub fn issues(&self) -> Vec<ConfigIssue> {
        let mut issues = Vec::new();
        if !is_valid_symbol(&self.symbol) {
            issues.push(ConfigIssue::InvalidSymbol);
        }
        if !fraction_in(self.risk_per_trade_fraction, MAX_RISK_PER_TRADE_FRACTION) {
            issues.push(ConfigIssue::RiskPerTradeOutOfRange);
        }
        if !fraction_in(self.max_position_fraction, MAX_POSITION_FRACTION) {
            issues.push(ConfigIssue::MaxPositionOutOfRange);
        }
        if !fraction_in(
            self.daily_loss_limit_fraction,
            MAX_DAILY_LOSS_LIMIT_FRACTION,
        ) {
            issues.push(ConfigIssue::DailyLossLimitOutOfRange);
        }
        if self.max_open_positions == 0 || self.max_open_positions > MAX_OPEN_POSITIONS {
            issues.push(ConfigIssue::MaxOpenPositionsOutOfRange);
        }
        if self.max_orders_per_minute == 0 || self.max_orders_per_minute > MAX_ORDERS_PER_MINUTE {
            issues.push(ConfigIssue::MaxOrdersPerMinuteOutOfRange);
        }
        if !(MIN_REQUEST_TIMEOUT_MS..=MAX_REQUEST_TIMEOUT_MS).contains(&self.request_timeout_ms) {
            issues.push(ConfigIssue::RequestTimeoutOutOfRange);
        }
        if self.poll_interval_ms < MIN_POLL_INTERVAL_MS {
            issues.push(ConfigIssue::PollIntervalTooSmall);
        }
        if self.max_reconnect_attempts > MAX_RECONNECT_ATTEMPTS {
            issues.push(ConfigIssue::MaxReconnectAttemptsOutOfRange);
        }
        let slippage = self.slippage_tolerance_fraction;
        if !slippage.is_finite() || !(0.0..=MAX_SLIPPAGE_TOLERANCE_FRACTION).contains(&slippage) {
            issues.push(ConfigIssue::SlippageToleranceOutOfRange);
        }
        if !self.paper_balance.is_finite() || self.paper_balance <= 0.0 {
            issues.push(ConfigIssue::PaperBalanceOutOfRange);
        }
        issues
    }

    /// `Ok(())` when safe, otherwise the full list of issues.
    pub fn validate(&self) -> Result<(), Vec<ConfigIssue>> {
        let issues = self.issues();
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }

    /// Returns a copy with every numeric field pulled into its safe range.
    /// Non-finite fractions fall back to their defaults; an invalid symbol
    /// falls back to [`DEFAULT_SYMBOL`]. Mode and kill switch are untouched.
    pub fn clamped(&self) -> SafeDefaults {
        SafeDefaults {
            mode: self.mode,
            symbol: if is_valid_symbol(&self.symbol) {
                self.symbol.clone()
            } else {
                DEFAULT_SYMBOL.to_string()
            },
            risk_per_trade_fraction: clamp_fraction(
                self.risk_per_trade_fraction,
                DEFAULT_RISK_PER_TRADE_FRACTION,
                MAX_RISK_PER_TRADE_FRACTION,
            ),
            max_position_fraction: clamp_fraction(
                self.max_position_fraction,
                DEFAULT_MAX_POSITION_FRACTION,
                MAX_POSITION_FRACTION,
            ),
            daily_loss_limit_fraction: clamp_fraction(
                self.daily_loss_limit_fraction,
                DEFAULT_DAILY_LOSS_LIMIT_FRACTION,
                MAX_DAILY_LOSS_LIMIT_FRACTION,
            ),
            max_open_positions: self.max_open_positions.clamp(1, MAX_OPEN_POSITIONS),
            max_orders_per_minute: self.max_orders_per_minute.clamp(1, MAX_ORDERS_PER_MINUTE),
            request_timeout_ms: self
                .request_timeout_ms
                .clamp(MIN_REQUEST_TIMEOUT_MS, MAX_REQUEST_TIMEOUT_MS),
            poll_interval_ms: self.poll_interval_ms.max(MIN_POLL_INTERVAL_MS),
            max_reconnect_attempts: self.max_reconnect_attempts.min(MAX_RECONNECT_ATTEMPTS),
            slippage_tolerance_fraction: clamp_slippage(self.slippage_tolerance_fraction),
            paper_balance: if self.paper_balance.is_finite() && self.paper_balance > 0.0 {
                self.paper_balance
            } else {
                DEFAULT_PAPER_BALANCE
            },
            log_level: self.log_level,
            kill_switch_engaged: self.kill_switch_engaged,
        }
    }

    /// Worst-case daily loss in currency units for a given equity, using the
    /// daily loss limit. Returns `None` for non-finite or negative equity,
    /// or if the multiplication overflows to a non-finite value.
    pub fn daily_loss_budget(&self, equity: f64) -> Option<f64> {
        if !equity.is_finite() || equity < 0.0 {
            return None;
        }
        let budget = equity * self.daily_loss_limit_fraction;
        if budget.is_finite() {
            Some(budget)
        } else {
            None
        }
    }

    /// Risk budget in currency units for one trade at a given equity.
    /// Returns `None` for non-finite or negative equity, or on overflow.
    pub fn per_trade_risk_budget(&self, equity: f64) -> Option<f64> {
        if !equity.is_finite() || equity < 0.0 {
            return None;
        }
        let budget = equity * self.risk_per_trade_fraction;
        if budget.is_finite() {
            Some(budget)
        } else {
            None
        }
    }

    /// Total polling wait in milliseconds for `cycles` cycles, checked.
    /// Returns `None` on overflow instead of wrapping.
    pub fn total_poll_wait_ms(&self, cycles: u64) -> Option<u64> {
        self.poll_interval_ms.checked_mul(cycles)
    }

    /// One-line-per-field summary for logs. Contains no credentials.
    pub fn summary_lines(&self) -> Vec<String> {
        vec![
            format!("mode={}", self.mode.as_str()),
            format!("symbol={}", self.symbol),
            format!("risk_per_trade={:.4}", self.risk_per_trade_fraction),
            format!("max_position={:.4}", self.max_position_fraction),
            format!("daily_loss_limit={:.4}", self.daily_loss_limit_fraction),
            format!("max_open_positions={}", self.max_open_positions),
            format!("max_orders_per_minute={}", self.max_orders_per_minute),
            format!("request_timeout_ms={}", self.request_timeout_ms),
            format!("poll_interval_ms={}", self.poll_interval_ms),
            format!("log_level={}", self.log_level.as_str()),
            format!("kill_switch_engaged={}", self.kill_switch_engaged),
        ]
    }
}

/// `true` for a non-empty symbol of ASCII letters/digits, at most 20 chars.
pub fn is_valid_symbol(symbol: &str) -> bool {
    !symbol.is_empty() && symbol.len() <= 20 && symbol.chars().all(|c| c.is_ascii_alphanumeric())
}

/// `true` when `value` is finite and in `(0, ceiling]`.
pub fn fraction_in(value: f64, ceiling: f64) -> bool {
    value.is_finite() && value > 0.0 && value <= ceiling
}

/// Clamps a fraction into `(0, ceiling]`, using `fallback` when non-finite
/// or non-positive. Assumes `fallback` itself is within the range.
pub fn clamp_fraction(value: f64, fallback: f64, ceiling: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        fallback
    } else if value > ceiling {
        ceiling
    } else {
        value
    }
}

/// Clamps slippage tolerance into `[0, MAX_SLIPPAGE_TOLERANCE_FRACTION]`,
/// using the default when the input is non-finite.
pub fn clamp_slippage(value: f64) -> f64 {
    if !value.is_finite() {
        DEFAULT_SLIPPAGE_TOLERANCE_FRACTION
    } else {
        value.clamp(0.0, MAX_SLIPPAGE_TOLERANCE_FRACTION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-12
    }

    #[test]
    fn defaults_are_paper_and_valid() {
        let cfg = SafeDefaults::new();
        assert_eq!(cfg.mode, TradingMode::Paper);
        assert_eq!(cfg.base_url(), None);
        assert!(cfg.orders_permitted());
        assert!(cfg.validate().is_ok());
        assert!(cfg.issues().is_empty());
        assert!(close(cfg.risk_per_trade_fraction, 0.01));
        assert_eq!(SafeDefaults::default(), cfg);
    }

    #[test]
    fn live_mode_is_rejected_and_testnet_uses_testnet_url() {
        assert_eq!(TradingMode::parse("live"), None);
        assert_eq!(TradingMode::parse(""), None);
        assert_eq!(TradingMode::parse(" TestNet "), Some(TradingMode::Testnet));
        assert_eq!(TradingMode::parse("paper"), Some(TradingMode::Paper));
        let mut cfg = SafeDefaults::new();
        cfg.mode = TradingMode::Testnet;
        assert_eq!(cfg.base_url(), Some("https://testnet.binance.vision"));
        assert!(cfg.mode.sends_orders());
        assert!(!TradingMode::Paper.sends_orders());
    }

    #[test]
    fn unsafe_values_are_reported_and_clamped() {
        let mut cfg = SafeDefaults::new();
        cfg.symbol = "BTC/USDT!".to_string();
        cfg.risk_per_trade_fraction = 0.50;
        cfg.max_open_positions = 0;
        cfg.poll_interval_ms = 1;
        cfg.paper_balance = f64::NAN;
        let issues = cfg.issues();
        assert!(issues.contains(&ConfigIssue::InvalidSymbol));
        assert!(issues.contains(&ConfigIssue::RiskPerTradeOutOfRange));
        assert!(issues.contains(&ConfigIssue::MaxOpenPositionsOutOfRange));
        assert!(issues.contains(&ConfigIssue::PollIntervalTooSmall));
        assert!(issues.contains(&ConfigIssue::PaperBalanceOutOfRange));
        assert!(cfg.validate().is_err());

        let fixed = cfg.clamped();
        assert!(fixed.validate().is_ok());
        assert_eq!(fixed.symbol, DEFAULT_SYMBOL);
        assert!(close(
            fixed.risk_per_trade_fraction,
            MAX_RISK_PER_TRADE_FRACTION
        ));
        assert_eq!(fixed.max_open_positions, 1);
        assert_eq!(fixed.poll_interval_ms, MIN_POLL_INTERVAL_MS);
        assert!(close(fixed.paper_balance, DEFAULT_PAPER_BALANCE));
    }

    #[test]
    fn budgets_and_checked_arithmetic_handle_bad_inputs() {
        let cfg = SafeDefaults::new();
        let daily = cfg.daily_loss_budget(10_000.0).unwrap_or(0.0);
        assert!(close(daily, 300.0));
        let per_trade = cfg.per_trade_risk_budget(10_000.0).unwrap_or(0.0);
        assert!(close(per_trade, 100.0));
        assert_eq!(cfg.daily_loss_budget(-1.0), None);
        assert_eq!(cfg.daily_loss_budget(f64::NAN), None);
        assert_eq!(cfg.per_trade_risk_budget(f64::INFINITY), None);
        assert_eq!(cfg.total_poll_wait_ms(3), Some(3_000));
        assert_eq!(cfg.total_poll_wait_ms(u64::MAX), None);
        assert_eq!(cfg.total_poll_wait_ms(0), Some(0));
    }

    #[test]
    fn helpers_and_summary_are_stable() {
        assert!(is_valid_symbol("ETHUSDT"));
        assert!(!is_valid_symbol(""));
        assert!(!is_valid_symbol("eth-usdt"));
        assert!(!is_valid_symbol(&"A".repeat(21)));
        assert!(fraction_in(0.01, 0.02));
        assert!(!fraction_in(0.0, 0.02));
        assert!(!fraction_in(f64::NAN, 0.02));
        assert!(close(clamp_slippage(-1.0), 0.0));
        assert!(close(clamp_slippage(f64::NAN), 0.001));
        assert_eq!(LogLevel::parse("WARN"), Some(LogLevel::Warn));
        assert_eq!(LogLevel::parse("trace"), None);
        let lines = SafeDefaults::new().summary_lines();
        assert!(lines.iter().any(|line| line == "mode=paper"));
        assert!(lines.iter().any(|line| line == "symbol=BTCUSDT"));
        for issue in [
            ConfigIssue::InvalidSymbol,
            ConfigIssue::PollIntervalTooSmall,
        ] {
            assert!(!issue.message().is_empty());
        }
    }
}
