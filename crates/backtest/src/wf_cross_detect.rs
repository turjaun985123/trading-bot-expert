//! Cross detection between a fast and a slow moving-average series.
//!
//! A cross is a strict sign change of `fast - slow` between two bars:
//!
//! * [`CrossDirection::Up`] — the fast series moves from below the slow
//!   series to above it (the long-entry signal in a long-only MA strategy).
//! * [`CrossDirection::Down`] — the fast series moves from above the slow
//!   series to below it (the exit signal).
//!
//! Semantics chosen for walk-forward backtesting, where the signal must be
//! computable from closed bars only (no look-ahead):
//!
//! * The event is stamped with the index of the first bar on the new side
//!   of the cross. That bar is fully closed when the signal is observed, so
//!   a fill can only happen at the *next* bar's open.
//! * Touching (`fast == slow`) is not a cross. A run of equal values keeps
//!   the last non-zero side, so `above -> equal -> above` produces no
//!   event, while `above -> equal -> below` produces one down-cross at the
//!   first strictly-below bar.
//! * Non-finite values (`NaN`, infinities — e.g. warm-up placeholders)
//!   reset the remembered side. No cross is ever reported across a gap of
//!   invalid data, because the path between the two sides is unknown.
//! * The very first valid bar never produces an event: with no previous
//!   side there is nothing to cross from. Callers that need an initial
//!   position should seed it explicitly from the starting side.

/// Direction of a fast/slow cross.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossDirection {
    /// Fast series crossed from below to above the slow series.
    Up,
    /// Fast series crossed from above to below the slow series.
    Down,
}

impl CrossDirection {
    /// The opposite direction.
    pub fn opposite(self) -> Self {
        match self {
            CrossDirection::Up => CrossDirection::Down,
            CrossDirection::Down => CrossDirection::Up,
        }
    }

    /// `true` for an up-cross (long-entry signal in a long-only strategy).
    pub fn is_up(self) -> bool {
        matches!(self, CrossDirection::Up)
    }
}

/// One detected cross.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossEvent {
    /// Index of the first bar strictly on the new side of the cross.
    pub index: usize,
    /// Direction of the cross.
    pub direction: CrossDirection,
    /// Fast-series value at `index`.
    pub fast: f64,
    /// Slow-series value at `index`.
    pub slow: f64,
}

impl CrossEvent {
    /// Signed spread `fast - slow` at the cross bar.
    ///
    /// Positive for an up-cross, negative for a down-cross.
    pub fn spread(&self) -> f64 {
        self.fast - self.slow
    }
}

/// Which side of the slow series the fast series is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Above,
    Below,
}

/// Classify one pair of values, or `None` when the pair carries no side
/// information (equal values, or a non-finite value in either series).
fn side_of(fast: f64, slow: f64) -> Option<Side> {
    if !fast.is_finite() || !slow.is_finite() {
        return None;
    }
    if fast > slow {
        Some(Side::Above)
    } else if fast < slow {
        Some(Side::Below)
    } else {
        None
    }
}

/// Detect every cross between `fast` and `slow`.
///
/// The two series are compared element-wise up to the length of the
/// shorter one; extra trailing values in the longer series are ignored.
/// Use [`detect_crosses_strict`] if a length mismatch should be an error
/// instead. Events are returned in increasing index order.
pub fn detect_crosses(fast: &[f64], slow: &[f64]) -> Vec<CrossEvent> {
    let len = fast.len().min(slow.len());
    let mut events = Vec::new();
    let mut last_side: Option<Side> = None;

    for index in 0..len {
        let (f, s) = (fast[index], slow[index]);
        if !f.is_finite() || !s.is_finite() {
            // Unknown territory: forget the previous side so no cross is
            // reported across the gap.
            last_side = None;
            continue;
        }
        let Some(side) = side_of(f, s) else {
            // Exactly equal: a touch, not a cross. Keep the remembered
            // side so resuming on the same side stays silent.
            continue;
        };
        if let Some(previous) = last_side {
            if previous != side {
                events.push(CrossEvent {
                    index,
                    direction: match side {
                        Side::Above => CrossDirection::Up,
                        Side::Below => CrossDirection::Down,
                    },
                    fast: f,
                    slow: s,
                });
            }
        }
        last_side = Some(side);
    }
    events
}

/// Like [`detect_crosses`], but returns `None` when the series lengths
/// differ instead of silently truncating to the shorter one.
pub fn detect_crosses_strict(fast: &[f64], slow: &[f64]) -> Option<Vec<CrossEvent>> {
    if fast.len() != slow.len() {
        return None;
    }
    Some(detect_crosses(fast, slow))
}

/// The cross occurring exactly at `index`, if any.
///
/// Equivalent to searching [`detect_crosses`] for that index; intended for
/// bar-by-bar replay loops that ask "did a signal fire on this closed
/// bar?". Runs in O(index) because the remembered side depends on the
/// history of touches and gaps before `index`.
pub fn cross_at(fast: &[f64], slow: &[f64], index: usize) -> Option<CrossEvent> {
    detect_crosses(fast, slow)
        .into_iter()
        .find(|event| event.index == index)
}

/// The most recent cross at or before `index`, if any.
///
/// Useful for asking which signal was last in force at a given bar (for
/// example when seeding a position at the start of a walk-forward test
/// window from crosses observed during warm-up).
pub fn latest_cross_at_or_before(
    fast: &[f64],
    slow: &[f64],
    index: usize,
) -> Option<CrossEvent> {
    detect_crosses(fast, slow)
        .into_iter()
        .rev()
        .find(|event| event.index <= index)
}

/// Count crosses in each direction, returned as `(up, down)`.
pub fn count_crosses(fast: &[f64], slow: &[f64]) -> (usize, usize) {
    let mut up = 0;
    let mut down = 0;
    for event in detect_crosses(fast, slow) {
        match event.direction {
            CrossDirection::Up => up += 1,
            CrossDirection::Down => down += 1,
        }
    }
    (up, down)
}

/// The side the fast series ends on, as a direction hint: `Some(Up)` when
/// the last valid pair has `fast > slow`, `Some(Down)` when `fast < slow`,
/// and `None` when there is no valid pair or the last valid pair is equal
/// after an invalid gap. Trailing touches keep the last strict side,
/// mirroring [`detect_crosses`].
pub fn final_side(fast: &[f64], slow: &[f64]) -> Option<CrossDirection> {
    let len = fast.len().min(slow.len());
    let mut last: Option<CrossDirection> = None;
    for index in 0..len {
        let (f, s) = (fast[index], slow[index]);
        if !f.is_finite() || !s.is_finite() {
            last = None;
            continue;
        }
        match side_of(f, s) {
            Some(Side::Above) => last = Some(CrossDirection::Up),
            Some(Side::Below) => last = Some(CrossDirection::Down),
            None => {}
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directions(events: &[CrossEvent]) -> Vec<CrossDirection> {
        events.iter().map(|event| event.direction).collect()
    }

    #[test]
    fn detects_single_up_cross() {
        let fast = [1.0, 2.0, 4.0];
        let slow = [3.0, 3.0, 3.0];
        let events = detect_crosses(&fast, &slow);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].index, 2);
        assert_eq!(events[0].direction, CrossDirection::Up);
        assert!((events[0].spread() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn detects_single_down_cross() {
        let fast = [5.0, 4.0, 2.0];
        let slow = [3.0, 3.0, 3.0];
        let events = detect_crosses(&fast, &slow);
        assert_eq!(directions(&events), vec![CrossDirection::Down]);
        assert_eq!(events[0].index, 2);
        assert!(events[0].spread() < 0.0);
    }

    #[test]
    fn detects_alternating_crosses_in_order() {
        let fast = [1.0, 4.0, 1.0, 4.0, 1.0];
        let slow = [2.5; 5];
        let events = detect_crosses(&fast, &slow);
        assert_eq!(
            directions(&events),
            vec![
                CrossDirection::Up,
                CrossDirection::Down,
                CrossDirection::Up,
                CrossDirection::Down,
            ]
        );
        let indices: Vec<usize> = events.iter().map(|event| event.index).collect();
        assert_eq!(indices, vec![1, 2, 3, 4]);
        assert_eq!(count_crosses(&fast, &slow), (2, 2));
    }

    #[test]
    fn first_bar_never_crosses_and_flat_series_is_silent() {
        assert!(detect_crosses(&[10.0], &[1.0]).is_empty());
        assert!(detect_crosses(&[2.0, 2.0, 2.0], &[2.0, 2.0, 2.0]).is_empty());
        assert!(detect_crosses(&[], &[]).is_empty());
        assert_eq!(final_side(&[2.0, 2.0], &[2.0, 2.0]), None);
    }

    #[test]
    fn touch_and_return_to_same_side_is_not_a_cross() {
        // Above, equal, above again: no event.
        let fast = [4.0, 3.0, 3.0, 4.0];
        let slow = [3.0; 4];
        assert!(detect_crosses(&fast, &slow).is_empty());
        assert_eq!(final_side(&fast, &slow), Some(CrossDirection::Up));
    }

    #[test]
    fn touch_then_through_is_one_cross_at_first_strict_bar() {
        // Above, equal for two bars, then below: one down-cross at index 3.
        let fast = [4.0, 3.0, 3.0, 2.0, 1.0];
        let slow = [3.0; 5];
        let events = detect_crosses(&fast, &slow);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].index, 3);
        assert_eq!(events[0].direction, CrossDirection::Down);
    }

    #[test]
    fn non_finite_gap_resets_side() {
        // Below, NaN warm-up gap, above: no cross across the gap.
        let fast = [1.0, f64::NAN, 4.0, 1.0];
        let slow = [3.0, 3.0, 3.0, 3.0];
        let events = detect_crosses(&fast, &slow);
        assert_eq!(directions(&events), vec![CrossDirection::Down]);
        assert_eq!(events[0].index, 3);

        let fast_inf = [4.0, f64::INFINITY, 1.0];
        assert!(detect_crosses(&fast_inf, &[3.0; 3]).is_empty());
    }

    #[test]
    fn length_mismatch_truncates_lenient_and_fails_strict() {
        let fast = [1.0, 4.0, 1.0, 4.0];
        let slow = [3.0, 3.0];
        let events = detect_crosses(&fast, &slow);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].index, 1);
        assert_eq!(detect_crosses_strict(&fast, &slow), None);
        assert!(detect_crosses_strict(&fast[..2], &slow).is_some());
    }

    #[test]
    fn cross_at_and_latest_lookup() {
        let fast = [1.0, 4.0, 4.0, 1.0, 1.0];
        let slow = [3.0; 5];
        assert_eq!(
            cross_at(&fast, &slow, 1).map(|event| event.direction),
            Some(CrossDirection::Up)
        );
        assert_eq!(cross_at(&fast, &slow, 2), None);
        assert_eq!(
            latest_cross_at_or_before(&fast, &slow, 4).map(|event| event.index),
            Some(3)
        );
        assert_eq!(latest_cross_at_or_before(&fast, &slow, 0), None);
        assert_eq!(CrossDirection::Up.opposite(), CrossDirection::Down);
        assert!(CrossDirection::Up.is_up());
        assert!(!CrossDirection::Down.is_up());
    }
}
