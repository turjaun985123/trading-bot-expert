//! Binance rate-limit weight budget tracking (Spot testnet, offline logic).
//!
//! Binance meters REST traffic with several concurrent budgets: request
//! weight per minute, raw requests per interval, and orders per short and
//! daily windows. Each endpoint costs a number of weight points, responses
//! report usage through `X-MBX-USED-WEIGHT-1M`-style headers, HTTP 429
//! means "slow down" and HTTP 418 means the IP is temporarily banned.
//!
//! This module is a pure, clock-injected budget tracker: callers pass the
//! current time in milliseconds, ask whether a call of a given cost fits,
//! and record usage. It performs no network I/O, holds no credentials, and
//! makes no claim about live limits; the defaults mirror commonly published
//! Spot testnet values and every limit is configurable by the caller.

/// The kind of budget a rule or usage entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateLimitKind {
    /// Weighted request budget (`REQUEST_WEIGHT`).
    RequestWeight,
    /// Unweighted raw request count (`RAW_REQUESTS`).
    RawRequests,
    /// Order placement count (`ORDERS`).
    Orders,
}

/// The interval unit of a rate-limit rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateLimitInterval {
    /// One second.
    Second,
    /// One minute.
    Minute,
    /// One day.
    Day,
}

impl RateLimitInterval {
    /// Length of one interval unit in milliseconds.
    pub fn millis(self) -> u64 {
        match self {
            RateLimitInterval::Second => 1_000,
            RateLimitInterval::Minute => 60_000,
            RateLimitInterval::Day => 86_400_000,
        }
    }
}

/// One rate-limit rule, e.g. 6,000 weight points per 1 minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RateLimitRule {
    /// Which budget this rule constrains.
    pub kind: RateLimitKind,
    /// Interval unit of the rolling window.
    pub interval: RateLimitInterval,
    /// Number of interval units in the window (at least 1 to be useful).
    pub interval_num: u32,
    /// Maximum total cost allowed inside one window.
    pub limit: u32,
}

impl RateLimitRule {
    /// Creates a rule. A zero `interval_num` is treated as 1 by
    /// [`RateLimitRule::window_ms`] so degenerate input cannot divide by
    /// zero or create an instantly-expiring window.
    pub fn new(
        kind: RateLimitKind,
        interval: RateLimitInterval,
        interval_num: u32,
        limit: u32,
    ) -> Self {
        RateLimitRule {
            kind,
            interval,
            interval_num,
            limit,
        }
    }

    /// Rolling window length in milliseconds, saturating on overflow.
    pub fn window_ms(&self) -> u64 {
        let units = u64::from(self.interval_num.max(1));
        self.interval.millis().saturating_mul(units)
    }
}

/// A single recorded consumption of budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UsageEntry {
    /// Which budget was consumed.
    pub kind: RateLimitKind,
    /// Cost charged against that budget.
    pub cost: u32,
    /// Caller-supplied timestamp in milliseconds.
    pub at_ms: u64,
}

/// Outcome of asking the tracker for permission to spend budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateDecision {
    /// The cost fits; it has been recorded. `remaining` is the smallest
    /// headroom left across all matching rules after this spend.
    Allowed {
        /// Headroom left in the tightest matching rule.
        remaining: u32,
    },
    /// The cost does not fit right now; nothing was recorded.
    Denied {
        /// Milliseconds to wait before retrying the same cost.
        retry_after_ms: u64,
        /// True when the cost alone exceeds a rule limit and can never fit.
        exceeds_limit: bool,
    },
}

impl RateDecision {
    /// True when the spend was allowed and recorded.
    pub fn is_allowed(&self) -> bool {
        matches!(self, RateDecision::Allowed { .. })
    }
}

/// Rolling-window budget tracker over a set of [`RateLimitRule`]s.
///
/// Entries are kept in insertion order and pruned lazily on each call once
/// they fall outside every window, so memory stays proportional to traffic
/// inside the longest window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightBudget {
    /// Rules enforced by this tracker.
    pub rules: Vec<RateLimitRule>,
    /// Recorded usage, oldest first.
    pub entries: Vec<UsageEntry>,
}

impl WeightBudget {
    /// Creates an empty tracker enforcing `rules`.
    pub fn new(rules: Vec<RateLimitRule>) -> Self {
        WeightBudget {
            rules,
            entries: Vec::new(),
        }
    }

    /// Tracker with commonly published Binance Spot defaults: 6,000 weight
    /// per minute, 100,000 raw requests per 5 minutes, 100 orders per
    /// 10 seconds and 200,000 orders per day. Callers should replace these
    /// with the values reported by the exchange-info endpoint when known.
    pub fn spot_defaults() -> Self {
        WeightBudget::new(vec![
            RateLimitRule::new(
                RateLimitKind::RequestWeight,
                RateLimitInterval::Minute,
                1,
                6_000,
            ),
            RateLimitRule::new(
                RateLimitKind::RawRequests,
                RateLimitInterval::Minute,
                5,
                100_000,
            ),
            RateLimitRule::new(RateLimitKind::Orders, RateLimitInterval::Second, 10, 100),
            RateLimitRule::new(RateLimitKind::Orders, RateLimitInterval::Day, 1, 200_000),
        ])
    }

    /// Drops entries older than the longest rule window relative to
    /// `now_ms`. Entries timestamped in the future are always kept.
    pub fn prune(&mut self, now_ms: u64) {
        let longest = self.rules.iter().map(|rule| rule.window_ms()).max();
        let Some(longest) = longest else {
            self.entries.clear();
            return;
        };
        self.entries
            .retain(|entry| entry.at_ms.saturating_add(longest) > now_ms);
    }

    /// Total cost of `kind` still inside `rule`'s window at `now_ms`.
    pub fn used_in_rule(&self, rule: &RateLimitRule, now_ms: u64) -> u32 {
        let window = rule.window_ms();
        let mut total: u32 = 0;
        for entry in &self.entries {
            if entry.kind == rule.kind && entry.at_ms.saturating_add(window) > now_ms {
                total = total.saturating_add(entry.cost);
            }
        }
        total
    }

    /// Smallest headroom across rules of `kind` at `now_ms`, or `None`
    /// when no rule constrains that kind.
    pub fn remaining(&self, kind: RateLimitKind, now_ms: u64) -> Option<u32> {
        let mut best: Option<u32> = None;
        for rule in &self.rules {
            if rule.kind != kind {
                continue;
            }
            let used = self.used_in_rule(rule, now_ms);
            let headroom = rule.limit.saturating_sub(used);
            best = Some(match best {
                Some(current) => current.min(headroom),
                None => headroom,
            });
        }
        best
    }

    /// Records usage without checking any limit, e.g. for a call that was
    /// already made or for reconciling with server-reported usage.
    pub fn record(&mut self, kind: RateLimitKind, cost: u32, now_ms: u64) {
        self.prune(now_ms);
        if cost > 0 {
            self.entries.push(UsageEntry {
                kind,
                cost,
                at_ms: now_ms,
            });
        }
    }

    /// Asks permission to spend `cost` of `kind` at `now_ms`. On success
    /// the spend is recorded; on denial nothing is recorded and the wait
    /// until enough budget frees up is reported. A kind with no rules is
    /// always allowed. A zero cost is always allowed and records nothing.
    pub fn try_acquire(&mut self, kind: RateLimitKind, cost: u32, now_ms: u64) -> RateDecision {
        self.prune(now_ms);
        if cost == 0 {
            let remaining = self.remaining(kind, now_ms).unwrap_or(u32::MAX);
            return RateDecision::Allowed { remaining };
        }
        let mut retry_after_ms: u64 = 0;
        let mut exceeds_limit = false;
        for rule in &self.rules {
            if rule.kind != kind {
                continue;
            }
            if cost > rule.limit {
                exceeds_limit = true;
                retry_after_ms = retry_after_ms.max(rule.window_ms());
                continue;
            }
            let used = self.used_in_rule(rule, now_ms);
            if used.saturating_add(cost) <= rule.limit {
                continue;
            }
            let wait = self.wait_for_rule(rule, used, cost, now_ms);
            retry_after_ms = retry_after_ms.max(wait);
        }
        if retry_after_ms > 0 || exceeds_limit {
            return RateDecision::Denied {
                retry_after_ms,
                exceeds_limit,
            };
        }
        self.entries.push(UsageEntry {
            kind,
            cost,
            at_ms: now_ms,
        });
        let remaining = self.remaining(kind, now_ms).unwrap_or(u32::MAX);
        RateDecision::Allowed { remaining }
    }

    /// Milliseconds until enough entries of `rule`'s kind expire for `cost`
    /// to fit, given current `used`. Assumes `cost <= rule.limit`.
    pub fn wait_for_rule(&self, rule: &RateLimitRule, used: u32, cost: u32, now_ms: u64) -> u64 {
        let window = rule.window_ms();
        let mut relevant: Vec<&UsageEntry> = self
            .entries
            .iter()
            .filter(|entry| entry.kind == rule.kind && entry.at_ms.saturating_add(window) > now_ms)
            .collect();
        relevant.sort_by_key(|entry| entry.at_ms);
        let mut freed: u32 = 0;
        for entry in relevant {
            freed = freed.saturating_add(entry.cost);
            let projected = used.saturating_sub(freed).saturating_add(cost);
            if projected <= rule.limit {
                let expires_at = entry.at_ms.saturating_add(window);
                return expires_at.saturating_sub(now_ms).max(1);
            }
        }
        window
    }

    /// Reconciles local tracking with a server-reported used amount for
    /// `kind` (e.g. from `X-MBX-USED-WEIGHT-1M`). When the server reports
    /// more than the first matching rule's local usage, the difference is
    /// recorded at `now_ms` so subsequent decisions stay conservative.
    /// Returns the adjustment added (0 when already in sync or ahead, or
    /// when no rule matches `kind`).
    pub fn sync_server_used(&mut self, kind: RateLimitKind, server_used: u32, now_ms: u64) -> u32 {
        self.prune(now_ms);
        let Some(rule) = self.rules.iter().find(|rule| rule.kind == kind) else {
            return 0;
        };
        let local_used = self.used_in_rule(rule, now_ms);
        let adjustment = server_used.saturating_sub(local_used);
        if adjustment > 0 {
            self.entries.push(UsageEntry {
                kind,
                cost: adjustment,
                at_ms: now_ms,
            });
        }
        adjustment
    }

    /// Fraction of the tightest rule of `kind` already consumed at
    /// `now_ms`, in `0.0..=1.0`; `None` when unconstrained. Intended for
    /// throttling decisions such as "pause non-essential calls above 80%".
    pub fn utilization(&self, kind: RateLimitKind, now_ms: u64) -> Option<f64> {
        let mut worst: Option<f64> = None;
        for rule in &self.rules {
            if rule.kind != kind || rule.limit == 0 {
                continue;
            }
            let used = self.used_in_rule(rule, now_ms);
            let ratio = (f64::from(used) / f64::from(rule.limit)).min(1.0);
            worst = Some(match worst {
                Some(current) => current.max(ratio),
                None => ratio,
            });
        }
        worst
    }
}

/// Parses a used-weight header value such as `"1234"` into a number.
/// Returns `None` for empty, negative, fractional, or non-numeric input.
pub fn parse_used_weight_header(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<u32>().ok()
}

/// Parses a `Retry-After` header expressed in whole seconds into
/// milliseconds. Returns `None` for empty or non-numeric input; the result
/// saturates instead of overflowing.
pub fn parse_retry_after_ms(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let seconds = trimmed.parse::<u64>().ok()?;
    Some(seconds.saturating_mul(1_000))
}

/// Conservative default weight for a Spot REST path, used when the caller
/// has not configured endpoint weights. Unknown paths cost 1. These are
/// budgeting defaults only; exact weights come from exchange documentation
/// and may change, so callers can always pass an explicit cost instead.
pub fn default_endpoint_weight(path: &str) -> u32 {
    let trimmed = path.trim();
    let path_only = trimmed.split('?').next().unwrap_or(trimmed);
    match path_only {
        "/api/v3/exchangeInfo" => 20,
        "/api/v3/depth" => 5,
        "/api/v3/klines" => 2,
        "/api/v3/ticker/24hr" => 80,
        "/api/v3/ticker/price" => 2,
        "/api/v3/ticker/bookTicker" => 2,
        "/api/v3/account" => 20,
        "/api/v3/openOrders" => 6,
        "/api/v3/allOrders" => 20,
        "/api/v3/myTrades" => 20,
        "/api/v3/order" => 1,
        _ => 1,
    }
}

/// Weight of a depth (order book) request for a requested `limit` of
/// levels, following the usual tiered schedule. A zero limit is treated
/// as the smallest tier.
pub fn depth_weight(limit: u32) -> u32 {
    match limit {
        0..=100 => 5,
        101..=500 => 25,
        501..=1_000 => 50,
        _ => 250,
    }
}

/// Exponential backoff in milliseconds for retry `attempt` (0-based):
/// `base_ms * 2^attempt`, capped at `cap_ms`, saturating on overflow.
/// A zero base falls back to 1 ms so retries never spin with no delay.
pub fn backoff_ms(attempt: u32, base_ms: u64, cap_ms: u64) -> u64 {
    let base = base_ms.max(1);
    let shift = attempt.min(63);
    let factor = 1u64.checked_shl(shift).unwrap_or(u64::MAX);
    base.saturating_mul(factor).min(cap_ms.max(base))
}

/// What the caller should do after an HTTP response status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BanAction {
    /// No rate-limit problem; proceed normally.
    Continue,
    /// HTTP 429: wait this long before the next request.
    Backoff {
        /// Milliseconds to wait.
        wait_ms: u64,
    },
    /// HTTP 418: the IP is banned until this timestamp (milliseconds).
    BannedUntil {
        /// Ban expiry timestamp in milliseconds.
        until_ms: u64,
    },
}

/// Tracks 429/418 responses and computes the required pause.
///
/// Repeated 429s escalate the backoff exponentially; a 418 records a ban
/// expiry (from `Retry-After` when present, otherwise a conservative
/// default) during which [`BanTracker::is_banned`] reports true.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BanTracker {
    /// Consecutive 429 responses since the last success.
    pub consecutive_429: u32,
    /// Ban expiry timestamp in milliseconds, if banned.
    pub banned_until_ms: Option<u64>,
    /// Base backoff for the first 429, in milliseconds.
    pub base_backoff_ms: u64,
    /// Maximum backoff for repeated 429s, in milliseconds.
    pub max_backoff_ms: u64,
    /// Assumed ban length when a 418 carries no `Retry-After`.
    pub default_ban_ms: u64,
}

impl BanTracker {
    /// Creates a tracker with 1 s base backoff, 60 s cap, and a 2-minute
    /// assumed ban when the server gives no `Retry-After`.
    pub fn new() -> Self {
        BanTracker {
            consecutive_429: 0,
            banned_until_ms: None,
            base_backoff_ms: 1_000,
            max_backoff_ms: 60_000,
            default_ban_ms: 120_000,
        }
    }

    /// True while a recorded ban is still in effect at `now_ms`.
    pub fn is_banned(&self, now_ms: u64) -> bool {
        match self.banned_until_ms {
            Some(until) => now_ms < until,
            None => false,
        }
    }

    /// Milliseconds left of an active ban at `now_ms` (0 when not banned).
    pub fn ban_remaining_ms(&self, now_ms: u64) -> u64 {
        match self.banned_until_ms {
            Some(until) => until.saturating_sub(now_ms),
            None => 0,
        }
    }

    /// Feeds an HTTP status (and optional `Retry-After` in milliseconds)
    /// into the tracker and returns the required action. Success statuses
    /// (2xx) reset the 429 streak; other statuses leave state unchanged
    /// apart from reporting an already-active ban.
    pub fn on_http_status(
        &mut self,
        status: u16,
        now_ms: u64,
        retry_after_ms: Option<u64>,
    ) -> BanAction {
        match status {
            429 => {
                let computed = backoff_ms(
                    self.consecutive_429,
                    self.base_backoff_ms,
                    self.max_backoff_ms,
                );
                self.consecutive_429 = self.consecutive_429.saturating_add(1);
                let wait_ms = retry_after_ms.unwrap_or(0).max(computed);
                BanAction::Backoff { wait_ms }
            }
            418 => {
                let ban_ms = retry_after_ms.unwrap_or(self.default_ban_ms).max(1);
                let until_ms = now_ms.saturating_add(ban_ms);
                let until_ms = match self.banned_until_ms {
                    Some(existing) => existing.max(until_ms),
                    None => until_ms,
                };
                self.banned_until_ms = Some(until_ms);
                BanAction::BannedUntil { until_ms }
            }
            200..=299 => {
                self.consecutive_429 = 0;
                if !self.is_banned(now_ms) {
                    self.banned_until_ms = None;
                }
                BanAction::Continue
            }
            _ => {
                if self.is_banned(now_ms) {
                    BanAction::BannedUntil {
                        until_ms: self.banned_until_ms.unwrap_or(now_ms),
                    }
                } else {
                    BanAction::Continue
                }
            }
        }
    }
}

impl Default for BanTracker {
    fn default() -> Self {
        BanTracker::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_budget() -> WeightBudget {
        WeightBudget::new(vec![
            RateLimitRule::new(
                RateLimitKind::RequestWeight,
                RateLimitInterval::Minute,
                1,
                10,
            ),
            RateLimitRule::new(RateLimitKind::Orders, RateLimitInterval::Second, 10, 2),
        ])
    }

    #[test]
    fn allows_until_limit_then_denies_with_retry_after() {
        let mut budget = small_budget();
        let first = budget.try_acquire(RateLimitKind::RequestWeight, 6, 1_000);
        assert_eq!(first, RateDecision::Allowed { remaining: 4 });
        let second = budget.try_acquire(RateLimitKind::RequestWeight, 4, 2_000);
        assert_eq!(second, RateDecision::Allowed { remaining: 0 });
        let third = budget.try_acquire(RateLimitKind::RequestWeight, 1, 3_000);
        // The 6-point entry at t=1000 expires at t=61000, freeing enough.
        assert_eq!(
            third,
            RateDecision::Denied {
                retry_after_ms: 58_000,
                exceeds_limit: false,
            }
        );
        // After the window slides past the first entry, budget frees up.
        let later = budget.try_acquire(RateLimitKind::RequestWeight, 6, 61_001);
        assert!(later.is_allowed());
    }

    #[test]
    fn cost_above_limit_never_fits_and_unconstrained_kind_is_free() {
        let mut budget = small_budget();
        let too_big = budget.try_acquire(RateLimitKind::RequestWeight, 11, 0);
        assert_eq!(
            too_big,
            RateDecision::Denied {
                retry_after_ms: 60_000,
                exceeds_limit: true,
            }
        );
        // RawRequests has no rule in this budget, so it is unconstrained.
        let free = budget.try_acquire(RateLimitKind::RawRequests, 999, 0);
        assert_eq!(
            free,
            RateDecision::Allowed {
                remaining: u32::MAX
            }
        );
        assert_eq!(budget.remaining(RateLimitKind::RawRequests, 0), None);
        // Zero cost always fits and records nothing.
        let before = budget.entries.len();
        assert!(budget
            .try_acquire(RateLimitKind::RequestWeight, 0, 0)
            .is_allowed());
        assert_eq!(budget.entries.len(), before);
    }

    #[test]
    fn order_rule_is_independent_of_weight_rule() {
        let mut budget = small_budget();
        assert!(budget.try_acquire(RateLimitKind::Orders, 1, 0).is_allowed());
        assert!(budget
            .try_acquire(RateLimitKind::Orders, 1, 100)
            .is_allowed());
        let denied = budget.try_acquire(RateLimitKind::Orders, 1, 200);
        assert_eq!(
            denied,
            RateDecision::Denied {
                retry_after_ms: 9_800,
                exceeds_limit: false,
            }
        );
        // Weight budget is untouched by order spends.
        assert_eq!(
            budget.remaining(RateLimitKind::RequestWeight, 200),
            Some(10)
        );
        let util = budget
            .utilization(RateLimitKind::Orders, 200)
            .expect("orders constrained");
        assert!((util - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn server_sync_only_adds_missing_usage() {
        let mut budget = small_budget();
        assert!(budget
            .try_acquire(RateLimitKind::RequestWeight, 3, 1_000)
            .is_allowed());
        // Server says 8 used; local knows 3, so 5 are added.
        assert_eq!(
            budget.sync_server_used(RateLimitKind::RequestWeight, 8, 1_000),
            5
        );
        assert_eq!(
            budget.remaining(RateLimitKind::RequestWeight, 1_000),
            Some(2)
        );
        // A lower server figure never removes local usage.
        assert_eq!(
            budget.sync_server_used(RateLimitKind::RequestWeight, 4, 1_000),
            0
        );
        assert_eq!(
            budget.remaining(RateLimitKind::RequestWeight, 1_000),
            Some(2)
        );
        // Unknown kind is a no-op.
        assert_eq!(
            budget.sync_server_used(RateLimitKind::RawRequests, 50, 1_000),
            0
        );
    }

    #[test]
    fn header_parsing_rejects_garbage() {
        assert_eq!(parse_used_weight_header(" 1234 "), Some(1_234));
        assert_eq!(parse_used_weight_header("0"), Some(0));
        assert_eq!(parse_used_weight_header(""), None);
        assert_eq!(parse_used_weight_header("-5"), None);
        assert_eq!(parse_used_weight_header("1.5"), None);
        assert_eq!(parse_used_weight_header("abc"), None);
        assert_eq!(parse_retry_after_ms("30"), Some(30_000));
        assert_eq!(parse_retry_after_ms(""), None);
        assert_eq!(parse_retry_after_ms("soon"), None);
    }

    #[test]
    fn endpoint_weights_and_depth_tiers() {
        assert_eq!(default_endpoint_weight("/api/v3/ping"), 1);
        assert_eq!(default_endpoint_weight("/api/v3/exchangeInfo"), 20);
        assert_eq!(default_endpoint_weight("/api/v3/klines?symbol=BTCUSDT"), 2);
        assert_eq!(default_endpoint_weight("/unknown/path"), 1);
        assert_eq!(depth_weight(0), 5);
        assert_eq!(depth_weight(100), 5);
        assert_eq!(depth_weight(500), 25);
        assert_eq!(depth_weight(1_000), 50);
        assert_eq!(depth_weight(5_000), 250);
    }

    #[test]
    fn ban_tracker_escalates_and_expires() {
        let mut tracker = BanTracker::new();
        assert_eq!(tracker.on_http_status(200, 0, None), BanAction::Continue);
        assert_eq!(
            tracker.on_http_status(429, 0, None),
            BanAction::Backoff { wait_ms: 1_000 }
        );
        assert_eq!(
            tracker.on_http_status(429, 1_000, None),
            BanAction::Backoff { wait_ms: 2_000 }
        );
        // A server Retry-After longer than the computed backoff wins.
        assert_eq!(
            tracker.on_http_status(429, 3_000, Some(30_000)),
            BanAction::Backoff { wait_ms: 30_000 }
        );
        // Success resets the streak.
        assert_eq!(
            tracker.on_http_status(200, 4_000, None),
            BanAction::Continue
        );
        assert_eq!(tracker.consecutive_429, 0);
        // 418 records a ban honouring Retry-After.
        assert_eq!(
            tracker.on_http_status(418, 10_000, Some(60_000)),
            BanAction::BannedUntil { until_ms: 70_000 }
        );
        assert!(tracker.is_banned(69_999));
        assert!(!tracker.is_banned(70_000));
        assert_eq!(tracker.ban_remaining_ms(40_000), 30_000);
        assert_eq!(tracker.ban_remaining_ms(80_000), 0);
    }

    #[test]
    fn backoff_caps_and_saturates() {
        assert_eq!(backoff_ms(0, 1_000, 60_000), 1_000);
        assert_eq!(backoff_ms(3, 1_000, 60_000), 8_000);
        assert_eq!(backoff_ms(30, 1_000, 60_000), 60_000);
        assert_eq!(backoff_ms(1_000, u64::MAX, u64::MAX), u64::MAX);
        assert_eq!(backoff_ms(0, 0, 0), 1);
    }

    #[test]
    fn spot_defaults_and_pruning() {
        let mut budget = WeightBudget::spot_defaults();
        assert_eq!(budget.rules.len(), 4);
        assert!(budget
            .try_acquire(RateLimitKind::RequestWeight, 100, 0)
            .is_allowed());
        assert_eq!(
            budget.remaining(RateLimitKind::RequestWeight, 0),
            Some(5_900)
        );
        // Far future: every window has slid past, entries are pruned.
        budget.prune(200_000_000);
        assert!(budget.entries.is_empty());
        assert_eq!(
            budget.remaining(RateLimitKind::RequestWeight, 200_000_000),
            Some(6_000)
        );
    }
}
