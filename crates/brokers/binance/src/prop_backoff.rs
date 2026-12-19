//! Property-style tests and pure logic for exponential backoff.
//!
//! This module models the retry delay used when a public market-data
//! request is rate limited or fails transiently. It performs no network
//! or file I/O, holds no credentials, and never places orders.
//!
//! Two properties are central and are exercised over many generated
//! policies in the tests below:
//!
//! * **Monotonic and capped:** the computed delay for attempt `n + 1`
//!   is never smaller than the delay for attempt `n`, and it never
//!   exceeds the policy cap.
//! * **Retry-after respected:** when a server supplies a retry-after
//!   hint, the effective delay is never smaller than that hint, even
//!   when the hint exceeds the computed cap. The server instruction
//!   takes precedence over the local cap, because retrying earlier
//!   than instructed would simply be rejected again.

/// Default first retry delay, in milliseconds.
pub const DEFAULT_BASE_MS: u64 = 250;
/// Default cap for the computed backoff delay, in milliseconds.
pub const DEFAULT_MAX_MS: u64 = 30_000;
/// Default growth factor applied after each attempt.
pub const DEFAULT_MULTIPLIER: u64 = 2;
/// Upper bound on how many delays [`BackoffPolicy::sequence`] builds,
/// so a huge attempt count cannot force a huge allocation.
pub const MAX_SEQUENCE_LEN: u32 = 4_096;

/// An exponential backoff policy with a hard cap on computed delays.
///
/// Construction sanitises its inputs instead of panicking: a zero base
/// becomes one millisecond, a zero multiplier becomes one (constant
/// delay), and a cap below the base is raised to the base. Every delay
/// the policy produces is therefore well defined for any inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackoffPolicy {
    base_ms: u64,
    max_ms: u64,
    multiplier: u64,
}

impl BackoffPolicy {
    /// Creates a policy, sanitising degenerate inputs as described on
    /// the type. Never panics.
    pub fn new(base_ms: u64, max_ms: u64, multiplier: u64) -> Self {
        let base_ms = base_ms.max(1);
        Self {
            base_ms,
            max_ms: max_ms.max(base_ms),
            multiplier: multiplier.max(1),
        }
    }

    /// The first retry delay, in milliseconds (always at least 1).
    pub fn base_ms(&self) -> u64 {
        self.base_ms
    }

    /// The cap on computed delays, in milliseconds (at least the base).
    pub fn max_ms(&self) -> u64 {
        self.max_ms
    }

    /// The growth factor applied after each attempt (at least 1).
    pub fn multiplier(&self) -> u64 {
        self.multiplier
    }

    /// Computed delay before retrying after `attempt` failures.
    ///
    /// Attempt 0 is the first retry and waits `base_ms`. Each later
    /// attempt multiplies the previous delay by `multiplier`, capped
    /// at `max_ms`. The result is monotonic non-decreasing in
    /// `attempt` and never exceeds `max_ms`, for any attempt value,
    /// including `u32::MAX`. Saturating arithmetic is used throughout,
    /// so overflow can never wrap a large delay back to a small one.
    pub fn delay_for_attempt(&self, attempt: u32) -> u64 {
        if self.multiplier <= 1 {
            return self.base_ms.min(self.max_ms);
        }
        let mut delay = self.base_ms.min(self.max_ms);
        for _ in 0..attempt {
            if delay >= self.max_ms {
                return self.max_ms;
            }
            let next = delay.saturating_mul(self.multiplier).min(self.max_ms);
            if next == delay {
                return delay;
            }
            delay = next;
        }
        delay
    }

    /// Effective delay honouring an optional server retry-after hint.
    ///
    /// With no hint this is exactly [`Self::delay_for_attempt`]. With
    /// a hint, the result is the larger of the computed delay and the
    /// hint, so the hint is always respected. The hint may therefore
    /// push the result above `max_ms`; that is deliberate, as noted in
    /// the module documentation. The result stays monotonic in
    /// `attempt` for any fixed hint.
    pub fn delay_with_retry_after(&self, attempt: u32, retry_after_ms: Option<u64>) -> u64 {
        let computed = self.delay_for_attempt(attempt);
        match retry_after_ms {
            Some(hint) => computed.max(hint),
            None => computed,
        }
    }

    /// The first `attempts` computed delays, in order.
    ///
    /// At most [`MAX_SEQUENCE_LEN`] entries are produced, however
    /// large `attempts` is. An `attempts` of zero yields an empty
    /// vector. The sequence is monotonic non-decreasing and every
    /// entry is at most `max_ms`.
    pub fn sequence(&self, attempts: u32) -> Vec<u64> {
        let count = attempts.min(MAX_SEQUENCE_LEN);
        (0..count)
            .map(|attempt| self.delay_for_attempt(attempt))
            .collect()
    }

    /// Checks the monotonic-and-capped property over `attempts`
    /// consecutive attempts starting at attempt 0.
    pub fn is_monotonic_capped(&self, attempts: u32) -> bool {
        check_monotonic_capped(&self.sequence(attempts), self.max_ms)
    }

    /// Checks that `retry_after_ms` is respected at every one of the
    /// first `attempts` attempts: each effective delay is at least
    /// the hint and at least the computed delay.
    pub fn retry_after_respected(&self, attempts: u32, retry_after_ms: u64) -> bool {
        let count = attempts.min(MAX_SEQUENCE_LEN);
        (0..count).all(|attempt| {
            let effective = self.delay_with_retry_after(attempt, Some(retry_after_ms));
            effective >= retry_after_ms && effective >= self.delay_for_attempt(attempt)
        })
    }
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self::new(DEFAULT_BASE_MS, DEFAULT_MAX_MS, DEFAULT_MULTIPLIER)
    }
}

/// Stateful tracker that walks a [`BackoffPolicy`] attempt by attempt.
///
/// Optionally bounded by a maximum number of retries; once exhausted,
/// [`Self::next_delay`] returns `None` instead of a delay, signalling
/// that the caller should give up rather than retry forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackoffState {
    policy: BackoffPolicy,
    attempt: u32,
    max_attempts: Option<u32>,
}

impl BackoffState {
    /// Starts a fresh, unbounded tracker for `policy`.
    pub fn new(policy: BackoffPolicy) -> Self {
        Self {
            policy,
            attempt: 0,
            max_attempts: None,
        }
    }

    /// Starts a tracker that allows at most `max_attempts` retries.
    /// A limit of zero means no retry is ever allowed.
    pub fn with_max_attempts(policy: BackoffPolicy, max_attempts: u32) -> Self {
        Self {
            policy,
            attempt: 0,
            max_attempts: Some(max_attempts),
        }
    }

    /// The policy this tracker walks.
    pub fn policy(&self) -> BackoffPolicy {
        self.policy
    }

    /// How many retries have been taken so far.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// The retry limit, if one was set.
    pub fn max_attempts(&self) -> Option<u32> {
        self.max_attempts
    }

    /// Whether the retry limit has been reached. Always `false` for
    /// an unbounded tracker.
    pub fn is_exhausted(&self) -> bool {
        match self.max_attempts {
            Some(limit) => self.attempt >= limit,
            None => false,
        }
    }

    /// Retries still available, or `None` when unbounded.
    pub fn remaining(&self) -> Option<u32> {
        self.max_attempts
            .map(|limit| limit.saturating_sub(self.attempt))
    }

    /// The delay the next retry would wait, without consuming it.
    /// Returns `None` when exhausted.
    pub fn peek_delay(&self, retry_after_ms: Option<u64>) -> Option<u64> {
        if self.is_exhausted() {
            None
        } else {
            Some(
                self.policy
                    .delay_with_retry_after(self.attempt, retry_after_ms),
            )
        }
    }

    /// Consumes one retry and returns how long to wait before it,
    /// honouring an optional retry-after hint. Returns `None`, and
    /// leaves the state unchanged, when exhausted.
    pub fn next_delay(&mut self, retry_after_ms: Option<u64>) -> Option<u64> {
        let delay = self.peek_delay(retry_after_ms)?;
        self.attempt = self.attempt.saturating_add(1);
        Some(delay)
    }

    /// Resets the attempt counter to zero, keeping policy and limit.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

/// Returns `true` when `delays` is monotonic non-decreasing and every
/// entry is at most `cap_ms`. Empty and single-entry slices satisfy
/// the property vacuously, apart from the cap check on that entry.
pub fn check_monotonic_capped(delays: &[u64], cap_ms: u64) -> bool {
    if delays.iter().any(|delay| *delay > cap_ms) {
        return false;
    }
    delays.windows(2).all(|pair| pair[0] <= pair[1])
}

/// Returns `true` when every entry of `delays` is at least
/// `retry_after_ms`, i.e. the hint was respected throughout.
pub fn check_retry_after_respected(delays: &[u64], retry_after_ms: u64) -> bool {
    delays.iter().all(|delay| *delay >= retry_after_ms)
}

/// Parses a retry-after value expressed in whole seconds into
/// milliseconds.
///
/// Surrounding whitespace is ignored. Empty, non-numeric, signed, or
/// overflowing values yield `None` rather than panicking, so a
/// malformed hint simply falls back to the computed backoff.
pub fn parse_retry_after_seconds(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let seconds: u64 = trimmed.parse().ok()?;
    seconds.checked_mul(1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic generator so property-style tests cover
    /// many policies without any external crate or randomness source.
    struct Lcg(u64);

    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }

        fn below(&mut self, bound: u64) -> u64 {
            if bound == 0 {
                0
            } else {
                self.next_u64() % bound
            }
        }

        fn policy(&mut self) -> BackoffPolicy {
            let base = self.below(5_000);
            let max = self.below(120_000);
            let multiplier = self.below(6);
            BackoffPolicy::new(base, max, multiplier)
        }
    }

    #[test]
    fn known_sequence_doubles_until_capped() {
        let policy = BackoffPolicy::new(100, 1_000, 2);
        assert_eq!(
            policy.sequence(7),
            vec![100, 200, 400, 800, 1_000, 1_000, 1_000]
        );
        assert_eq!(policy.delay_for_attempt(0), 100);
        assert_eq!(policy.delay_for_attempt(u32::MAX), 1_000);
    }

    #[test]
    fn degenerate_inputs_are_sanitised_not_panicking() {
        let policy = BackoffPolicy::new(0, 0, 0);
        assert_eq!(policy.base_ms(), 1);
        assert_eq!(policy.max_ms(), 1);
        assert_eq!(policy.multiplier(), 1);
        assert_eq!(policy.sequence(4), vec![1, 1, 1, 1]);

        let inverted = BackoffPolicy::new(500, 10, 3);
        assert_eq!(inverted.max_ms(), 500);
        assert!(inverted.is_monotonic_capped(16));
    }

    #[test]
    fn property_monotonic_and_capped_for_generated_policies() {
        let mut rng = Lcg(0x5eed_0001);
        for _ in 0..500 {
            let policy = rng.policy();
            let delays = policy.sequence(64);
            assert!(
                check_monotonic_capped(&delays, policy.max_ms()),
                "{policy:?}"
            );
            assert!(policy.is_monotonic_capped(64), "{policy:?}");
            for pair in delays.windows(2) {
                assert!(pair[0] <= pair[1], "{policy:?}");
                assert!(pair[1] <= policy.max_ms(), "{policy:?}");
            }
        }
    }

    #[test]
    fn property_delay_never_decreases_with_attempt() {
        let mut rng = Lcg(0x5eed_0002);
        for _ in 0..500 {
            let policy = rng.policy();
            let mut previous = policy.delay_for_attempt(0);
            for attempt in 1..80_u32 {
                let delay = policy.delay_for_attempt(attempt);
                assert!(delay >= previous, "{policy:?} attempt {attempt}");
                assert!(delay <= policy.max_ms(), "{policy:?} attempt {attempt}");
                previous = delay;
            }
            // Far-future attempts stay pinned at or below the cap.
            assert!(policy.delay_for_attempt(u32::MAX) <= policy.max_ms());
            assert!(policy.delay_for_attempt(u32::MAX) >= previous);
        }
    }

    #[test]
    fn property_retry_after_always_respected() {
        let mut rng = Lcg(0x5eed_0003);
        for _ in 0..500 {
            let policy = rng.policy();
            let hint = rng.below(200_000);
            assert!(
                policy.retry_after_respected(48, hint),
                "{policy:?} hint {hint}"
            );
            for attempt in 0..48_u32 {
                let effective = policy.delay_with_retry_after(attempt, Some(hint));
                assert!(effective >= hint, "{policy:?} attempt {attempt}");
                assert!(effective >= policy.delay_for_attempt(attempt));
                // Exact rule: the larger of computed delay and hint.
                assert_eq!(effective, policy.delay_for_attempt(attempt).max(hint));
            }
        }
    }

    #[test]
    fn retry_after_below_computed_delay_changes_nothing() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2);
        assert_eq!(policy.delay_with_retry_after(3, Some(10)), 8_000);
        assert_eq!(policy.delay_with_retry_after(3, None), 8_000);
        assert_eq!(policy.delay_with_retry_after(3, Some(0)), 8_000);
    }

    #[test]
    fn retry_after_above_cap_is_still_respected() {
        let policy = BackoffPolicy::new(100, 1_000, 2);
        // The hint exceeds the cap; respecting it wins over the cap.
        assert_eq!(policy.delay_with_retry_after(10, Some(5_000)), 5_000);
        assert!(check_retry_after_respected(&[5_000, 5_000], 5_000));
        assert!(!check_retry_after_respected(&[5_000, 4_999], 5_000));
        assert!(check_retry_after_respected(&[], 5_000));
    }

    #[test]
    fn property_effective_delay_monotonic_for_fixed_hint() {
        let mut rng = Lcg(0x5eed_0004);
        for _ in 0..300 {
            let policy = rng.policy();
            let hint = rng.below(90_000);
            let mut previous = policy.delay_with_retry_after(0, Some(hint));
            for attempt in 1..64_u32 {
                let delay = policy.delay_with_retry_after(attempt, Some(hint));
                assert!(delay >= previous, "{policy:?} hint {hint}");
                previous = delay;
            }
        }
    }

    #[test]
    fn state_walks_policy_then_exhausts() {
        let policy = BackoffPolicy::new(100, 1_000, 2);
        let mut state = BackoffState::with_max_attempts(policy, 3);
        assert_eq!(state.remaining(), Some(3));
        assert_eq!(state.peek_delay(None), Some(100));
        assert_eq!(state.attempt(), 0, "peek must not consume");
        assert_eq!(state.next_delay(None), Some(100));
        assert_eq!(state.next_delay(Some(5_000)), Some(5_000));
        assert_eq!(state.next_delay(None), Some(400));
        assert!(state.is_exhausted());
        assert_eq!(state.remaining(), Some(0));
        assert_eq!(state.next_delay(None), None);
        assert_eq!(state.attempt(), 3, "exhausted call must not advance");

        state.reset();
        assert_eq!(state.next_delay(None), Some(100));
    }

    #[test]
    fn unbounded_state_never_exhausts_and_stays_capped() {
        let mut state = BackoffState::new(BackoffPolicy::default());
        assert_eq!(state.max_attempts(), None);
        assert_eq!(state.remaining(), None);
        let mut previous = 0_u64;
        for _ in 0..100 {
            let delay = state.next_delay(None).unwrap_or(0);
            assert!(delay >= previous);
            assert!(delay <= DEFAULT_MAX_MS);
            previous = delay;
        }
        assert!(!state.is_exhausted());
        assert_eq!(previous, DEFAULT_MAX_MS);
    }

    #[test]
    fn zero_limit_state_allows_no_retry() {
        let mut state = BackoffState::with_max_attempts(BackoffPolicy::default(), 0);
        assert!(state.is_exhausted());
        assert_eq!(state.peek_delay(Some(1_000)), None);
        assert_eq!(state.next_delay(Some(1_000)), None);
    }

    #[test]
    fn sequence_length_is_bounded_and_empty_is_fine() {
        let policy = BackoffPolicy::default();
        assert!(policy.sequence(0).is_empty());
        assert_eq!(policy.sequence(u32::MAX).len(), MAX_SEQUENCE_LEN as usize);
        assert!(check_monotonic_capped(&[], 10));
        assert!(check_monotonic_capped(&[10], 10));
        assert!(!check_monotonic_capped(&[11], 10));
        assert!(!check_monotonic_capped(&[5, 4], 10));
    }

    #[test]
    fn parse_retry_after_seconds_handles_malformed_input() {
        assert_eq!(parse_retry_after_seconds("2"), Some(2_000));
        assert_eq!(parse_retry_after_seconds("  30 "), Some(30_000));
        assert_eq!(parse_retry_after_seconds("0"), Some(0));
        assert_eq!(parse_retry_after_seconds(""), None);
        assert_eq!(parse_retry_after_seconds("   "), None);
        assert_eq!(parse_retry_after_seconds("-5"), None);
        assert_eq!(parse_retry_after_seconds("1.5"), None);
        assert_eq!(parse_retry_after_seconds("soon"), None);
        assert_eq!(parse_retry_after_seconds("18446744073709551615"), None);
    }

    #[test]
    fn parsed_hint_feeds_effective_delay() {
        let policy = BackoffPolicy::new(100, 1_000, 2);
        let hint = parse_retry_after_seconds("3");
        assert_eq!(policy.delay_with_retry_after(0, hint), 3_000);
        let malformed = parse_retry_after_seconds("garbage");
        assert_eq!(policy.delay_with_retry_after(0, malformed), 100);
    }
}
