//! Weighted voting for combining multiple strategy signals.
//!
//! Several independent signal sources (for example a trend filter, a
//! momentum indicator, and a volatility gate) often disagree. This module
//! combines their opinions into a single decision by weighted vote: each
//! vote carries a direction, a weight expressing how much that source
//! matters, and a confidence in `[0.0, 1.0]` expressing how strongly the
//! source believes its own signal right now.
//!
//! The combined score lies in `[-1.0, 1.0]`, where positive values favour
//! going long and negative values favour going short. Neutral votes dilute
//! the score toward zero instead of being ignored, so a crowd of undecided
//! sources can legitimately suppress a weak directional minority.
//!
//! The module is market-agnostic, performs no I/O, and makes no claim
//! about profitability or accuracy. It only aggregates the votes it is
//! given, deterministically and without panicking on empty or malformed
//! input.

/// Direction favoured by a single signal or by the combined vote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Favour buying / holding a long position.
    Long,
    /// Favour selling / holding a short position.
    Short,
    /// No directional opinion.
    Neutral,
}

impl Direction {
    /// Signed value of the direction: `1.0` long, `-1.0` short, `0.0` neutral.
    pub fn sign(self) -> f64 {
        match self {
            Direction::Long => 1.0,
            Direction::Short => -1.0,
            Direction::Neutral => 0.0,
        }
    }

    /// Opposite direction; `Neutral` maps to itself.
    pub fn opposite(self) -> Direction {
        match self {
            Direction::Long => Direction::Short,
            Direction::Short => Direction::Long,
            Direction::Neutral => Direction::Neutral,
        }
    }

    /// Whether this direction expresses any directional opinion.
    pub fn is_directional(self) -> bool {
        !matches!(self, Direction::Neutral)
    }
}

/// One signal source's vote.
///
/// `weight` is a non-negative relative importance (only ratios between
/// weights matter). `confidence` is clamped to `[0.0, 1.0]` when the vote
/// is evaluated. Votes with a non-finite or non-positive weight, or a
/// non-finite confidence, contribute nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalVote {
    /// Direction this source favours.
    pub direction: Direction,
    /// Relative importance of this source; must be positive to count.
    pub weight: f64,
    /// Strength of conviction, clamped to `[0.0, 1.0]` on use.
    pub confidence: f64,
}

impl SignalVote {
    /// Create a vote from its parts.
    pub fn new(direction: Direction, weight: f64, confidence: f64) -> SignalVote {
        SignalVote {
            direction,
            weight,
            confidence,
        }
    }

    /// Create a fully confident long vote with the given weight.
    pub fn long(weight: f64) -> SignalVote {
        SignalVote::new(Direction::Long, weight, 1.0)
    }

    /// Create a fully confident short vote with the given weight.
    pub fn short(weight: f64) -> SignalVote {
        SignalVote::new(Direction::Short, weight, 1.0)
    }

    /// Create a fully confident neutral vote with the given weight.
    pub fn neutral(weight: f64) -> SignalVote {
        SignalVote::new(Direction::Neutral, weight, 1.0)
    }

    /// Confidence clamped to `[0.0, 1.0]`; non-finite becomes `0.0`.
    pub fn clamped_confidence(&self) -> f64 {
        if self.confidence.is_finite() {
            self.confidence.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Effective weight actually counted: `weight * clamped confidence`.
    ///
    /// Returns `0.0` for non-finite or non-positive weights.
    pub fn effective_weight(&self) -> f64 {
        if !self.weight.is_finite() || self.weight <= 0.0 {
            return 0.0;
        }
        self.weight * self.clamped_confidence()
    }

    /// Effective weight with the direction's sign applied.
    pub fn signed_weight(&self) -> f64 {
        self.direction.sign() * self.effective_weight()
    }

    /// Whether this vote contributes anything to a combined result.
    pub fn counts(&self) -> bool {
        self.effective_weight() > 0.0
    }
}

/// Rules governing when a combined score becomes a directional decision.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoteConfig {
    /// Minimum absolute score, in `[0.0, 1.0]`, required to act.
    pub threshold: f64,
    /// Minimum total effective weight required to act.
    pub min_total_weight: f64,
    /// Minimum number of counting voters required to act.
    pub min_voters: usize,
}

impl Default for VoteConfig {
    fn default() -> VoteConfig {
        VoteConfig {
            threshold: 0.25,
            min_total_weight: 0.0,
            min_voters: 1,
        }
    }
}

impl VoteConfig {
    /// Create a config with the given threshold and default quorum rules.
    pub fn with_threshold(threshold: f64) -> VoteConfig {
        VoteConfig {
            threshold,
            ..VoteConfig::default()
        }
    }

    /// Threshold clamped to `[0.0, 1.0]`; non-finite becomes the default.
    pub fn clamped_threshold(&self) -> f64 {
        if self.threshold.is_finite() {
            self.threshold.clamp(0.0, 1.0)
        } else {
            VoteConfig::default().threshold
        }
    }

    /// Minimum total weight, sanitised to a finite non-negative value.
    pub fn clamped_min_total_weight(&self) -> f64 {
        if self.min_total_weight.is_finite() {
            self.min_total_weight.max(0.0)
        } else {
            0.0
        }
    }
}

/// Outcome of combining a set of votes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoteResult {
    /// Final decision after threshold and quorum rules.
    pub direction: Direction,
    /// Combined score in `[-1.0, 1.0]`; positive favours long.
    pub score: f64,
    /// Total effective weight voting long.
    pub long_weight: f64,
    /// Total effective weight voting short.
    pub short_weight: f64,
    /// Total effective weight voting neutral.
    pub neutral_weight: f64,
    /// Sum of all effective weights.
    pub total_weight: f64,
    /// Number of votes that contributed (effective weight above zero).
    pub voter_count: usize,
    /// Share of total weight held by the largest bloc, in `[0.0, 1.0]`.
    pub agreement: f64,
}

impl VoteResult {
    /// Empty result: neutral, zero score, no voters.
    pub fn empty() -> VoteResult {
        VoteResult {
            direction: Direction::Neutral,
            score: 0.0,
            long_weight: 0.0,
            short_weight: 0.0,
            neutral_weight: 0.0,
            total_weight: 0.0,
            voter_count: 0,
            agreement: 0.0,
        }
    }

    /// Absolute score, a rough strength measure in `[0.0, 1.0]`.
    pub fn strength(&self) -> f64 {
        self.score.abs()
    }

    /// Winning directional margin over the opposing side, as a share of
    /// total weight, in `[0.0, 1.0]`. Zero when there are no voters.
    pub fn margin(&self) -> f64 {
        if self.total_weight <= 0.0 {
            return 0.0;
        }
        (self.long_weight - self.short_weight).abs() / self.total_weight
    }

    /// Share of total weight voting for `direction`, in `[0.0, 1.0]`.
    pub fn share(&self, direction: Direction) -> f64 {
        if self.total_weight <= 0.0 {
            return 0.0;
        }
        let part = match direction {
            Direction::Long => self.long_weight,
            Direction::Short => self.short_weight,
            Direction::Neutral => self.neutral_weight,
        };
        part / self.total_weight
    }

    /// Whether every counting voter agreed on one direction.
    pub fn is_unanimous(&self) -> bool {
        self.voter_count > 0 && (self.agreement - 1.0).abs() <= f64::EPSILON
    }
}

/// Combine `votes` into a single decision under `config`.
///
/// Votes that do not count (see [`SignalVote::counts`]) are ignored. If
/// fewer than `config.min_voters` votes count, or the total effective
/// weight is below `config.min_total_weight`, the decision is
/// [`Direction::Neutral`] regardless of score. Otherwise the decision is
/// long when the score reaches the threshold, short when it reaches the
/// negated threshold, and neutral in between. An empty slice yields
/// [`VoteResult::empty`].
pub fn combine_signals(votes: &[SignalVote], config: &VoteConfig) -> VoteResult {
    let mut result = VoteResult::empty();
    for vote in votes {
        let effective = vote.effective_weight();
        if effective <= 0.0 {
            continue;
        }
        match vote.direction {
            Direction::Long => result.long_weight += effective,
            Direction::Short => result.short_weight += effective,
            Direction::Neutral => result.neutral_weight += effective,
        }
        result.total_weight += effective;
        result.voter_count = result.voter_count.saturating_add(1);
    }

    if result.total_weight <= 0.0 {
        return VoteResult::empty();
    }

    let raw_score = (result.long_weight - result.short_weight) / result.total_weight;
    result.score = raw_score.clamp(-1.0, 1.0);
    let largest = result
        .long_weight
        .max(result.short_weight)
        .max(result.neutral_weight);
    result.agreement = (largest / result.total_weight).clamp(0.0, 1.0);

    let voters_ok = result.voter_count >= config.min_voters;
    let weight_ok = result.total_weight >= config.clamped_min_total_weight();
    if !voters_ok || !weight_ok {
        result.direction = Direction::Neutral;
        return result;
    }

    let threshold = config.clamped_threshold();
    result.direction = if result.score >= threshold && result.score > 0.0 {
        Direction::Long
    } else if result.score <= -threshold && result.score < 0.0 {
        Direction::Short
    } else {
        Direction::Neutral
    };
    result
}

/// Combine votes with the default [`VoteConfig`].
pub fn combine_signals_default(votes: &[SignalVote]) -> VoteResult {
    combine_signals(votes, &VoteConfig::default())
}

/// Combined score in `[-1.0, 1.0]` ignoring threshold and quorum rules.
///
/// Returns `0.0` when no vote counts.
pub fn weighted_score(votes: &[SignalVote]) -> f64 {
    let mut signed = 0.0;
    let mut total = 0.0;
    for vote in votes {
        signed += vote.signed_weight();
        total += vote.effective_weight();
    }
    if total <= 0.0 {
        return 0.0;
    }
    (signed / total).clamp(-1.0, 1.0)
}

/// Effective weights normalised to sum to `1.0`, in input order.
///
/// Non-counting votes map to `0.0`. If no vote counts, every entry is
/// `0.0` (the vector still has the same length as the input).
pub fn normalized_weights(votes: &[SignalVote]) -> Vec<f64> {
    let total: f64 = votes.iter().map(|vote| vote.effective_weight()).sum();
    if total <= 0.0 {
        return vec![0.0; votes.len()];
    }
    votes
        .iter()
        .map(|vote| vote.effective_weight() / total)
        .collect()
}

/// Stateful collector that accumulates votes and decides on demand.
#[derive(Debug, Clone, PartialEq)]
pub struct SignalVoter {
    /// Rules applied when deciding.
    pub config: VoteConfig,
    /// Votes collected so far.
    pub votes: Vec<SignalVote>,
}

impl Default for SignalVoter {
    fn default() -> SignalVoter {
        SignalVoter::new(VoteConfig::default())
    }
}

impl SignalVoter {
    /// Create an empty voter using `config`.
    pub fn new(config: VoteConfig) -> SignalVoter {
        SignalVoter {
            config,
            votes: Vec::new(),
        }
    }

    /// Add one vote.
    pub fn add(&mut self, vote: SignalVote) {
        self.votes.push(vote);
    }

    /// Add a fully confident vote in `direction` with `weight`.
    pub fn add_direction(&mut self, direction: Direction, weight: f64) {
        self.add(SignalVote::new(direction, weight, 1.0));
    }

    /// Add every vote from `votes`.
    pub fn extend(&mut self, votes: &[SignalVote]) {
        self.votes.extend_from_slice(votes);
    }

    /// Remove all collected votes.
    pub fn clear(&mut self) {
        self.votes.clear();
    }

    /// Number of votes collected, including ones that will not count.
    pub fn len(&self) -> usize {
        self.votes.len()
    }

    /// Whether no votes have been collected.
    pub fn is_empty(&self) -> bool {
        self.votes.is_empty()
    }

    /// Decide from the votes collected so far, without clearing them.
    pub fn decide(&self) -> VoteResult {
        combine_signals(&self.votes, &self.config)
    }

    /// Decide, then clear the collected votes for the next round.
    pub fn decide_and_clear(&mut self) -> VoteResult {
        let result = self.decide();
        self.clear();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn weighted_majority_wins() {
        let votes = [
            SignalVote::long(2.0),
            SignalVote::long(1.0),
            SignalVote::short(1.0),
        ];
        let result = combine_signals_default(&votes);
        assert_eq!(result.direction, Direction::Long);
        assert_close(result.score, 0.5);
        assert_close(result.long_weight, 3.0);
        assert_close(result.short_weight, 1.0);
        assert_eq!(result.voter_count, 3);
        assert_close(result.agreement, 0.75);
        assert_close(result.share(Direction::Short), 0.25);
        assert_close(result.margin(), 0.5);
        assert!(!result.is_unanimous());
    }

    #[test]
    fn confidence_scales_effective_weight() {
        let votes = [
            SignalVote::new(Direction::Long, 4.0, 0.25),
            SignalVote::new(Direction::Short, 1.0, 1.0),
        ];
        let result = combine_signals_default(&votes);
        assert_close(result.score, 0.0);
        assert_eq!(result.direction, Direction::Neutral);
        assert_close(weighted_score(&votes), 0.0);
        let weights = normalized_weights(&votes);
        assert_eq!(weights.len(), 2);
        assert_close(weights[0], 0.5);
        assert_close(weights[1], 0.5);
    }

    #[test]
    fn neutral_votes_dilute_score() {
        let votes = [SignalVote::long(1.0), SignalVote::neutral(3.0)];
        let result = combine_signals_default(&votes);
        assert_close(result.score, 0.25);
        assert_eq!(result.direction, Direction::Long);
        let stricter = VoteConfig::with_threshold(0.5);
        assert_eq!(
            combine_signals(&votes, &stricter).direction,
            Direction::Neutral
        );
    }

    #[test]
    fn empty_and_invalid_inputs_are_neutral() {
        let empty = combine_signals_default(&[]);
        assert_eq!(empty.direction, Direction::Neutral);
        assert_close(empty.score, 0.0);
        assert_eq!(empty.voter_count, 0);
        assert_close(empty.margin(), 0.0);
        assert_close(empty.share(Direction::Long), 0.0);

        let invalid = [
            SignalVote::new(Direction::Long, 0.0, 1.0),
            SignalVote::new(Direction::Long, -2.0, 1.0),
            SignalVote::new(Direction::Long, f64::NAN, 1.0),
            SignalVote::new(Direction::Long, 1.0, f64::INFINITY),
            SignalVote::new(Direction::Short, f64::INFINITY, 1.0),
        ];
        let result = combine_signals_default(&invalid);
        assert_eq!(result.direction, Direction::Neutral);
        assert_eq!(result.voter_count, 0);
        assert_close(weighted_score(&invalid), 0.0);
        assert_eq!(normalized_weights(&invalid), vec![0.0; 5]);
    }

    #[test]
    fn quorum_rules_block_thin_votes() {
        let votes = [SignalVote::long(1.0)];
        let config = VoteConfig {
            threshold: 0.25,
            min_total_weight: 2.0,
            min_voters: 2,
        };
        let result = combine_signals(&votes, &config);
        assert_eq!(result.direction, Direction::Neutral);
        assert_close(result.score, 1.0);
        assert!(result.is_unanimous());
    }

    #[test]
    fn voter_collects_and_clears() {
        let mut voter = SignalVoter::default();
        assert!(voter.is_empty());
        voter.add_direction(Direction::Short, 3.0);
        voter.extend(&[SignalVote::long(1.0)]);
        assert_eq!(voter.len(), 2);
        let result = voter.decide_and_clear();
        assert_eq!(result.direction, Direction::Short);
        assert_close(result.score, -0.5);
        assert!(voter.is_empty());
        assert_eq!(Direction::Long.opposite(), Direction::Short);
        assert!(Direction::Short.is_directional());
        assert!(!Direction::Neutral.is_directional());
    }
}
