//! Walk-forward train/test index ranges with warmup handling.
//!
//! Step 4 uses recorded BTCUSDT 15-minute candles (96 bars/day):
//! train 30 days, test 7 days, step 7 days. All ranges are half-open
//! `[start, end)` indices into the candle series.
//!
//! Warmup: an indicator such as a 100-bar slow MA needs `warmup_bars`
//! closed bars before its first signal. Those bars are *seen* but not
//! scored. Inside train, the first `warmup_bars` train bars are warmup
//! and only the remainder is scored. For test, warmup is the tail of
//! train immediately before `test.start` — already-closed bars, so
//! using them is not look-ahead, and they are never scored as test.
//!
//! Invariants: train and test of a fold never overlap, test starts
//! exactly where train ends, and (when `step_bars >= test_bars`) test
//! ranges of different folds never overlap. This module only computes
//! indices; it makes no claim about strategy performance.

/// Bars per day for 15-minute candles.
pub const BARS_PER_DAY_15M: usize = 96;
/// Default train length: 30 days of 15-minute bars.
pub const DEFAULT_TRAIN_BARS: usize = 30 * BARS_PER_DAY_15M;
/// Default test length: 7 days of 15-minute bars.
pub const DEFAULT_TEST_BARS: usize = 7 * BARS_PER_DAY_15M;
/// Default step between folds: 7 days of 15-minute bars.
pub const DEFAULT_STEP_BARS: usize = 7 * BARS_PER_DAY_15M;
/// Default warmup: longest slow-MA period in the Step 4 grid.
pub const DEFAULT_WARMUP_BARS: usize = 100;

/// Half-open index range `[start, end)` into a candle series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexRange {
    /// First index (inclusive).
    pub start: usize,
    /// End index (exclusive).
    pub end: usize,
}

impl IndexRange {
    /// Creates a range; `end < start` is normalised to empty at `start`.
    pub fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end: end.max(start),
        }
    }

    /// Number of indices in the range.
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    /// Whether the range contains no indices.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    /// Whether `index` lies inside the range.
    pub fn contains(&self, index: usize) -> bool {
        index >= self.start && index < self.end
    }

    /// Whether this range shares any index with `other`.
    pub fn overlaps(&self, other: &IndexRange) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Whether this range ends exactly where `other` starts.
    pub fn is_adjacent_before(&self, other: &IndexRange) -> bool {
        self.end == other.start
    }
}

/// Configuration for generating walk-forward folds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WfSplitConfig {
    /// Total bars available in the series.
    pub total_bars: usize,
    /// Train bars per fold (including its warmup prefix).
    pub train_bars: usize,
    /// Test (out-of-sample) bars per fold.
    pub test_bars: usize,
    /// Bars the train window advances between folds.
    pub step_bars: usize,
    /// Indicator warmup bars (seen, not scored).
    pub warmup_bars: usize,
}

impl WfSplitConfig {
    /// Step 4 defaults (30d/7d/7d, warmup 100) for `total_bars` bars.
    pub fn step4_default(total_bars: usize) -> Self {
        Self {
            total_bars,
            train_bars: DEFAULT_TRAIN_BARS,
            test_bars: DEFAULT_TEST_BARS,
            step_bars: DEFAULT_STEP_BARS,
            warmup_bars: DEFAULT_WARMUP_BARS,
        }
    }

    /// Validates lengths; warmup must leave scored train bars.
    pub fn validate(&self) -> Result<(), SplitError> {
        if self.train_bars == 0 || self.test_bars == 0 || self.step_bars == 0 {
            return Err(SplitError::ZeroLength);
        }
        if self.warmup_bars >= self.train_bars {
            return Err(SplitError::WarmupTooLong);
        }
        Ok(())
    }
}

/// Why fold generation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitError {
    /// Train, test, or step length was zero.
    ZeroLength,
    /// Warmup would consume the whole train window.
    WarmupTooLong,
    /// Index arithmetic overflowed `usize`.
    Overflow,
}

/// One walk-forward fold: disjoint, adjacent train and test ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldSplit {
    /// Zero-based fold number.
    pub index: usize,
    /// Train range, including its warmup prefix.
    pub train: IndexRange,
    /// Test (out-of-sample) range, starting at `train.end`.
    pub test: IndexRange,
    /// Warmup bars required before a signal can be scored.
    pub warmup_bars: usize,
}

impl FoldSplit {
    /// Train warmup prefix: seen by indicators, not scored.
    pub fn train_warmup(&self) -> IndexRange {
        IndexRange::new(self.train.start, self.train.start + self.warmup_bars)
    }

    /// Scored part of train, after the warmup prefix.
    pub fn train_scored(&self) -> IndexRange {
        IndexRange::new(self.train.start + self.warmup_bars, self.train.end)
    }

    /// Warmup bars for test: the tail of train before `test.start`.
    /// Already closed when test begins, so this is not look-ahead;
    /// these indices belong to train and are never scored as test.
    pub fn test_warmup(&self) -> IndexRange {
        IndexRange::new(self.test.start.saturating_sub(self.warmup_bars), self.test.start)
    }

    /// Checks this fold's invariants: non-empty, adjacent, disjoint,
    /// warmup fits inside train, test warmup lies inside train.
    pub fn invariants_hold(&self) -> bool {
        !self.train.is_empty()
            && !self.test.is_empty()
            && self.train.is_adjacent_before(&self.test)
            && !self.train.overlaps(&self.test)
            && self.warmup_bars < self.train.len()
            && self.test_warmup().start >= self.train.start
            && !self.test_warmup().overlaps(&self.test)
            && !self.train_scored().is_empty()
    }
}

/// Number of complete folds that fit in the configured series.
/// A trailing partial test window is dropped, never shortened.
pub fn fold_count(config: &WfSplitConfig) -> usize {
    let window = match config.train_bars.checked_add(config.test_bars) {
        Some(w) if config.step_bars > 0 => w,
        _ => return 0,
    };
    if config.total_bars < window {
        return 0;
    }
    1 + (config.total_bars - window) / config.step_bars
}

/// Generates all complete folds, in order. Later folds may reuse
/// earlier test bars as train bars (that is normal walk-forward);
/// a fold's own train/test never overlap.
pub fn generate_folds(config: &WfSplitConfig) -> Result<Vec<FoldSplit>, SplitError> {
    config.validate()?;
    let count = fold_count(config);
    let mut folds = Vec::with_capacity(count);
    for index in 0..count {
        let train_start = index
            .checked_mul(config.step_bars)
            .ok_or(SplitError::Overflow)?;
        let train_end = train_start
            .checked_add(config.train_bars)
            .ok_or(SplitError::Overflow)?;
        let test_end = train_end
            .checked_add(config.test_bars)
            .ok_or(SplitError::Overflow)?;
        folds.push(FoldSplit {
            index,
            train: IndexRange::new(train_start, train_end),
            test: IndexRange::new(train_end, test_end),
            warmup_bars: config.warmup_bars,
        });
    }
    Ok(folds)
}

/// True when every fold satisfies its invariants and no two test
/// ranges overlap (each out-of-sample bar is scored at most once).
pub fn check_no_overlap(folds: &[FoldSplit]) -> bool {
    if !folds.iter().all(FoldSplit::invariants_hold) {
        return false;
    }
    for (i, a) in folds.iter().enumerate() {
        for b in &folds[i + 1..] {
            if a.test.overlaps(&b.test) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step4_defaults_match_spec() {
        let cfg = WfSplitConfig::step4_default(8_736);
        assert_eq!(cfg.train_bars, 2_880);
        assert_eq!(cfg.test_bars, 672);
        assert_eq!(cfg.step_bars, 672);
        assert_eq!(cfg.warmup_bars, 100);
    }

    #[test]
    fn recorded_series_yields_eight_folds() {
        // 8,736 recorded bars: last complete test ends at 8,256.
        let folds = generate_folds(&WfSplitConfig::step4_default(8_736))
            .expect("valid config");
        assert_eq!(folds.len(), 8);
        assert_eq!(folds[0].train, IndexRange::new(0, 2_880));
        assert_eq!(folds[0].test, IndexRange::new(2_880, 3_552));
        assert_eq!(folds[7].train, IndexRange::new(4_704, 7_584));
        assert_eq!(folds[7].test, IndexRange::new(7_584, 8_256));
    }

    #[test]
    fn train_and_test_never_overlap() {
        let folds = generate_folds(&WfSplitConfig::step4_default(8_736))
            .expect("valid config");
        assert!(check_no_overlap(&folds));
        for fold in &folds {
            assert!(!fold.train.overlaps(&fold.test));
            assert_eq!(fold.train.end, fold.test.start);
        }
    }

    #[test]
    fn test_ranges_are_pairwise_disjoint_and_adjacent() {
        let folds = generate_folds(&WfSplitConfig::step4_default(8_736))
            .expect("valid config");
        for pair in folds.windows(2) {
            assert!(pair[0].test.is_adjacent_before(&pair[1].test));
        }
        let oos: usize = folds.iter().map(|f| f.test.len()).sum();
        assert_eq!(oos, 8 * 672);
    }

    #[test]
    fn warmup_prefix_is_seen_not_scored() {
        let folds = generate_folds(&WfSplitConfig::step4_default(8_736))
            .expect("valid config");
        let fold = folds[0];
        assert_eq!(fold.train_warmup(), IndexRange::new(0, 100));
        assert_eq!(fold.train_scored(), IndexRange::new(100, 2_880));
        assert!(!fold.train_warmup().overlaps(&fold.train_scored()));
    }

    #[test]
    fn test_warmup_comes_from_train_tail() {
        let folds = generate_folds(&WfSplitConfig::step4_default(8_736))
            .expect("valid config");
        let fold = folds[1];
        assert_eq!(fold.test_warmup(), IndexRange::new(3_452, 3_552));
        assert!(fold.train.contains(fold.test_warmup().start));
        assert!(!fold.test_warmup().overlaps(&fold.test));
    }

    #[test]
    fn partial_trailing_fold_is_dropped() {
        // One bar short of a full first window: no folds at all.
        let cfg = WfSplitConfig::step4_default(2_880 + 672 - 1);
        assert_eq!(fold_count(&cfg), 0);
        assert!(generate_folds(&cfg).expect("valid config").is_empty());
        // Exactly one window: exactly one fold.
        let cfg = WfSplitConfig::step4_default(2_880 + 672);
        assert_eq!(fold_count(&cfg), 1);
    }

    #[test]
    fn invalid_configs_are_rejected() {
        let mut cfg = WfSplitConfig::step4_default(8_736);
        cfg.step_bars = 0;
        assert_eq!(generate_folds(&cfg), Err(SplitError::ZeroLength));
        let mut cfg = WfSplitConfig::step4_default(8_736);
        cfg.warmup_bars = cfg.train_bars;
        assert_eq!(generate_folds(&cfg), Err(SplitError::WarmupTooLong));
    }

    #[test]
    fn overlapping_test_ranges_fail_the_check() {
        // Step smaller than test makes test ranges overlap.
        let cfg = WfSplitConfig {
            total_bars: 1_000,
            train_bars: 100,
            test_bars: 50,
            step_bars: 10,
            warmup_bars: 5,
        };
        let folds = generate_folds(&cfg).expect("valid config");
        assert!(!folds.is_empty());
        assert!(!check_no_overlap(&folds));
    }

    #[test]
    fn range_basics() {
        let r = IndexRange::new(5, 3);
        assert!(r.is_empty());
        assert_eq!(r.len(), 0);
        let r = IndexRange::new(5, 8);
        assert!(r.contains(5) && r.contains(7) && !r.contains(8));
    }
}
