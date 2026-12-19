//! No-look-ahead guard for walk-forward backtests.
//! Timing contract:
//! * A signal from bar `i` may only use bars already closed at
//!   decision time (input indices `<= i`).
//! * The fill is no earlier than the next bar's open, so
//!   `fill_index > signal_index` always; filling on the signal bar
//!   would trade at its open using its close.
//! * Parameter selection may only read the train window; the test
//!   window starts at or after the train window ends.
//!
//! Pure index checking: no data access, no orders, no quality claim.

use std::error::Error;
use std::fmt;

/// Why a signal/fill timing or fold layout was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardError {
    /// Fill bar is not strictly after the signal bar.
    FillNotAfterSignal {
        signal_index: usize,
        fill_index: usize,
    },
    /// Signal read a bar that had not closed yet.
    SignalUsedUnclosedBar {
        last_input_index: usize,
        last_closed_index: usize,
    },
    /// An index lies outside the available bar range.
    IndexOutOfRange {
        index: usize,
        total_bars: usize,
    },
    /// A train/test window is empty or inverted.
    EmptyWindow {
        start: usize,
        end_exclusive: usize,
    },
    /// Test window starts before the train window ends.
    TestOverlapsTrain {
        train_end_exclusive: usize,
        test_start: usize,
    },
    /// Parameter selection read bars beyond the train window.
    SelectionBeyondTrain {
        selection_end_exclusive: usize,
        train_end_exclusive: usize,
    },
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            GuardError::FillNotAfterSignal {
                signal_index,
                fill_index,
            } => write!(
                f,
                "look-ahead: fill {fill_index} not after signal {signal_index}"
            ),
            GuardError::SignalUsedUnclosedBar {
                last_input_index,
                last_closed_index,
            } => write!(
                f,
                "look-ahead: signal read bar {last_input_index}, only bars up to \
                 {last_closed_index} had closed"
            ),
            GuardError::IndexOutOfRange { index, total_bars } => {
                write!(f, "index {index} out of range for {total_bars} bars")
            }
            GuardError::EmptyWindow {
                start,
                end_exclusive,
            } => write!(f, "empty window [{start}, {end_exclusive})"),
            GuardError::TestOverlapsTrain {
                train_end_exclusive,
                test_start,
            } => write!(
                f,
                "look-ahead: test starts {test_start} before train ends \
                 {train_end_exclusive}"
            ),
            GuardError::SelectionBeyondTrain {
                selection_end_exclusive,
                train_end_exclusive,
            } => write!(
                f,
                "look-ahead: selection read to {selection_end_exclusive}, beyond \
                 train end {train_end_exclusive}"
            ),
        }
    }
}

impl Error for GuardError {}

/// Timing of one signal and its fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TradeTiming {
    /// Bar whose close produced the signal.
    pub signal_index: usize,
    /// Highest bar index read while computing the signal.
    pub last_input_index: usize,
    /// Bar at whose open the order filled.
    pub fill_index: usize,
}

impl TradeTiming {
    /// Signal reads up to its own bar, fills at next open.
    pub fn next_open_fill(signal_index: usize) -> Option<Self> {
        signal_index.checked_add(1).map(|fill_index| Self {
            signal_index,
            last_input_index: signal_index,
            fill_index,
        })
    }

    /// Validates timing rules and that all indices exist.
    pub fn validate(&self, total_bars: usize) -> Result<(), GuardError> {
        assert_signal_uses_closed_bars(self.last_input_index, self.signal_index)?;
        assert_fill_after_signal(self.signal_index, self.fill_index)?;
        for index in [self.signal_index, self.last_input_index, self.fill_index] {
            if index >= total_bars {
                return Err(GuardError::IndexOutOfRange { index, total_bars });
            }
        }
        Ok(())
    }

    /// Whether timing rules hold, ignoring dataset bounds.
    pub fn is_no_lookahead(&self) -> bool {
        self.last_input_index <= self.signal_index && self.fill_index > self.signal_index
    }
}

/// Asserts fill is strictly after the signal bar (equality
/// would trade at that bar's open using its close).
pub fn assert_fill_after_signal(signal_index: usize, fill_index: usize) -> Result<(), GuardError> {
    if fill_index > signal_index {
        Ok(())
    } else {
        Err(GuardError::FillNotAfterSignal {
            signal_index,
            fill_index,
        })
    }
}

/// Asserts a signal only read bars already closed at decision time.
pub fn assert_signal_uses_closed_bars(
    last_input_index: usize,
    last_closed_index: usize,
) -> Result<(), GuardError> {
    if last_input_index <= last_closed_index {
        Ok(())
    } else {
        Err(GuardError::SignalUsedUnclosedBar {
            last_input_index,
            last_closed_index,
        })
    }
}

/// Train/test layout of one fold, half-open windows (Step 4:
/// 30d train / 7d test / 7d step; ordering checked, not sizes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldLayout {
    /// Inclusive start of the train window.
    pub train_start: usize,
    /// Exclusive end of the train window.
    pub train_end_exclusive: usize,
    /// Inclusive start of the test window.
    pub test_start: usize,
    /// Exclusive end of the test window.
    pub test_end_exclusive: usize,
}

impl FoldLayout {
    /// Validates shapes, separation, and bounds.
    pub fn validate(&self, total_bars: usize) -> Result<(), GuardError> {
        for (start, end_exclusive) in [
            (self.train_start, self.train_end_exclusive),
            (self.test_start, self.test_end_exclusive),
        ] {
            if start >= end_exclusive {
                return Err(GuardError::EmptyWindow {
                    start,
                    end_exclusive,
                });
            }
            if end_exclusive > total_bars {
                return Err(GuardError::IndexOutOfRange {
                    index: end_exclusive - 1,
                    total_bars,
                });
            }
        }
        if self.test_start < self.train_end_exclusive {
            return Err(GuardError::TestOverlapsTrain {
                train_end_exclusive: self.train_end_exclusive,
                test_start: self.test_start,
            });
        }
        Ok(())
    }

    /// Asserts selection read nothing past the train window.
    pub fn assert_selection_within_train(
        &self,
        selection_end_exclusive: usize,
    ) -> Result<(), GuardError> {
        if selection_end_exclusive <= self.train_end_exclusive {
            Ok(())
        } else {
            Err(GuardError::SelectionBeyondTrain {
                selection_end_exclusive,
                train_end_exclusive: self.train_end_exclusive,
            })
        }
    }
}

/// Validates a batch of timings; empty batch is valid.
pub fn validate_batch(timings: &[TradeTiming], total_bars: usize) -> Result<(), GuardError> {
    for timing in timings {
        timing.validate(total_bars)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_open_fill_is_accepted() {
        let timing = TradeTiming::next_open_fill(41).expect("fill index exists");
        assert_eq!(timing.fill_index, 42);
        assert!(timing.is_no_lookahead());
        assert_eq!(timing.validate(100), Ok(()));
    }

    #[test]
    fn fill_on_or_before_signal_bar_is_rejected() {
        assert_eq!(
            assert_fill_after_signal(10, 10),
            Err(GuardError::FillNotAfterSignal {
                signal_index: 10,
                fill_index: 10,
            })
        );
        assert!(assert_fill_after_signal(10, 9).is_err());
        assert_eq!(assert_fill_after_signal(10, 11), Ok(()));
    }

    #[test]
    fn signal_reading_unclosed_bar_is_rejected() {
        // Decision at close of bar 20, but indicator read bar 21.
        assert_eq!(
            assert_signal_uses_closed_bars(21, 20),
            Err(GuardError::SignalUsedUnclosedBar {
                last_input_index: 21,
                last_closed_index: 20,
            })
        );
        assert_eq!(assert_signal_uses_closed_bars(20, 20), Ok(()));
        assert_eq!(assert_signal_uses_closed_bars(0, 20), Ok(()));
    }

    #[test]
    fn delayed_fill_is_allowed_but_out_of_range_is_not() {
        let delayed = TradeTiming {
            signal_index: 5,
            last_input_index: 5,
            fill_index: 8,
        };
        assert_eq!(delayed.validate(100), Ok(()));
        let last = TradeTiming::next_open_fill(99).expect("fill index exists");
        assert_eq!(
            last.validate(100),
            Err(GuardError::IndexOutOfRange {
                index: 100,
                total_bars: 100,
            })
        );
        assert_eq!(last.validate(101), Ok(()));
    }

    #[test]
    fn standard_fold_layout_is_accepted() {
        // 15m bars: 30d train = 2880 bars, 7d test = 672 bars.
        let fold = FoldLayout {
            train_start: 0,
            train_end_exclusive: 2880,
            test_start: 2880,
            test_end_exclusive: 3552,
        };
        assert_eq!(fold.validate(8736), Ok(()));
        assert_eq!(fold.assert_selection_within_train(2880), Ok(()));
    }

    #[test]
    fn overlapping_test_and_selection_leak_are_rejected() {
        let fold = FoldLayout {
            train_start: 0,
            train_end_exclusive: 2880,
            test_start: 2879,
            test_end_exclusive: 3551,
        };
        assert!(matches!(
            fold.validate(8736),
            Err(GuardError::TestOverlapsTrain { .. })
        ));
        assert!(fold.assert_selection_within_train(2881).is_err());
    }

    #[test]
    fn empty_window_and_batch_behaviour() {
        let fold = FoldLayout {
            train_start: 10,
            train_end_exclusive: 10,
            test_start: 10,
            test_end_exclusive: 20,
        };
        assert!(matches!(
            fold.validate(100),
            Err(GuardError::EmptyWindow { .. })
        ));
        assert_eq!(validate_batch(&[], 0), Ok(()));
        let good = TradeTiming::next_open_fill(3).expect("fill index exists");
        let bad = TradeTiming {
            signal_index: 7,
            last_input_index: 8,
            fill_index: 8,
        };
        assert_eq!(validate_batch(&[good], 100), Ok(()));
        assert!(validate_batch(&[good, bad], 100).is_err());
    }

    #[test]
    fn error_messages_name_the_violation() {
        let msg = GuardError::FillNotAfterSignal {
            signal_index: 4,
            fill_index: 4,
        }
        .to_string();
        assert!(msg.contains("look-ahead"));
    }
}
