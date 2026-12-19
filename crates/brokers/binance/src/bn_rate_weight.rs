//! Binance request-weight estimation and budget-window tracking.
//!
//! Pure logic only: no network, no file I/O, no API keys. Callers supply a
//! monotonic millisecond clock (`at_ms`) and ask this module whether a
//! request fits inside the current weight budget window before polling.
//! The defaults are deliberately conservative for klines polling on the
//! Spot testnet (BTCUSDT, 15m): a 60-second window, a modest weight cap,
//! and a reserve kept free for occasional non-polling requests.

/// Default budget window length in milliseconds (one minute).
pub const DEFAULT_WINDOW_MS: u64 = 60_000;
/// Default maximum request weight allowed inside one window.
pub const DEFAULT_MAX_WEIGHT: u32 = 1_200;
/// Default weight held in reserve inside each window.
pub const DEFAULT_RESERVE_WEIGHT: u32 = 100;
/// Largest klines `limit` value the estimator treats as a single page.
pub const MAX_KLINES_LIMIT: u32 = 1_000;

/// A request category whose weight can be estimated without a network call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointKind {
    /// Candlestick (klines) data; weight scales with the requested limit.
    Klines,
    /// Exchange metadata snapshot.
    ExchangeInfo,
    /// Connectivity ping.
    Ping,
    /// Server clock probe.
    ServerTime,
    /// 24-hour ticker statistics for one symbol.
    Ticker24h,
    /// Order-book depth snapshot; weight scales with the requested limit.
    Depth,
    /// Recent trades list.
    RecentTrades,
    /// Caller-supplied weight for endpoints not modelled here.
    Custom(u32),
}

/// Estimates the request weight of a klines call for `limit` candles.
///
/// Tiers follow the documented shape of the klines endpoint: small pages
/// are cheap, large pages cost more. A `limit` of zero is treated as the
/// smallest page rather than an error, so malformed input never panics.
pub fn estimate_klines_weight(limit: u32) -> u32 {
    match limit {
        0..=100 => 1,
        101..=500 => 2,
        501..=1_000 => 5,
        _ => 10,
    }
}

/// Estimates the request weight of a depth snapshot for `limit` levels.
pub fn estimate_depth_weight(limit: u32) -> u32 {
    match limit {
        0..=100 => 5,
        101..=500 => 25,
        501..=1_000 => 50,
        1_001..=5_000 => 100,
        _ => 250,
    }
}

/// Estimates the weight of one request to `endpoint`.
///
/// `limit` only matters for limit-scaled endpoints (klines, depth); it is
/// ignored elsewhere. Passing `None` assumes a mid-sized default page.
pub fn estimate_weight(endpoint: EndpointKind, limit: Option<u32>) -> u32 {
    match endpoint {
        EndpointKind::Klines => estimate_klines_weight(limit.unwrap_or(500)),
        EndpointKind::ExchangeInfo => 20,
        EndpointKind::Ping => 1,
        EndpointKind::ServerTime => 1,
        EndpointKind::Ticker24h => 2,
        EndpointKind::Depth => estimate_depth_weight(limit.unwrap_or(100)),
        EndpointKind::RecentTrades => 25,
        EndpointKind::Custom(weight) => weight,
    }
}

/// Parses a used-weight header value (for example `X-MBX-USED-WEIGHT-1M`).
///
/// Returns `None` for empty, negative, fractional, or otherwise malformed
/// values instead of panicking. Surrounding whitespace is tolerated.
pub fn parse_used_weight_header(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u32>().ok()
}

/// Configuration for a [`BudgetTracker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeightBudgetConfig {
    /// Length of one budget window in milliseconds.
    pub window_ms: u64,
    /// Maximum total weight allowed inside one window.
    pub max_weight: u32,
    /// Weight kept free inside each window for non-polling requests.
    pub reserve_weight: u32,
}

impl Default for WeightBudgetConfig {
    fn default() -> Self {
        Self {
            window_ms: DEFAULT_WINDOW_MS,
            max_weight: DEFAULT_MAX_WEIGHT,
            reserve_weight: DEFAULT_RESERVE_WEIGHT,
        }
    }
}

impl WeightBudgetConfig {
    /// Builds a config, normalizing degenerate values via [`Self::normalized`].
    pub fn new(window_ms: u64, max_weight: u32, reserve_weight: u32) -> Self {
        Self {
            window_ms,
            max_weight,
            reserve_weight,
        }
        .normalized()
    }

    /// Returns a copy with degenerate values clamped to usable ones.
    ///
    /// A zero window becomes one millisecond, a zero cap becomes one, and
    /// the reserve is clamped so at least one unit of weight stays usable.
    pub fn normalized(self) -> Self {
        let max_weight = self.max_weight.max(1);
        Self {
            window_ms: self.window_ms.max(1),
            max_weight,
            reserve_weight: self.reserve_weight.min(max_weight.saturating_sub(1)),
        }
    }

    /// Weight actually available to polling inside one window.
    pub fn effective_limit(self) -> u32 {
        let config = self.normalized();
        config.max_weight.saturating_sub(config.reserve_weight)
    }
}

/// Outcome of asking a [`BudgetTracker`] to admit one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetDecision {
    /// Whether the request may proceed now.
    pub allowed: bool,
    /// Weight that would remain in the window after this decision.
    pub remaining_after: u32,
    /// Milliseconds to wait before retrying; zero when allowed.
    pub retry_after_ms: u64,
    /// Absolute `at_ms` timestamp at which the current window resets.
    pub window_reset_ms: u64,
    /// True when the request can never fit, even in an empty window.
    pub exceeds_capacity: bool,
}

/// Point-in-time view of a budget window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSnapshot {
    /// Start of the current window, or `None` before the first request.
    pub window_start_ms: Option<u64>,
    /// Weight consumed inside the current window.
    pub used_weight: u32,
    /// Weight still available to polling inside the current window.
    pub remaining_weight: u32,
    /// Requests admitted since the tracker was created.
    pub admitted_requests: u64,
    /// Requests refused since the tracker was created.
    pub denied_requests: u64,
}

/// Tracks request weight consumed inside a rolling fixed budget window.
///
/// Windows are aligned to the first request: once `window_ms` has elapsed
/// the window advances by whole multiples, so idle gaps do not accumulate
/// credit. All arithmetic is saturating; out-of-order timestamps (clock
/// skew) are treated as belonging to the current window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetTracker {
    /// Normalized budget configuration.
    pub config: WeightBudgetConfig,
    /// Start of the current window, or `None` before the first request.
    pub window_start_ms: Option<u64>,
    /// Weight consumed inside the current window.
    pub used_weight: u32,
    /// Requests admitted since creation.
    pub admitted_requests: u64,
    /// Requests refused since creation.
    pub denied_requests: u64,
}

impl Default for BudgetTracker {
    fn default() -> Self {
        Self::new(WeightBudgetConfig::default())
    }
}

impl BudgetTracker {
    /// Creates an empty tracker with `config` (normalized on entry).
    pub fn new(config: WeightBudgetConfig) -> Self {
        Self {
            config: config.normalized(),
            window_start_ms: None,
            used_weight: 0,
            admitted_requests: 0,
            denied_requests: 0,
        }
    }

    /// Creates an empty tracker with the default conservative budget.
    pub fn with_defaults() -> Self {
        Self::default()
    }

    /// Advances the window if `at_ms` falls beyond the current one.
    ///
    /// Returns the (possibly new) window start. Calling this with a
    /// timestamp inside the current window, or before it, changes nothing.
    pub fn roll_window(&mut self, at_ms: u64) -> u64 {
        match self.window_start_ms {
            None => {
                self.window_start_ms = Some(at_ms);
                at_ms
            }
            Some(start) => {
                let elapsed = at_ms.saturating_sub(start);
                if elapsed < self.config.window_ms {
                    return start;
                }
                let windows = elapsed / self.config.window_ms;
                let advance = windows.saturating_mul(self.config.window_ms);
                let new_start = start.saturating_add(advance);
                self.window_start_ms = Some(new_start);
                self.used_weight = 0;
                new_start
            }
        }
    }

    /// Absolute timestamp at which the current window resets.
    pub fn window_reset_ms(&self, at_ms: u64) -> u64 {
        let start = self.window_start_ms.unwrap_or(at_ms);
        start.saturating_add(self.config.window_ms)
    }

    /// Weight still available to polling at `at_ms` (rolls the window).
    pub fn remaining_at(&mut self, at_ms: u64) -> u32 {
        self.roll_window(at_ms);
        self.config
            .effective_limit()
            .saturating_sub(self.used_weight)
    }

    /// Weight consumed in the window containing `at_ms` (rolls the window).
    pub fn used_at(&mut self, at_ms: u64) -> u32 {
        self.roll_window(at_ms);
        self.used_weight
    }

    /// Asks permission for a request of `weight` at `at_ms`.
    ///
    /// On success the weight is consumed immediately, so callers must only
    /// call this when they are about to send the request. A zero-weight
    /// request is always admitted and consumes nothing.
    pub fn try_acquire(&mut self, at_ms: u64, weight: u32) -> BudgetDecision {
        let start = self.roll_window(at_ms);
        let reset = start.saturating_add(self.config.window_ms);
        let limit = self.config.effective_limit();
        let remaining = limit.saturating_sub(self.used_weight);
        if weight == 0 {
            self.admitted_requests = self.admitted_requests.saturating_add(1);
            return BudgetDecision {
                allowed: true,
                remaining_after: remaining,
                retry_after_ms: 0,
                window_reset_ms: reset,
                exceeds_capacity: false,
            };
        }
        if weight > limit {
            self.denied_requests = self.denied_requests.saturating_add(1);
            return BudgetDecision {
                allowed: false,
                remaining_after: remaining,
                retry_after_ms: reset.saturating_sub(at_ms),
                window_reset_ms: reset,
                exceeds_capacity: true,
            };
        }
        if weight <= remaining {
            self.used_weight = self.used_weight.saturating_add(weight);
            self.admitted_requests = self.admitted_requests.saturating_add(1);
            return BudgetDecision {
                allowed: true,
                remaining_after: remaining.saturating_sub(weight),
                retry_after_ms: 0,
                window_reset_ms: reset,
                exceeds_capacity: false,
            };
        }
        self.denied_requests = self.denied_requests.saturating_add(1);
        BudgetDecision {
            allowed: false,
            remaining_after: remaining,
            retry_after_ms: reset.saturating_sub(at_ms),
            window_reset_ms: reset,
            exceeds_capacity: false,
        }
    }

    /// Convenience wrapper: estimates `endpoint` weight, then acquires it.
    pub fn try_acquire_endpoint(
        &mut self,
        at_ms: u64,
        endpoint: EndpointKind,
        limit: Option<u32>,
    ) -> BudgetDecision {
        self.try_acquire(at_ms, estimate_weight(endpoint, limit))
    }

    /// Records weight consumed outside this tracker (already sent).
    ///
    /// Used to reconcile with server-reported usage; saturates at the cap
    /// rather than overflowing, and never counts as an admitted request.
    pub fn record_observed(&mut self, at_ms: u64, weight: u32) {
        self.roll_window(at_ms);
        self.used_weight = self
            .used_weight
            .saturating_add(weight)
            .min(self.config.max_weight);
    }

    /// Reconciles local usage with a server-reported used-weight value.
    ///
    /// The tracker keeps the larger of the two figures, since the server
    /// may also count requests this process did not make.
    pub fn sync_observed_total(&mut self, at_ms: u64, observed_used: u32) {
        self.roll_window(at_ms);
        self.used_weight = self
            .used_weight
            .max(observed_used)
            .min(self.config.max_weight);
    }

    /// Snapshot of the window containing `at_ms` (rolls the window).
    pub fn snapshot_at(&mut self, at_ms: u64) -> WindowSnapshot {
        self.roll_window(at_ms);
        WindowSnapshot {
            window_start_ms: self.window_start_ms,
            used_weight: self.used_weight,
            remaining_weight: self
                .config
                .effective_limit()
                .saturating_sub(self.used_weight),
            admitted_requests: self.admitted_requests,
            denied_requests: self.denied_requests,
        }
    }

    /// Clears all usage and counters, as if newly created.
    pub fn reset(&mut self) {
        self.window_start_ms = None;
        self.used_weight = 0;
        self.admitted_requests = 0;
        self.denied_requests = 0;
    }
}

/// Number of polls that fit in `window_ms` at one poll per `interval_ms`.
///
/// A zero interval is treated as unbounded polling and returns
/// `u64::MAX`, so downstream weight estimates saturate instead of
/// silently reporting a safe-looking zero.
pub fn polls_per_window(window_ms: u64, interval_ms: u64) -> u64 {
    if interval_ms == 0 {
        return u64::MAX;
    }
    window_ms.div_ceil(interval_ms)
}

/// Estimated weight consumed per window by steady polling.
///
/// Saturates at `u64::MAX` for pathological inputs (zero interval, huge
/// per-poll weight) instead of wrapping.
pub fn polling_weight_per_window(window_ms: u64, interval_ms: u64, weight_per_poll: u32) -> u64 {
    polls_per_window(window_ms, interval_ms).saturating_mul(u64::from(weight_per_poll))
}

/// Whether steady polling at `interval_ms` fits inside `config`'s budget.
pub fn polling_fits_budget(
    config: WeightBudgetConfig,
    interval_ms: u64,
    weight_per_poll: u32,
) -> bool {
    let config = config.normalized();
    let needed = polling_weight_per_window(config.window_ms, interval_ms, weight_per_poll);
    needed <= u64::from(config.effective_limit())
}

/// Smallest polling interval that keeps steady polling inside the budget.
///
/// Returns `None` when even a single poll exceeds the effective limit, so
/// no interval can make the plan fit; the caller must shrink the request.
pub fn suggest_min_interval_ms(config: WeightBudgetConfig, weight_per_poll: u32) -> Option<u64> {
    let config = config.normalized();
    if weight_per_poll == 0 {
        return Some(0);
    }
    let polls_allowed = config.effective_limit() / weight_per_poll;
    if polls_allowed == 0 {
        return None;
    }
    Some(config.window_ms.div_ceil(u64::from(polls_allowed)))
}

/// Deterministic backoff after a denial: the window wait plus growth.
///
/// `attempt` counts consecutive denials starting at zero. The extra delay
/// doubles per attempt and is capped at one extra window, so a stuck
/// poller backs off without drifting arbitrarily far from the schedule.
pub fn backoff_ms(retry_after_ms: u64, attempt: u32, window_ms: u64) -> u64 {
    let cap = window_ms.max(1);
    let shift = attempt.min(20);
    let extra = 250_u64.checked_shl(shift).unwrap_or(u64::MAX).min(cap);
    retry_after_ms.saturating_add(extra)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn klines_weight_tiers_hit_boundaries() {
        assert_eq!(estimate_klines_weight(0), 1);
        assert_eq!(estimate_klines_weight(100), 1);
        assert_eq!(estimate_klines_weight(101), 2);
        assert_eq!(estimate_klines_weight(500), 2);
        assert_eq!(estimate_klines_weight(501), 5);
        assert_eq!(estimate_klines_weight(1_000), 5);
        assert_eq!(estimate_klines_weight(u32::MAX), 10);
    }

    #[test]
    fn endpoint_weights_use_limit_only_where_relevant() {
        assert_eq!(estimate_weight(EndpointKind::Klines, Some(100)), 1);
        assert_eq!(estimate_weight(EndpointKind::Klines, None), 2);
        assert_eq!(estimate_weight(EndpointKind::Ping, Some(9_999)), 1);
        assert_eq!(estimate_weight(EndpointKind::Depth, Some(5_000)), 100);
        assert_eq!(estimate_weight(EndpointKind::Custom(7), None), 7);
    }

    #[test]
    fn header_parsing_rejects_malformed_values() {
        assert_eq!(parse_used_weight_header("42"), Some(42));
        assert_eq!(parse_used_weight_header("  1200 "), Some(1_200));
        assert_eq!(parse_used_weight_header(""), None);
        assert_eq!(parse_used_weight_header("-5"), None);
        assert_eq!(parse_used_weight_header("1.5"), None);
        assert_eq!(parse_used_weight_header("soon"), None);
    }

    #[test]
    fn config_normalization_clamps_degenerate_values() {
        let config = WeightBudgetConfig::new(0, 0, 50);
        assert_eq!(config.window_ms, 1);
        assert_eq!(config.max_weight, 1);
        assert_eq!(config.effective_limit(), 1);
        let reserved = WeightBudgetConfig::new(60_000, 100, 100);
        assert_eq!(reserved.effective_limit(), 1);
    }

    #[test]
    fn acquire_consumes_until_budget_is_exhausted() {
        let mut tracker = BudgetTracker::new(WeightBudgetConfig::new(60_000, 10, 2));
        let first = tracker.try_acquire(1_000, 5);
        assert!(first.allowed);
        assert_eq!(first.remaining_after, 3);
        let second = tracker.try_acquire(2_000, 3);
        assert!(second.allowed);
        assert_eq!(second.remaining_after, 0);
        let denied = tracker.try_acquire(3_000, 1);
        assert!(!denied.allowed);
        assert!(!denied.exceeds_capacity);
        assert_eq!(denied.retry_after_ms, 58_000);
        assert_eq!(denied.window_reset_ms, 61_000);
        assert_eq!(tracker.admitted_requests, 2);
        assert_eq!(tracker.denied_requests, 1);
    }

    #[test]
    fn window_rolls_forward_by_whole_multiples() {
        let mut tracker = BudgetTracker::new(WeightBudgetConfig::new(60_000, 10, 0));
        assert!(tracker.try_acquire(0, 10).allowed);
        assert!(!tracker.try_acquire(59_999, 1).allowed);
        let after_gap = tracker.try_acquire(185_000, 4);
        assert!(after_gap.allowed);
        assert_eq!(tracker.window_start_ms, Some(180_000));
        assert_eq!(tracker.used_at(185_000), 4);
        assert_eq!(tracker.remaining_at(185_000), 6);
    }

    #[test]
    fn oversized_and_zero_weight_requests_are_handled() {
        let mut tracker = BudgetTracker::new(WeightBudgetConfig::new(60_000, 10, 0));
        let oversized = tracker.try_acquire(0, 11);
        assert!(!oversized.allowed);
        assert!(oversized.exceeds_capacity);
        let free = tracker.try_acquire(0, 0);
        assert!(free.allowed);
        assert_eq!(free.remaining_after, 10);
        assert_eq!(tracker.used_at(0), 0);
    }

    #[test]
    fn clock_skew_stays_in_current_window() {
        let mut tracker = BudgetTracker::new(WeightBudgetConfig::new(60_000, 10, 0));
        assert!(tracker.try_acquire(100_000, 6).allowed);
        let skewed = tracker.try_acquire(50_000, 4);
        assert!(skewed.allowed);
        assert_eq!(tracker.window_start_ms, Some(100_000));
        assert_eq!(tracker.used_at(50_000), 10);
    }

    #[test]
    fn observed_usage_reconciles_without_overflow() {
        let mut tracker = BudgetTracker::new(WeightBudgetConfig::new(60_000, 100, 10));
        assert!(tracker.try_acquire(0, 10).allowed);
        tracker.sync_observed_total(1_000, 40);
        assert_eq!(tracker.used_at(1_000), 40);
        tracker.sync_observed_total(2_000, 5);
        assert_eq!(tracker.used_at(2_000), 40);
        tracker.record_observed(3_000, u32::MAX);
        assert_eq!(tracker.used_at(3_000), 100);
        assert_eq!(tracker.remaining_at(3_000), 0);
    }

    #[test]
    fn polling_estimates_and_interval_suggestion_agree() {
        let config = WeightBudgetConfig::new(60_000, 1_200, 200);
        assert_eq!(polls_per_window(60_000, 15_000), 4);
        assert_eq!(polls_per_window(60_000, 7_000), 9);
        assert_eq!(polling_weight_per_window(60_000, 1_000, 2), 120);
        assert!(polling_fits_budget(config, 1_000, 2));
        assert!(!polling_fits_budget(config, 10, 2));
        assert_eq!(suggest_min_interval_ms(config, 2), Some(120));
        assert_eq!(suggest_min_interval_ms(config, 2_000), None);
        assert_eq!(suggest_min_interval_ms(config, 0), Some(0));
        assert_eq!(polling_weight_per_window(60_000, 0, 2), u64::MAX);
    }

    #[test]
    fn klines_polling_for_15m_candles_fits_default_budget() {
        let mut tracker = BudgetTracker::with_defaults();
        let decision = tracker.try_acquire_endpoint(0, EndpointKind::Klines, Some(100));
        assert!(decision.allowed);
        assert_eq!(decision.remaining_after, 1_099);
        let snapshot = tracker.snapshot_at(0);
        assert_eq!(snapshot.used_weight, 1);
        assert_eq!(snapshot.admitted_requests, 1);
        tracker.reset();
        assert_eq!(tracker.snapshot_at(0).used_weight, 0);
    }

    #[test]
    fn backoff_grows_then_caps_at_one_window() {
        assert_eq!(backoff_ms(1_000, 0, 60_000), 1_250);
        assert_eq!(backoff_ms(1_000, 1, 60_000), 1_500);
        assert_eq!(backoff_ms(1_000, 30, 60_000), 61_000);
        assert_eq!(backoff_ms(u64::MAX, 3, 60_000), u64::MAX);
    }
}
