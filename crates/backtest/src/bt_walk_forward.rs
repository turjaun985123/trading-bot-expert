//! Walk-forward split generation for backtesting.
//!
//! Walk-forward analysis repeatedly fits a strategy on an in-sample
//! ("train") window and evaluates it on the immediately following
//! out-of-sample ("test") window, then steps forward and repeats. This
//! module only computes the index ranges for those windows over a series
//! of `total_len` observations (for example, candles); it performs no
//! fitting, no evaluation, and no I/O, and it makes no claim about the
//! profitability or accuracy of any strategy evaluated with it.
//!
//! Two window modes are supported:
//!
//! * [`WindowMode::Rolling`] — the train window has a fixed length and
//!   slides forward by the step size each split.
//! * [`WindowMode::Anchored`] — the train window always starts at index
//!   `0` and grows by the step size each split, so later splits train on
//!   strictly more history.
//!
//! An optional `gap` (purge/embargo) of observations can be left between
//! the end of the train window and the start of the test window, which
//! reduces leakage when labels or features span multiple observations.
//! All ranges are half-open: `start` is inclusive, `end` is exclusive.

use std::fmt;

/// How the train window evolves from one split to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowMode {
    /// Fixed-length train window that slides forward each split.
    Rolling,
    /// Train window anchored at index `0` that grows each split.
    Anchored,
}

/// Configuration for walk-forward split generation.
///
/// All sizes are counts of observations (for example, candles), not
/// durations. `train_size` and `test_size` must be non-zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkForwardConfig {
    /// Number of observations in the first train window.
    pub train_size: usize,
    /// Number of observations in each test window.
    pub test_size: usize,
    /// How far the windows advance between successive splits.
    pub step_size: usize,
    /// Observations skipped between train end and test start.
    pub gap: usize,
    /// Whether the train window rolls or is anchored.
    pub mode: WindowMode,
    /// Optional cap on the number of splits produced.
    pub max_splits: Option<usize>,
}

impl WalkForwardConfig {
    /// Creates a rolling configuration stepping by `test_size`, with no
    /// gap and no cap on the number of splits.
    pub fn new(train_size: usize, test_size: usize) -> Self {
        Self {
            train_size,
            test_size,
            step_size: test_size,
            gap: 0,
            mode: WindowMode::Rolling,
            max_splits: None,
        }
    }

    /// Returns a copy of this configuration with a different step size.
    pub fn with_step_size(mut self, step_size: usize) -> Self {
        self.step_size = step_size;
        self
    }

    /// Returns a copy of this configuration with a purge/embargo gap.
    pub fn with_gap(mut self, gap: usize) -> Self {
        self.gap = gap;
        self
    }

    /// Returns a copy of this configuration with a different window mode.
    pub fn with_mode(mut self, mode: WindowMode) -> Self {
        self.mode = mode;
        self
    }

    /// Returns a copy of this configuration capped at `max_splits` splits.
    pub fn with_max_splits(mut self, max_splits: usize) -> Self {
        self.max_splits = Some(max_splits);
        self
    }

    /// Minimum series length needed for a single split, or `None` if the
    /// sizes overflow `usize` when added.
    pub fn min_required_len(&self) -> Option<usize> {
        self.train_size
            .checked_add(self.gap)
            .and_then(|n| n.checked_add(self.test_size))
    }
}

/// One walk-forward split: half-open train and test index ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WalkForwardSplit {
    /// Zero-based position of this split in the generated sequence.
    pub index: usize,
    /// Inclusive start of the train window.
    pub train_start: usize,
    /// Exclusive end of the train window.
    pub train_end: usize,
    /// Inclusive start of the test window.
    pub test_start: usize,
    /// Exclusive end of the test window.
    pub test_end: usize,
}

impl WalkForwardSplit {
    /// Number of observations in the train window.
    pub fn train_len(&self) -> usize {
        self.train_end.saturating_sub(self.train_start)
    }

    /// Number of observations in the test window.
    pub fn test_len(&self) -> usize {
        self.test_end.saturating_sub(self.test_start)
    }

    /// Observations skipped between the train and test windows.
    pub fn gap_len(&self) -> usize {
        self.test_start.saturating_sub(self.train_end)
    }

    /// Whether the ranges are ordered, non-empty, and within `total_len`.
    pub fn is_within(&self, total_len: usize) -> bool {
        self.train_start < self.train_end
            && self.train_end <= self.test_start
            && self.test_start < self.test_end
            && self.test_end <= total_len
    }
}

/// Why split generation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkForwardError {
    /// `train_size` was zero.
    ZeroTrainSize,
    /// `test_size` was zero.
    ZeroTestSize,
    /// `step_size` was zero, so splits would never advance.
    ZeroStepSize,
    /// The series is too short for even one split.
    InsufficientData {
        /// Minimum series length one split would need.
        needed: usize,
        /// Series length that was actually supplied.
        available: usize,
    },
}

impl fmt::Display for WalkForwardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroTrainSize => write!(f, "train_size must be non-zero"),
            Self::ZeroTestSize => write!(f, "test_size must be non-zero"),
            Self::ZeroStepSize => write!(f, "step_size must be non-zero"),
            Self::InsufficientData { needed, available } => write!(
                f,
                "insufficient data: need at least {needed} observations, have {available}"
            ),
        }
    }
}

impl std::error::Error for WalkForwardError {}

/// Generates walk-forward splits over a series of `total_len` observations.
///
/// Splits are produced in order until the next test window would run past
/// `total_len` or `max_splits` (when set) is reached. A trailing partial
/// test window is never emitted: every test window has exactly
/// `test_size` observations. Returns an error for zero sizes or when not
/// even one split fits; never panics on empty or short input.
pub fn generate_splits(
    total_len: usize,
    config: &WalkForwardConfig,
) -> Result<Vec<WalkForwardSplit>, WalkForwardError> {
    if config.train_size == 0 {
        return Err(WalkForwardError::ZeroTrainSize);
    }
    if config.test_size == 0 {
        return Err(WalkForwardError::ZeroTestSize);
    }
    if config.step_size == 0 {
        return Err(WalkForwardError::ZeroStepSize);
    }
    let needed = config.min_required_len().unwrap_or(usize::MAX);
    if total_len < needed {
        return Err(WalkForwardError::InsufficientData {
            needed,
            available: total_len,
        });
    }

    let mut splits = Vec::new();
    let mut index = 0usize;
    loop {
        if let Some(max) = config.max_splits {
            if splits.len() >= max {
                break;
            }
        }
        let advance = match index.checked_mul(config.step_size) {
            Some(value) => value,
            None => break,
        };
        let (train_start, train_end) = match config.mode {
            WindowMode::Rolling => match advance.checked_add(config.train_size) {
                Some(end) => (advance, end),
                None => break,
            },
            WindowMode::Anchored => match config.train_size.checked_add(advance) {
                Some(end) => (0, end),
                None => break,
            },
        };
        let test_start = match train_end.checked_add(config.gap) {
            Some(value) => value,
            None => break,
        };
        let test_end = match test_start.checked_add(config.test_size) {
            Some(value) => value,
            None => break,
        };
        if test_end > total_len {
            break;
        }
        splits.push(WalkForwardSplit {
            index,
            train_start,
            train_end,
            test_start,
            test_end,
        });
        index = match index.checked_add(1) {
            Some(value) => value,
            None => break,
        };
    }

    if splits.is_empty() {
        // Reachable when max_splits is Some(0); the length check above
        // already guarantees one split would otherwise fit.
        return Err(WalkForwardError::InsufficientData {
            needed,
            available: total_len,
        });
    }
    Ok(splits)
}

/// Series length required to produce exactly `num_splits` splits under
/// `config`, or `None` on arithmetic overflow. Returns `Some(0)` for
/// `num_splits == 0`. Does not validate that the config sizes are non-zero.
pub fn required_len(config: &WalkForwardConfig, num_splits: usize) -> Option<usize> {
    if num_splits == 0 {
        return Some(0);
    }
    let advances = (num_splits - 1).checked_mul(config.step_size)?;
    config.min_required_len()?.checked_add(advances)
}

/// Checks a split sequence for structural sanity against `total_len`:
/// every split is within bounds, train precedes test without overlap,
/// indices are sequential from zero, and test windows start strictly
/// later than the previous split's test window.
pub fn validate_splits(splits: &[WalkForwardSplit], total_len: usize) -> bool {
    let mut previous_test_start: Option<usize> = None;
    for (position, split) in splits.iter().enumerate() {
        if split.index != position || !split.is_within(total_len) {
            return false;
        }
        if let Some(previous) = previous_test_start {
            if split.test_start <= previous {
                return false;
            }
        }
        previous_test_start = Some(split.test_start);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_splits_slide_with_fixed_train_window() {
        let config = WalkForwardConfig::new(10, 5);
        let splits = generate_splits(30, &config).expect("splits should fit");
        assert_eq!(splits.len(), 4);
        assert_eq!(
            splits[0],
            WalkForwardSplit {
                index: 0,
                train_start: 0,
                train_end: 10,
                test_start: 10,
                test_end: 15,
            }
        );
        assert_eq!(splits[3].train_start, 15);
        assert_eq!(splits[3].test_end, 30);
        for split in &splits {
            assert_eq!(split.train_len(), 10);
            assert_eq!(split.test_len(), 5);
            assert_eq!(split.gap_len(), 0);
        }
        assert!(validate_splits(&splits, 30));
    }

    #[test]
    fn anchored_splits_grow_the_train_window() {
        let config = WalkForwardConfig::new(10, 5).with_mode(WindowMode::Anchored);
        let splits = generate_splits(30, &config).expect("splits should fit");
        assert_eq!(splits.len(), 4);
        let train_lens: Vec<usize> = splits.iter().map(WalkForwardSplit::train_len).collect();
        assert_eq!(train_lens, vec![10, 15, 20, 25]);
        assert!(splits.iter().all(|split| split.train_start == 0));
        assert_eq!(splits[3].test_start, 25);
        assert_eq!(splits[3].test_end, 30);
        assert!(validate_splits(&splits, 30));
    }

    #[test]
    fn gap_and_custom_step_are_respected() {
        let config = WalkForwardConfig::new(8, 4).with_gap(2).with_step_size(4);
        let splits = generate_splits(22, &config).expect("splits should fit");
        assert_eq!(splits.len(), 3);
        assert_eq!(splits[0].test_start, 10);
        assert_eq!(splits[0].test_end, 14);
        assert_eq!(splits[1].train_start, 4);
        assert_eq!(splits[2].test_end, 22);
        assert!(splits.iter().all(|split| split.gap_len() == 2));
        assert!(validate_splits(&splits, 22));
    }

    #[test]
    fn short_and_empty_inputs_error_without_panicking() {
        let config = WalkForwardConfig::new(10, 5);
        assert_eq!(
            generate_splits(0, &config),
            Err(WalkForwardError::InsufficientData {
                needed: 15,
                available: 0,
            })
        );
        assert_eq!(
            generate_splits(14, &config),
            Err(WalkForwardError::InsufficientData {
                needed: 15,
                available: 14,
            })
        );
        // Exactly enough data yields exactly one split.
        assert_eq!(generate_splits(15, &config).map(|s| s.len()), Ok(1));
    }

    #[test]
    fn zero_sizes_and_max_splits_are_handled() {
        assert_eq!(
            generate_splits(100, &WalkForwardConfig::new(0, 5)),
            Err(WalkForwardError::ZeroTrainSize)
        );
        assert_eq!(
            generate_splits(100, &WalkForwardConfig::new(10, 0)),
            Err(WalkForwardError::ZeroTestSize)
        );
        let zero_step = WalkForwardConfig::new(10, 5).with_step_size(0);
        assert_eq!(
            generate_splits(100, &zero_step),
            Err(WalkForwardError::ZeroStepSize)
        );
        let capped = WalkForwardConfig::new(10, 5).with_max_splits(2);
        let splits = generate_splits(1_000, &capped).expect("splits should fit");
        assert_eq!(splits.len(), 2);
    }

    #[test]
    fn required_len_matches_generation() {
        let config = WalkForwardConfig::new(10, 5).with_gap(1);
        assert_eq!(required_len(&config, 0), Some(0));
        assert_eq!(required_len(&config, 1), Some(16));
        assert_eq!(required_len(&config, 3), Some(26));
        let splits = generate_splits(26, &config).expect("splits should fit");
        assert_eq!(splits.len(), 3);
        assert_eq!(splits[2].test_end, 26);
        // One observation less drops the final split entirely.
        let splits = generate_splits(25, &config).expect("splits should fit");
        assert_eq!(splits.len(), 2);
    }

    #[test]
    fn validate_splits_rejects_overlap_and_out_of_bounds() {
        let overlapping = vec![WalkForwardSplit {
            index: 0,
            train_start: 0,
            train_end: 10,
            test_start: 9,
            test_end: 14,
        }];
        assert!(!validate_splits(&overlapping, 20));
        let out_of_bounds = vec![WalkForwardSplit {
            index: 0,
            train_start: 0,
            train_end: 10,
            test_start: 10,
            test_end: 25,
        }];
        assert!(!validate_splits(&out_of_bounds, 20));
        assert!(validate_splits(&[], 0));
    }
}
