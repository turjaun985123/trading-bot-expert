//! Signal combination invariants.
//!
//! A small, market-agnostic model for combining directional signals and for
//! checking the algebraic properties any sane combination rule must keep:
//! boundedness, neutral identity, scale invariance, permutation invariance,
//! sign symmetry, and monotonicity. Scores live in `[-1.0, 1.0]`, where a
//! positive score leans long, a negative score leans short, and zero is
//! flat. Non-finite inputs are sanitized rather than propagated, and empty
//! input combines to a flat, zero-weight result instead of panicking.
//!
//! This module makes no claim about predictive accuracy or profitability;
//! it only defines how signals are combined and verifies that the
//! combination behaves consistently.

/// Default tolerance used when comparing combined scores.
pub const EPSILON: f64 = 1e-9;

/// Direction implied by a score once a dead-band threshold is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Score is above the positive threshold.
    Long,
    /// Score is below the negative threshold.
    Short,
    /// Score is inside the dead band (or input was invalid).
    Flat,
}

impl Direction {
    /// Canonical score for this direction: `1.0`, `-1.0`, or `0.0`.
    pub fn score(self) -> f64 {
        match self {
            Direction::Long => 1.0,
            Direction::Short => -1.0,
            Direction::Flat => 0.0,
        }
    }

    /// Classify `score` using a symmetric dead band of half-width
    /// `threshold`. A non-finite score or threshold yields [`Direction::Flat`].
    pub fn from_score(score: f64, threshold: f64) -> Self {
        if !score.is_finite() || !threshold.is_finite() {
            return Direction::Flat;
        }
        let band = threshold.abs().min(1.0);
        if score > band {
            Direction::Long
        } else if score < -band {
            Direction::Short
        } else {
            Direction::Flat
        }
    }

    /// The opposite direction; `Flat` maps to itself.
    pub fn opposite(self) -> Self {
        match self {
            Direction::Long => Direction::Short,
            Direction::Short => Direction::Long,
            Direction::Flat => Direction::Flat,
        }
    }
}

/// Clamp a score into `[-1.0, 1.0]`, mapping non-finite values to `0.0`.
pub fn sanitize_score(score: f64) -> f64 {
    if !score.is_finite() {
        return 0.0;
    }
    score.clamp(-1.0, 1.0)
}

/// Clamp a weight-like value into `[0.0, f64::MAX]`-style non-negative range,
/// mapping non-finite or negative values to `0.0`. Values are capped at
/// `1e12` so products of two sanitized values cannot overflow to infinity.
pub fn sanitize_nonnegative(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    value.min(1e12)
}

/// Clamp a confidence value into `[0.0, 1.0]`, mapping non-finite to `0.0`.
pub fn sanitize_confidence(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

/// One directional signal with a relative weight and a confidence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Signal {
    /// Directional score in `[-1.0, 1.0]`.
    pub score: f64,
    /// Relative importance; non-negative.
    pub weight: f64,
    /// Confidence in `[0.0, 1.0]`, scaling the effective weight.
    pub confidence: f64,
}

impl Signal {
    /// Build a signal, sanitizing every field into its valid range.
    pub fn new(score: f64, weight: f64, confidence: f64) -> Self {
        Self {
            score: sanitize_score(score),
            weight: sanitize_nonnegative(weight),
            confidence: sanitize_confidence(confidence),
        }
    }

    /// A neutral signal: zero score and zero weight, so it can never move
    /// a combination.
    pub fn neutral() -> Self {
        Self {
            score: 0.0,
            weight: 0.0,
            confidence: 0.0,
        }
    }

    /// Weight actually used in combination: `weight * confidence`.
    pub fn effective_weight(self) -> f64 {
        sanitize_nonnegative(self.weight) * sanitize_confidence(self.confidence)
    }

    /// Signed contribution to a weighted sum: `score * effective_weight`.
    pub fn contribution(self) -> f64 {
        sanitize_score(self.score) * self.effective_weight()
    }

    /// True when this signal cannot move a combination (within `epsilon`).
    pub fn is_neutral(self, epsilon: f64) -> bool {
        let mut eps = EPSILON;
        if epsilon.is_finite() && epsilon > 0.0 {
            eps = epsilon;
        }
        self.effective_weight() <= eps || sanitize_score(self.score).abs() <= eps
    }

    /// The same signal with its score negated.
    pub fn negated(self) -> Self {
        Self::new(-sanitize_score(self.score), self.weight, self.confidence)
    }

    /// The same signal with its weight scaled by a non-negative factor.
    pub fn scaled(self, factor: f64) -> Self {
        Self::new(
            self.score,
            sanitize_nonnegative(self.weight) * sanitize_nonnegative(factor),
            self.confidence,
        )
    }
}

/// Result of combining a set of signals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombinedSignal {
    /// Weighted-average score in `[-1.0, 1.0]`; `0.0` when weightless.
    pub score: f64,
    /// Sum of effective weights that went into the combination.
    pub total_weight: f64,
    /// Number of input signals (including neutral ones).
    pub count: usize,
    /// Fraction of effective weight agreeing with the combined direction,
    /// in `[0.0, 1.0]`; `0.0` when there is no effective weight.
    pub agreement: f64,
}

impl CombinedSignal {
    /// The empty combination: flat score, no weight, no agreement.
    pub fn empty() -> Self {
        Self {
            score: 0.0,
            total_weight: 0.0,
            count: 0,
            agreement: 0.0,
        }
    }

    /// Direction of the combined score under a dead-band `threshold`.
    pub fn direction(self, threshold: f64) -> Direction {
        Direction::from_score(self.score, threshold)
    }
}

/// Combine signals by effective-weight average.
///
/// Invariants: the score stays in `[-1.0, 1.0]`, neutral signals do not
/// change it, scaling every weight by the same positive factor does not
/// change it, input order does not matter (up to float rounding), negating
/// every score negates the result, and raising any score never lowers it.
pub fn combine_weighted(signals: &[Signal]) -> CombinedSignal {
    let mut weighted_sum = 0.0_f64;
    let mut total_weight = 0.0_f64;
    for signal in signals {
        weighted_sum += signal.contribution();
        total_weight += signal.effective_weight();
    }
    if !total_weight.is_finite() || total_weight <= 0.0 {
        return CombinedSignal {
            score: 0.0,
            total_weight: 0.0,
            count: signals.len(),
            agreement: 0.0,
        };
    }
    let score = sanitize_score(weighted_sum / total_weight);
    CombinedSignal {
        score,
        total_weight,
        count: signals.len(),
        agreement: agreement_ratio(signals, score),
    }
}

/// Fraction of effective weight whose sign agrees with `combined_score`.
/// When the combined score is flat, agreement is the flat weight fraction.
pub fn agreement_ratio(signals: &[Signal], combined_score: f64) -> f64 {
    let score = sanitize_score(combined_score);
    let mut agreeing = 0.0_f64;
    let mut total = 0.0_f64;
    for signal in signals {
        let weight = signal.effective_weight();
        total += weight;
        let s = sanitize_score(signal.score);
        let agrees = if score > EPSILON {
            s > EPSILON
        } else if score < -EPSILON {
            s < -EPSILON
        } else {
            s.abs() <= EPSILON
        };
        if agrees {
            agreeing += weight;
        }
    }
    if !total.is_finite() || total <= 0.0 {
        0.0
    } else {
        sanitize_confidence(agreeing / total)
    }
}

/// Majority direction by effective weight under a dead-band `threshold`.
/// Ties (within [`EPSILON`]) resolve to [`Direction::Flat`].
pub fn combine_majority(signals: &[Signal], threshold: f64) -> Direction {
    let mut long_weight = 0.0_f64;
    let mut short_weight = 0.0_f64;
    for signal in signals {
        match Direction::from_score(signal.score, threshold) {
            Direction::Long => long_weight += signal.effective_weight(),
            Direction::Short => short_weight += signal.effective_weight(),
            Direction::Flat => {}
        }
    }
    if long_weight > short_weight + EPSILON {
        Direction::Long
    } else if short_weight > long_weight + EPSILON {
        Direction::Short
    } else {
        Direction::Flat
    }
}

/// Rescale weights so effective weights sum to `1.0`, preserving scores and
/// confidences. Weightless input is returned sanitized but otherwise as-is.
pub fn normalize_weights(signals: &[Signal]) -> Vec<Signal> {
    let total: f64 = signals.iter().map(|s| s.effective_weight()).sum();
    if !total.is_finite() || total <= 0.0 {
        return signals
            .iter()
            .map(|s| Signal::new(s.score, s.weight, s.confidence))
            .collect();
    }
    signals
        .iter()
        .map(|s| {
            let confidence = sanitize_confidence(s.confidence);
            // Keep confidence, divide weight so weight*confidence sums to 1.
            let weight = if confidence > 0.0 {
                s.effective_weight() / (total * confidence)
            } else {
                0.0
            };
            Signal::new(s.score, weight, confidence)
        })
        .collect()
}

/// Invariant: a combined score and agreement always stay in range.
pub fn invariant_bounded(signals: &[Signal]) -> bool {
    let combined = combine_weighted(signals);
    combined.score.is_finite()
        && (-1.0..=1.0).contains(&combined.score)
        && combined.agreement.is_finite()
        && (0.0..=1.0).contains(&combined.agreement)
        && combined.total_weight.is_finite()
        && combined.total_weight >= 0.0
        && combined.count == signals.len()
}

/// Invariant: appending a neutral signal never changes the combined score.
pub fn invariant_neutral_identity(signals: &[Signal]) -> bool {
    let base = combine_weighted(signals).score;
    let mut extended = signals.to_vec();
    extended.push(Signal::neutral());
    extended.push(Signal::new(0.9, 0.0, 1.0));
    (combine_weighted(&extended).score - base).abs() <= 1e-9
}

/// Invariant: scaling every weight by the same positive factor keeps the
/// combined score unchanged.
pub fn invariant_scale_invariance(signals: &[Signal], factor: f64) -> bool {
    if !factor.is_finite() || factor <= 0.0 {
        return true;
    }
    let base = combine_weighted(signals).score;
    let scaled: Vec<Signal> = signals.iter().map(|s| s.scaled(factor)).collect();
    (combine_weighted(&scaled).score - base).abs() <= 1e-9
}

/// Invariant: reversing input order keeps the combined score unchanged
/// (up to floating-point summation rounding).
pub fn invariant_permutation(signals: &[Signal]) -> bool {
    let base = combine_weighted(signals).score;
    let reversed: Vec<Signal> = signals.iter().rev().copied().collect();
    (combine_weighted(&reversed).score - base).abs() <= 1e-9
}

/// Invariant: negating every score negates the combined score.
pub fn invariant_sign_symmetry(signals: &[Signal]) -> bool {
    let base = combine_weighted(signals).score;
    let negated: Vec<Signal> = signals.iter().map(|s| s.negated()).collect();
    (combine_weighted(&negated).score + base).abs() <= 1e-9
}

/// Invariant: raising any single signal's score never lowers the combined
/// score, and lowering any single score never raises it.
pub fn invariant_monotonicity(signals: &[Signal]) -> bool {
    let base = combine_weighted(signals).score;
    for index in 0..signals.len() {
        let original = signals[index];
        let mut raised = signals.to_vec();
        raised[index] = Signal::new(
            sanitize_score(original.score) + 0.25,
            original.weight,
            original.confidence,
        );
        if combine_weighted(&raised).score < base - 1e-9 {
            return false;
        }
        let mut lowered = signals.to_vec();
        lowered[index] = Signal::new(
            sanitize_score(original.score) - 0.25,
            original.weight,
            original.confidence,
        );
        if combine_weighted(&lowered).score > base + 1e-9 {
            return false;
        }
    }
    true
}

/// Outcome of running every invariant check over one signal set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvariantReport {
    /// Combined output stayed in range.
    pub bounded: bool,
    /// Neutral signals did not move the result.
    pub neutral_identity: bool,
    /// Uniform weight scaling did not move the result.
    pub scale_invariance: bool,
    /// Input order did not move the result.
    pub permutation: bool,
    /// Negating all scores negated the result.
    pub sign_symmetry: bool,
    /// Raising/lowering a score moved the result the same way (or not at all).
    pub monotonicity: bool,
}

impl InvariantReport {
    /// True when every invariant held.
    pub fn all_passed(self) -> bool {
        self.bounded
            && self.neutral_identity
            && self.scale_invariance
            && self.permutation
            && self.sign_symmetry
            && self.monotonicity
    }

    /// Number of invariants that held, from `0` to `6`.
    pub fn passed_count(self) -> usize {
        [
            self.bounded,
            self.neutral_identity,
            self.scale_invariance,
            self.permutation,
            self.sign_symmetry,
            self.monotonicity,
        ]
        .iter()
        .filter(|held| **held)
        .count()
    }
}

/// Run all invariant checks over `signals`.
pub fn check_all_invariants(signals: &[Signal]) -> InvariantReport {
    InvariantReport {
        bounded: invariant_bounded(signals),
        neutral_identity: invariant_neutral_identity(signals),
        scale_invariance: invariant_scale_invariance(signals, 2.5),
        permutation: invariant_permutation(signals),
        sign_symmetry: invariant_sign_symmetry(signals),
        monotonicity: invariant_monotonicity(signals),
    }
}

/// Deterministic linear congruential generator for reproducible samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Start a generator from `seed` (zero is remapped to a fixed constant).
    pub fn new(seed: u64) -> Self {
        let mut state = seed;
        if state == 0 {
            state = 0x9E37_79B9_7F4A_7C15;
        }
        Self { state }
    }

    /// Next pseudo-random `u64`, using wrapping arithmetic.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Xorshift the high bits down for better low-bit quality.
        let mut x = self.state;
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
        x ^= x >> 33;
        x
    }

    /// Next pseudo-random `f64` in `[0.0, 1.0)`.
    pub fn next_unit(&mut self) -> f64 {
        // Top 53 bits give a uniformly distributed double in [0, 1).
        let bits = self.next_u64() >> 11;
        bits as f64 / (1_u64 << 53) as f64
    }

    /// Next pseudo-random `f64` in `[-1.0, 1.0)`.
    pub fn next_signed(&mut self) -> f64 {
        self.next_unit() * 2.0 - 1.0
    }
}

/// Generate `count` deterministic sample signals from `seed`, with scores in
/// `[-1.0, 1.0)`, weights in `[0.0, 4.0)`, and confidences in `[0.0, 1.0)`.
pub fn sample_signals(seed: u64, count: usize) -> Vec<Signal> {
    let mut rng = Lcg::new(seed);
    let mut signals = Vec::with_capacity(count);
    for _ in 0..count {
        signals.push(Signal::new(
            rng.next_signed(),
            rng.next_unit() * 4.0,
            rng.next_unit(),
        ));
    }
    signals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() <= 1e-9
    }

    #[test]
    fn weighted_average_matches_hand_computation() {
        let signals = [
            Signal::new(1.0, 1.0, 1.0),
            Signal::new(-1.0, 1.0, 1.0),
            Signal::new(0.5, 2.0, 0.5),
        ];
        let combined = combine_weighted(&signals);
        // Contributions: 1, -1, 0.5; effective weights: 1, 1, 1.
        assert!(approx(combined.score, 0.5 / 3.0));
        assert!(approx(combined.total_weight, 3.0));
        assert_eq!(combined.count, 3);
        assert!(approx(combined.agreement, 2.0 / 3.0));
        assert_eq!(combined.direction(0.1), Direction::Long);
        assert_eq!(combine_majority(&signals, 0.1), Direction::Long);
    }

    #[test]
    fn empty_and_invalid_inputs_stay_flat() {
        let empty = combine_weighted(&[]);
        assert!(approx(empty.score, 0.0));
        assert!(approx(empty.total_weight, 0.0));
        assert_eq!(empty.count, 0);
        assert_eq!(empty.direction(0.0), Direction::Flat);
        assert_eq!(combine_majority(&[], 0.1), Direction::Flat);

        let invalid = [
            Signal::new(f64::NAN, f64::INFINITY, f64::NAN),
            Signal::new(5.0, -3.0, 7.0),
        ];
        let combined = combine_weighted(&invalid);
        assert!(combined.score.is_finite());
        assert!((-1.0..=1.0).contains(&combined.score));
        assert!(Signal::neutral().is_neutral(EPSILON));
        assert_eq!(Direction::from_score(f64::NAN, 0.1), Direction::Flat);
    }

    #[test]
    fn invariants_hold_for_sampled_signal_sets() {
        for seed in 1_u64..=40 {
            for count in [0_usize, 1, 2, 5, 17] {
                let signals = sample_signals(seed, count);
                let report = check_all_invariants(&signals);
                assert!(report.all_passed(), "seed {seed} count {count}: {report:?}");
                assert_eq!(report.passed_count(), 6);
            }
        }
    }

    #[test]
    fn normalize_weights_sums_to_one_and_preserves_score() {
        let signals = sample_signals(42, 9);
        let normalized = normalize_weights(&signals);
        let total: f64 = normalized.iter().map(|s| s.effective_weight()).sum();
        assert!(approx(total, 1.0));
        let before = combine_weighted(&signals).score;
        let after = combine_weighted(&normalized).score;
        assert!((before - after).abs() <= 1e-9);
        assert!(normalize_weights(&[]).is_empty());
    }

    #[test]
    fn majority_ties_and_direction_helpers() {
        let tied = [Signal::new(0.8, 1.0, 1.0), Signal::new(-0.8, 1.0, 1.0)];
        assert_eq!(combine_majority(&tied, 0.1), Direction::Flat);
        assert!(approx(Direction::Long.score(), 1.0));
        assert!(approx(Direction::Short.opposite().score(), 1.0));
        assert_eq!(Direction::Flat.opposite(), Direction::Flat);
        assert_eq!(Direction::from_score(0.05, 0.1), Direction::Flat);
        assert_eq!(Direction::from_score(-0.5, 0.1), Direction::Short);
    }
}
