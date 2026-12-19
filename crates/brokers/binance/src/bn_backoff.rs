//! Deterministic exponential backoff for Binance Spot testnet requests.
//!
//! Pure logic only: no network, file, clock, or randomness source is
//! consulted. Jitter is derived from a caller-supplied seed plus the
//! attempt number (SplitMix64), so the same seed always reproduces the
//! same delay sequence — which keeps CI tests and replayed runs exact.
//!
//! Special status handling, per Binance Spot semantics:
//!
//! * `429 Too Many Requests` — rate limited. A `Retry-After` value, when
//!   present, is a floor: the next attempt never waits less than it.
//! * `418 I'm a teapot` — Binance's IP auto-ban response after repeated
//!   `429`s. Treated far more conservatively: a configurable ban floor
//!   applies even without `Retry-After`, because retrying early only
//!   extends the ban.
//! * Other retryable statuses (`408`, `425`, `500`, `502`, `503`,
//!   `504`) and transport failures use plain exponential backoff.
//! * Success (`2xx`) and other client errors are not retried.
//!
//! A `Retry-After` longer than the configured maximum wait yields
//! [`BackoffOutcome::GiveUp`] instead of a shortened wait: silently
//! retrying earlier than the server instructed is exactly how a `429`
//! escalates into a `418` ban.

/// Default first retry delay, in milliseconds.
pub const DEFAULT_BASE_MS: u64 = 500;
/// Default cap for the exponential component, in milliseconds.
pub const DEFAULT_MAX_MS: u64 = 30_000;
/// Default growth factor, in permille (`2000` = doubling each attempt).
pub const DEFAULT_MULTIPLIER_PERMILLE: u32 = 2_000;
/// Default jitter span, in permille of the raw delay (`250` = ±12.5%).
pub const DEFAULT_JITTER_PERMILLE: u32 = 250;
/// Default maximum number of retries before giving up.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 5;
/// Default longest wait ever scheduled, in milliseconds (one hour).
/// A longer server `Retry-After` gives up rather than retrying early.
pub const DEFAULT_MAX_WAIT_MS: u64 = 3_600_000;
/// Default minimum wait after a `418` IP ban, in milliseconds.
pub const DEFAULT_BAN_FLOOR_MS: u64 = 60_000;
/// HTTP status Binance returns when a rate limit is exceeded.
pub const STATUS_TOO_MANY_REQUESTS: u16 = 429;
/// HTTP status Binance returns when an IP is auto-banned.
pub const STATUS_IP_BANNED: u16 = 418;

/// Hard ceiling for any single scheduled wait (24 hours), applied when
/// sanitising configuration so arithmetic stays far from overflow.
pub const HARD_MAX_WAIT_MS: u64 = 86_400_000;
/// Hard ceiling for the retry count, bounding the exponent loop.
pub const HARD_MAX_ATTEMPTS: u32 = 64;

/// How an HTTP status should be treated by the retry policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RetryClass {
    /// `2xx`: the request succeeded; nothing to retry.
    Success,
    /// Transient failure (`408`, `425`, `500`, `502`, `503`, `504`).
    Retryable,
    /// `429`: rate limited; honour `Retry-After` as a floor.
    RateLimited,
    /// `418`: IP auto-banned; honour `Retry-After` and the ban floor.
    IpBanned,
    /// Any other status (mostly `4xx` client errors): retrying the
    /// identical request cannot help.
    NonRetryable,
}

/// Classifies an HTTP status code for retry purposes.
pub fn classify_status(status: u16) -> RetryClass {
    match status {
        200..=299 => RetryClass::Success,
        STATUS_IP_BANNED => RetryClass::IpBanned,
        STATUS_TOO_MANY_REQUESTS => RetryClass::RateLimited,
        408 | 425 | 500 | 502 | 503 | 504 => RetryClass::Retryable,
        _ => RetryClass::NonRetryable,
    }
}

/// Backoff tuning. Fields are public for easy construction; every use
/// passes through [`BackoffConfig::sanitized`], so out-of-range values
/// are clamped rather than causing panics or absurd waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackoffConfig {
    /// Delay before the first retry, in milliseconds.
    pub base_ms: u64,
    /// Cap for the exponential component, in milliseconds. Server
    /// `Retry-After` floors and the ban floor may exceed this, up to
    /// `max_wait_ms`.
    pub max_ms: u64,
    /// Growth factor per attempt, in permille (`1000` = flat,
    /// `2000` = doubling). Clamped to `1000..=10_000`.
    pub multiplier_permille: u32,
    /// Jitter span in permille of the raw delay, clamped to `0..=1000`.
    /// The scheduled delay moves by at most half the span either way.
    pub jitter_permille: u32,
    /// Maximum number of retries. `0` means never retry.
    pub max_attempts: u32,
    /// Longest wait ever scheduled, in milliseconds. A longer
    /// `Retry-After` produces [`GiveUpReason::RetryAfterTooLong`].
    pub max_wait_ms: u64,
    /// Minimum wait after a `418` ban, in milliseconds.
    pub ban_floor_ms: u64,
}

impl Default for BackoffConfig {
    fn default() -> Self {
        Self {
            base_ms: DEFAULT_BASE_MS,
            max_ms: DEFAULT_MAX_MS,
            multiplier_permille: DEFAULT_MULTIPLIER_PERMILLE,
            jitter_permille: DEFAULT_JITTER_PERMILLE,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            max_wait_ms: DEFAULT_MAX_WAIT_MS,
            ban_floor_ms: DEFAULT_BAN_FLOOR_MS,
        }
    }
}

impl BackoffConfig {
    /// Returns a copy with every field clamped to a sane range.
    ///
    /// Guarantees on the result: `1 <= base_ms <= max_ms <=
    /// max_wait_ms <= HARD_MAX_WAIT_MS`, `ban_floor_ms <= max_wait_ms`,
    /// `1000 <= multiplier_permille <= 10_000`,
    /// `jitter_permille <= 1000`, and
    /// `max_attempts <= HARD_MAX_ATTEMPTS`.
    pub fn sanitized(self) -> Self {
        let max_wait_ms = self.max_wait_ms.clamp(1, HARD_MAX_WAIT_MS);
        let max_ms = self.max_ms.clamp(1, max_wait_ms);
        Self {
            base_ms: self.base_ms.clamp(1, max_ms),
            max_ms,
            multiplier_permille: self.multiplier_permille.clamp(1_000, 10_000),
            jitter_permille: self.jitter_permille.min(1_000),
            max_attempts: self.max_attempts.min(HARD_MAX_ATTEMPTS),
            max_wait_ms,
            ban_floor_ms: self.ban_floor_ms.min(max_wait_ms),
        }
    }
}

/// Why the policy refuses to schedule another attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GiveUpReason {
    /// The configured retry budget is spent.
    AttemptsExhausted,
    /// The status was a success; there is nothing to retry.
    SuccessStatus(u16),
    /// The status cannot succeed on an identical retry.
    NonRetryableStatus(u16),
    /// The server asked for a wait longer than the configured maximum.
    /// Retrying sooner would violate `Retry-After`, so the caller
    /// should surface this instead of looping.
    RetryAfterTooLong {
        /// Server-requested wait, in milliseconds.
        retry_after_ms: u64,
        /// Configured maximum wait, in milliseconds.
        max_wait_ms: u64,
    },
}

/// A scheduled retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackoffDecision {
    /// How long to wait before the next attempt, in milliseconds.
    pub delay_ms: u64,
    /// Zero-based index of this retry (`0` = first retry).
    pub attempt: u32,
    /// Classification of the failure that triggered this retry.
    /// Transport failures report [`RetryClass::Retryable`].
    pub class: RetryClass,
    /// Server `Retry-After`, in milliseconds, when one was supplied.
    pub retry_after_ms: Option<u64>,
    /// Whether a server floor (`Retry-After` or the `418` ban floor),
    /// rather than the exponential component, set `delay_ms`.
    pub floor_applied: bool,
}

/// Result of asking the policy for the next delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackoffOutcome {
    /// Wait `decision.delay_ms`, then retry.
    Retry(BackoffDecision),
    /// Do not retry; see the reason.
    GiveUp(GiveUpReason),
}

impl BackoffOutcome {
    /// The scheduled delay, or `None` when giving up.
    pub fn delay_ms(self) -> Option<u64> {
        match self {
            Self::Retry(decision) => Some(decision.delay_ms),
            Self::GiveUp(_) => None,
        }
    }

    /// Whether this outcome schedules another attempt.
    pub fn is_retry(self) -> bool {
        matches!(self, Self::Retry(_))
    }
}

/// Raw exponential delay for `attempt` (zero-based), before jitter and
/// before any server floor: `base * multiplier^attempt`, capped at
/// `max_ms`. Saturating throughout, so huge attempts simply cap.
pub fn exponential_delay_ms(config: BackoffConfig, attempt: u32) -> u64 {
    let cfg = config.sanitized();
    let mut delay = cfg.base_ms;
    let steps = attempt.min(HARD_MAX_ATTEMPTS);
    for _ in 0..steps {
        if delay >= cfg.max_ms {
            return cfg.max_ms;
        }
        let grown = (delay as u128) * (cfg.multiplier_permille as u128) / 1_000;
        delay = grown.min(cfg.max_ms as u128) as u64;
    }
    delay.min(cfg.max_ms)
}

/// Deterministic jitter offset for one attempt, in milliseconds.
///
/// The result lies in `[-span/2, +span/2]` where `span` is
/// `raw_ms * jitter_permille / 1000`, so jitter is always capped
/// relative to the raw delay. The same `(seed, attempt, raw_ms,
/// jitter_permille)` always yields the same offset.
pub fn jitter_offset_ms(seed: u64, attempt: u32, raw_ms: u64, jitter_permille: u32) -> i64 {
    let span = (raw_ms as u128) * (jitter_permille.min(1_000) as u128) / 1_000;
    if span == 0 {
        return 0;
    }
    // SplitMix64 finaliser over seed mixed with the attempt index.
    let mut z = seed.wrapping_add((attempt as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let draw = (z as u128) % (span + 1);
    let offset = draw as i128 - (span / 2) as i128;
    offset.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// Parses a `Retry-After` header value expressed in whole seconds into
/// milliseconds, as Binance sends it.
///
/// Surrounding ASCII whitespace is ignored. Empty values, signs,
/// fractions, HTTP-date forms, and any non-digit content yield `None`
/// (the caller then falls back to computed backoff) rather than a
/// guess. Absurdly large values saturate to `u64::MAX`, which the
/// policy then rejects as [`GiveUpReason::RetryAfterTooLong`].
pub fn parse_retry_after_ms(value: &str) -> Option<u64> {
    let trimmed = value.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut seconds: u64 = 0;
    for byte in trimmed.bytes() {
        let digit = u64::from(byte - b'0');
        seconds = seconds.saturating_mul(10).saturating_add(digit);
    }
    Some(seconds.saturating_mul(1_000))
}

/// Finds and parses `Retry-After` in a header list. Header names match
/// case-insensitively; the first matching header wins, and an
/// unparsable value yields `None`.
pub fn retry_after_from_headers(headers: &[(&str, &str)]) -> Option<u64> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, value)| parse_retry_after_ms(value))
}

/// Stateful backoff policy: a sanitised config, a jitter seed, and the
/// count of retries already scheduled.
///
/// The attempt counter advances only when a retry is actually
/// scheduled, so [`BackoffOutcome::GiveUp`] outcomes (success,
/// non-retryable status, over-long `Retry-After`) do not consume the
/// retry budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Backoff {
    config: BackoffConfig,
    seed: u64,
    attempt: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new(BackoffConfig::default(), 0)
    }
}

impl Backoff {
    /// Creates a policy. `seed` may be any value, including `0`; it
    /// only selects the deterministic jitter sequence.
    pub fn new(config: BackoffConfig, seed: u64) -> Self {
        Self {
            config: config.sanitized(),
            seed,
            attempt: 0,
        }
    }

    /// The sanitised configuration in use.
    pub fn config(&self) -> BackoffConfig {
        self.config
    }

    /// The jitter seed in use.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Retries scheduled so far (also the next retry's index).
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Retries still available before the budget is spent.
    pub fn attempts_remaining(&self) -> u32 {
        self.config.max_attempts.saturating_sub(self.attempt)
    }

    /// Whether the retry budget is spent.
    pub fn is_exhausted(&self) -> bool {
        self.attempt >= self.config.max_attempts
    }

    /// Restarts the sequence with the same seed, reproducing the exact
    /// same delays as the first run.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// Restarts the sequence with a new jitter seed.
    pub fn reset_with_seed(&mut self, seed: u64) {
        self.seed = seed;
        self.attempt = 0;
    }

    /// Jittered exponential delay for the current attempt, before any
    /// server floor, capped at `max_ms`. Does not advance the counter,
    /// so repeated calls return the same value.
    pub fn peek_delay_ms(&self) -> u64 {
        let raw = exponential_delay_ms(self.config, self.attempt);
        let offset = jitter_offset_ms(self.seed, self.attempt, raw, self.config.jitter_permille);
        let shifted = (raw as i128) + (offset as i128);
        shifted.clamp(0, self.config.max_ms as i128) as u64
    }

    /// Schedules the next retry after an HTTP response.
    ///
    /// `retry_after_ms` is the parsed `Retry-After` value when the
    /// response carried one (see [`parse_retry_after_ms`] and
    /// [`retry_after_from_headers`]). For `429` it floors the delay;
    /// for `418` the ban floor applies as well. For plain retryable
    /// statuses a supplied value also floors the delay, since the
    /// server explicitly asked for that wait.
    pub fn next_for_status(&mut self, status: u16, retry_after_ms: Option<u64>) -> BackoffOutcome {
        let class = classify_status(status);
        match class {
            RetryClass::Success => {
                return BackoffOutcome::GiveUp(GiveUpReason::SuccessStatus(status));
            }
            RetryClass::NonRetryable => {
                return BackoffOutcome::GiveUp(GiveUpReason::NonRetryableStatus(status));
            }
            RetryClass::Retryable | RetryClass::RateLimited | RetryClass::IpBanned => {}
        }
        if let Some(requested) = retry_after_ms {
            if requested > self.config.max_wait_ms {
                return BackoffOutcome::GiveUp(GiveUpReason::RetryAfterTooLong {
                    retry_after_ms: requested,
                    max_wait_ms: self.config.max_wait_ms,
                });
            }
        }
        if self.is_exhausted() {
            return BackoffOutcome::GiveUp(GiveUpReason::AttemptsExhausted);
        }
        let computed = self.peek_delay_ms();
        let mut floor = retry_after_ms.unwrap_or(0);
        if class == RetryClass::IpBanned {
            floor = floor.max(self.config.ban_floor_ms);
        }
        let delay_ms = computed.max(floor).min(self.config.max_wait_ms);
        let decision = BackoffDecision {
            delay_ms,
            attempt: self.attempt,
            class,
            retry_after_ms,
            floor_applied: floor > computed,
        };
        self.attempt = self.attempt.saturating_add(1);
        BackoffOutcome::Retry(decision)
    }

    /// Schedules the next retry after a transport failure (timeout,
    /// connection reset, DNS), where no HTTP status exists.
    pub fn next_for_transport_error(&mut self) -> BackoffOutcome {
        if self.is_exhausted() {
            return BackoffOutcome::GiveUp(GiveUpReason::AttemptsExhausted);
        }
        let decision = BackoffDecision {
            delay_ms: self.peek_delay_ms(),
            attempt: self.attempt,
            class: RetryClass::Retryable,
            retry_after_ms: None,
            floor_applied: false,
        };
        self.attempt = self.attempt.saturating_add(1);
        BackoffOutcome::Retry(decision)
    }

    /// Convenience wrapper: next delay in milliseconds, or `None` when
    /// the policy gives up. Equivalent to
    /// `self.next_for_transport_error().delay_ms()`.
    pub fn next_delay_ms(&mut self) -> Option<u64> {
        self.next_for_transport_error().delay_ms()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_jitter_config() -> BackoffConfig {
        BackoffConfig {
            jitter_permille: 0,
            ..BackoffConfig::default()
        }
    }

    #[test]
    fn exponential_growth_caps_at_max() {
        let cfg = no_jitter_config();
        assert_eq!(exponential_delay_ms(cfg, 0), 500);
        assert_eq!(exponential_delay_ms(cfg, 1), 1_000);
        assert_eq!(exponential_delay_ms(cfg, 2), 2_000);
        assert_eq!(exponential_delay_ms(cfg, 6), 30_000);
        // Huge attempts cap instead of overflowing.
        assert_eq!(exponential_delay_ms(cfg, u32::MAX), 30_000);
    }

    #[test]
    fn same_seed_reproduces_same_sequence() {
        let mut first = Backoff::new(BackoffConfig::default(), 42);
        let mut second = Backoff::new(BackoffConfig::default(), 42);
        for _ in 0..5 {
            assert_eq!(first.next_delay_ms(), second.next_delay_ms());
        }
        // Reset replays the identical sequence.
        first.reset();
        let mut third = Backoff::new(BackoffConfig::default(), 42);
        for _ in 0..5 {
            assert_eq!(first.next_delay_ms(), third.next_delay_ms());
        }
    }

    #[test]
    fn jitter_stays_within_capped_span() {
        let cfg = BackoffConfig {
            jitter_permille: 500,
            max_attempts: 64,
            ..BackoffConfig::default()
        };
        let mut policy = Backoff::new(cfg, 7);
        for attempt in 0..20_u32 {
            let raw = exponential_delay_ms(cfg, attempt);
            let span = raw * 500 / 1_000;
            let delay = policy.peek_delay_ms();
            assert!(
                delay >= raw - span / 2,
                "attempt {attempt}: {delay} < raw {raw}"
            );
            assert!(delay <= (raw + span / 2 + 1).min(cfg.max_ms));
            assert!(policy.next_delay_ms().is_some());
        }
    }

    #[test]
    fn rate_limit_honours_retry_after_floor() {
        let mut policy = Backoff::new(no_jitter_config(), 1);
        let outcome = policy.next_for_status(429, Some(12_000));
        match outcome {
            BackoffOutcome::Retry(decision) => {
                assert_eq!(decision.delay_ms, 12_000);
                assert_eq!(decision.class, RetryClass::RateLimited);
                assert_eq!(decision.retry_after_ms, Some(12_000));
                assert!(decision.floor_applied);
            }
            BackoffOutcome::GiveUp(reason) => panic!("expected retry, got {reason:?}"),
        }
        // A shorter Retry-After than the computed delay does not
        // shorten the wait.
        let mut policy = Backoff::new(no_jitter_config(), 1);
        assert_eq!(policy.next_for_status(429, Some(10)).delay_ms(), Some(500));
    }

    #[test]
    fn ip_ban_applies_ban_floor_without_retry_after() {
        let mut policy = Backoff::new(no_jitter_config(), 1);
        match policy.next_for_status(418, None) {
            BackoffOutcome::Retry(decision) => {
                assert_eq!(decision.delay_ms, DEFAULT_BAN_FLOOR_MS);
                assert_eq!(decision.class, RetryClass::IpBanned);
                assert!(decision.floor_applied);
            }
            BackoffOutcome::GiveUp(reason) => panic!("expected retry, got {reason:?}"),
        }
        // A longer server instruction still wins over the ban floor.
        let mut policy = Backoff::new(no_jitter_config(), 1);
        assert_eq!(
            policy.next_for_status(418, Some(600_000)).delay_ms(),
            Some(600_000)
        );
    }

    #[test]
    fn over_long_retry_after_gives_up_without_consuming_budget() {
        let mut policy = Backoff::new(no_jitter_config(), 1);
        let outcome = policy.next_for_status(429, Some(DEFAULT_MAX_WAIT_MS + 1));
        assert_eq!(
            outcome,
            BackoffOutcome::GiveUp(GiveUpReason::RetryAfterTooLong {
                retry_after_ms: DEFAULT_MAX_WAIT_MS + 1,
                max_wait_ms: DEFAULT_MAX_WAIT_MS,
            })
        );
        assert_eq!(policy.attempt(), 0);
        assert_eq!(policy.attempts_remaining(), DEFAULT_MAX_ATTEMPTS);
    }

    #[test]
    fn success_and_client_errors_are_not_retried() {
        let mut policy = Backoff::new(no_jitter_config(), 1);
        assert_eq!(
            policy.next_for_status(200, None),
            BackoffOutcome::GiveUp(GiveUpReason::SuccessStatus(200))
        );
        assert_eq!(
            policy.next_for_status(400, None),
            BackoffOutcome::GiveUp(GiveUpReason::NonRetryableStatus(400))
        );
        assert_eq!(policy.attempt(), 0);
        assert_eq!(classify_status(503), RetryClass::Retryable);
        assert_eq!(classify_status(404), RetryClass::NonRetryable);
    }

    #[test]
    fn attempts_exhaust_then_give_up() {
        let cfg = BackoffConfig {
            max_attempts: 2,
            jitter_permille: 0,
            ..BackoffConfig::default()
        };
        let mut policy = Backoff::new(cfg, 9);
        assert_eq!(policy.next_delay_ms(), Some(500));
        assert_eq!(policy.next_delay_ms(), Some(1_000));
        assert!(policy.is_exhausted());
        assert_eq!(policy.next_delay_ms(), None);
        assert_eq!(
            policy.next_for_status(503, None),
            BackoffOutcome::GiveUp(GiveUpReason::AttemptsExhausted)
        );
    }

    #[test]
    fn retry_after_parsing_is_strict_and_saturating() {
        assert_eq!(parse_retry_after_ms("30"), Some(30_000));
        assert_eq!(parse_retry_after_ms("  5\t"), Some(5_000));
        assert_eq!(parse_retry_after_ms("0"), Some(0));
        assert_eq!(parse_retry_after_ms(""), None);
        assert_eq!(parse_retry_after_ms("-5"), None);
        assert_eq!(parse_retry_after_ms("1.5"), None);
        assert_eq!(parse_retry_after_ms("Wed, 21 Oct 2015 07:28:00 GMT"), None);
        assert_eq!(
            parse_retry_after_ms("99999999999999999999999999"),
            Some(u64::MAX)
        );
    }

    #[test]
    fn retry_after_header_lookup_is_case_insensitive() {
        let headers = [("Content-Type", "application/json"), ("retry-after", "7")];
        assert_eq!(retry_after_from_headers(&headers), Some(7_000));
        assert_eq!(retry_after_from_headers(&[]), None);
        assert_eq!(retry_after_from_headers(&[("Retry-After", "soon")]), None);
    }

    #[test]
    fn invalid_config_is_sanitised_not_fatal() {
        let cfg = BackoffConfig {
            base_ms: 0,
            max_ms: 0,
            multiplier_permille: 0,
            jitter_permille: 99_999,
            max_attempts: u32::MAX,
            max_wait_ms: u64::MAX,
            ban_floor_ms: u64::MAX,
        }
        .sanitized();
        assert!(cfg.base_ms >= 1);
        assert!(cfg.base_ms <= cfg.max_ms);
        assert!(cfg.max_ms <= cfg.max_wait_ms);
        assert!(cfg.max_wait_ms <= HARD_MAX_WAIT_MS);
        assert!(cfg.ban_floor_ms <= cfg.max_wait_ms);
        assert_eq!(cfg.jitter_permille, 1_000);
        assert_eq!(cfg.max_attempts, HARD_MAX_ATTEMPTS);
        // Zero seed is usable and deterministic.
        let mut policy = Backoff::new(BackoffConfig::default(), 0);
        assert!(policy.next_delay_ms().is_some());
    }
}
