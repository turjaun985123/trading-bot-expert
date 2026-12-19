//! Property tests for fast/slow cross detection, centred on antisymmetry.
//!
//! A cross is a strict sign change of `fast - slow` between closed bars.
//! Touching (`fast == slow`) is not a cross and keeps the last strict
//! side; a non-finite value resets it, so no cross spans a data gap.
//! The central property: swapping fast and slow must report crosses at
//! exactly the same indices with every direction inverted. Negation,
//! negative scaling, and time reversal must likewise invert directions,
//! while translation and positive scaling must preserve them. A detector
//! violating any of these would bias long entries versus exits for purely
//! arithmetic reasons. Detector behaviour only; no profitability claim.

/// Direction of a fast/slow cross.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossKind {
    /// Fast series crossed from below to above the slow series.
    Up,
    /// Fast series crossed from above to below the slow series.
    Down,
}

impl CrossKind {
    /// The opposite direction (image under swapping fast and slow).
    pub fn inverted(self) -> Self {
        match self {
            CrossKind::Up => CrossKind::Down,
            CrossKind::Down => CrossKind::Up,
        }
    }

    /// `true` for an up-cross (the long-entry signal, long-only).
    pub fn is_up(self) -> bool {
        matches!(self, CrossKind::Up)
    }
}

/// One detected cross, stamped with the first bar on the new side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CrossMark {
    /// Index of the first bar strictly on the new side of the cross.
    pub index: usize,
    /// Direction of the cross.
    pub kind: CrossKind,
}

impl CrossMark {
    /// This mark inverted, index unchanged: what the swapped pair yields.
    pub fn inverted(self) -> Self {
        CrossMark {
            index: self.index,
            kind: self.kind.inverted(),
        }
    }
}

/// Strict side of `fast` relative to `slow`: `Some(true)` above,
/// `Some(false)` below, `None` for a touch or a non-finite value.
fn side_above(fast: f64, slow: f64) -> Option<bool> {
    if !fast.is_finite() || !slow.is_finite() || fast == slow {
        None
    } else {
        Some(fast > slow)
    }
}

/// Detect every cross between `fast` and `slow`, in index order, up to
/// the shorter length. Touches keep the last strict side; a non-finite
/// value resets it, so no cross is reported across a gap.
pub fn cross_marks(fast: &[f64], slow: &[f64]) -> Vec<CrossMark> {
    let len = fast.len().min(slow.len());
    let mut marks = Vec::new();
    let mut last_side: Option<bool> = None;
    for index in 0..len {
        let (f, s) = (fast[index], slow[index]);
        if !f.is_finite() || !s.is_finite() {
            last_side = None;
            continue;
        }
        let Some(above) = side_above(f, s) else {
            continue;
        };
        if let Some(previous) = last_side {
            if previous != above {
                marks.push(CrossMark {
                    index,
                    kind: if above {
                        CrossKind::Up
                    } else {
                        CrossKind::Down
                    },
                });
            }
        }
        last_side = Some(above);
    }
    marks
}

/// Two-bar cross kernel without touch-through memory: `Some(Up)` only
/// for below-then-above, `Some(Down)` only for above-then-below; any
/// touch or non-finite value yields `None`.
pub fn pair_cross(
    prev_fast: f64,
    prev_slow: f64,
    curr_fast: f64,
    curr_slow: f64,
) -> Option<CrossKind> {
    match (
        side_above(prev_fast, prev_slow),
        side_above(curr_fast, curr_slow),
    ) {
        (Some(false), Some(true)) => Some(CrossKind::Up),
        (Some(true), Some(false)) => Some(CrossKind::Down),
        _ => None,
    }
}

/// Count crosses by direction, returned as `(up, down)`.
pub fn count_by_kind(fast: &[f64], slow: &[f64]) -> (usize, usize) {
    let mut up = 0_usize;
    let mut down = 0_usize;
    for mark in cross_marks(fast, slow) {
        if mark.kind.is_up() {
            up += 1;
        } else {
            down += 1;
        }
    }
    (up, down)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic LCG so property cases are reproducible without any
    /// external crate.
    struct Rng(u64);

    impl Rng {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }

        /// Quantised value in `[-4.0, 4.0]` in half steps; the coarse grid
        /// makes exact touches (`fast == slow`) frequent.
        fn value(&mut self) -> f64 {
            (self.next_u64() % 17) as f64 / 2.0 - 4.0
        }

        fn series(&mut self, len: usize) -> Vec<f64> {
            (0..len).map(|_| self.value()).collect()
        }
    }

    fn inverted(marks: &[CrossMark]) -> Vec<CrossMark> {
        marks.iter().map(|mark| mark.inverted()).collect()
    }

    #[test]
    fn swapping_fast_and_slow_inverts_every_cross() {
        let mut rng = Rng(0xC205_5EED);
        let mut total = 0_usize;
        for _ in 0..200 {
            let fast = rng.series(64);
            let slow = rng.series(64);
            let marks = cross_marks(&fast, &slow);
            total += marks.len();
            assert_eq!(cross_marks(&slow, &fast), inverted(&marks));
        }
        // Guard against a vacuous property: crosses must actually occur.
        assert!(total > 500, "only {total} crosses generated");
    }

    #[test]
    fn negating_both_series_inverts_every_cross() {
        let mut rng = Rng(0x9E6A_7E57);
        for _ in 0..100 {
            let fast = rng.series(48);
            let slow = rng.series(48);
            let neg_fast: Vec<f64> = fast.iter().map(|v| -v).collect();
            let neg_slow: Vec<f64> = slow.iter().map(|v| -v).collect();
            assert_eq!(
                cross_marks(&neg_fast, &neg_slow),
                inverted(&cross_marks(&fast, &slow))
            );
        }
    }

    #[test]
    fn translation_and_positive_scaling_preserve_crosses() {
        let mut rng = Rng(0x7EA5_1A7E);
        for _ in 0..100 {
            let fast = rng.series(48);
            let slow = rng.series(48);
            let marks = cross_marks(&fast, &slow);
            // Exact in binary floating point for half-step inputs.
            let shifted_fast: Vec<f64> = fast.iter().map(|v| v + 1_000.0).collect();
            let shifted_slow: Vec<f64> = slow.iter().map(|v| v + 1_000.0).collect();
            assert_eq!(cross_marks(&shifted_fast, &shifted_slow), marks);
            let scaled_fast: Vec<f64> = fast.iter().map(|v| v * 3.0).collect();
            let scaled_slow: Vec<f64> = slow.iter().map(|v| v * 3.0).collect();
            assert_eq!(cross_marks(&scaled_fast, &scaled_slow), marks);
        }
    }

    #[test]
    fn negative_scaling_inverts_every_cross() {
        let mut rng = Rng(0x3E6A_5CA1);
        for _ in 0..100 {
            let fast = rng.series(48);
            let slow = rng.series(48);
            let scaled_fast: Vec<f64> = fast.iter().map(|v| v * -2.5).collect();
            let scaled_slow: Vec<f64> = slow.iter().map(|v| v * -2.5).collect();
            assert_eq!(
                cross_marks(&scaled_fast, &scaled_slow),
                inverted(&cross_marks(&fast, &slow))
            );
        }
    }

    #[test]
    fn counts_swap_and_directions_alternate() {
        let mut rng = Rng(0xA17E_2A7E);
        for _ in 0..100 {
            let fast = rng.series(64);
            let slow = rng.series(64);
            let (up, down) = count_by_kind(&fast, &slow);
            assert_eq!(count_by_kind(&slow, &fast), (down, up));
            // Crosses must alternate direction, so counts differ by <= 1.
            assert!(up.abs_diff(down) <= 1, "up={up} down={down}");
            let marks = cross_marks(&fast, &slow);
            for pair in marks.windows(2) {
                assert_ne!(pair[0].kind, pair[1].kind);
                assert!(pair[0].index < pair[1].index);
            }
        }
    }

    #[test]
    fn time_reversal_inverts_crosses_at_mirrored_indices() {
        // Strict series only (never a touch), so mirroring is exact: a
        // cross at index `i` of `n` bars becomes an inverted cross at
        // index `n - i` in the reversed series.
        let mut rng = Rng(0xBEEF_1234);
        for _ in 0..100 {
            let n = 40_usize;
            let fast: Vec<f64> = (0..n)
                .map(|_| {
                    let v = rng.value();
                    if v == 0.0 {
                        0.5
                    } else {
                        v
                    }
                })
                .collect();
            let slow = vec![0.0; n];
            let marks = cross_marks(&fast, &slow);
            let rev_fast: Vec<f64> = fast.iter().rev().copied().collect();
            let rev_marks = cross_marks(&rev_fast, &slow);
            let expected: Vec<CrossMark> = marks
                .iter()
                .rev()
                .map(|mark| CrossMark {
                    index: n - mark.index,
                    kind: mark.kind.inverted(),
                })
                .collect();
            assert_eq!(rev_marks, expected);
        }
    }

    #[test]
    fn touches_and_gaps_stay_antisymmetric() {
        // Touch-through in both directions, plus a NaN gap that must
        // suppress the cross across it under either orientation.
        let fast = [1.0, 2.0, 2.0, 3.0, f64::NAN, 1.0, 3.0, 3.0, 1.0];
        let slow = [2.0; 9];
        let marks = cross_marks(&fast, &slow);
        assert_eq!(
            marks,
            vec![
                CrossMark {
                    index: 3,
                    kind: CrossKind::Up
                },
                CrossMark {
                    index: 6,
                    kind: CrossKind::Up
                },
                CrossMark {
                    index: 8,
                    kind: CrossKind::Down
                },
            ]
        );
        assert_eq!(cross_marks(&slow, &fast), inverted(&marks));

        // Random series with injected non-finite values in both series.
        let mut rng = Rng(0x6A95_0BAD);
        for _ in 0..100 {
            let mut fast = rng.series(48);
            let mut slow = rng.series(48);
            for i in (0..48).step_by(7) {
                fast[i] = f64::NAN;
            }
            for i in (3..48).step_by(11) {
                slow[i] = f64::INFINITY;
            }
            assert_eq!(
                cross_marks(&slow, &fast),
                inverted(&cross_marks(&fast, &slow))
            );
        }
    }

    #[test]
    fn identical_and_offset_series_never_cross() {
        let mut rng = Rng(0x1DE7_71CA);
        for _ in 0..50 {
            let series = rng.series(32);
            assert!(cross_marks(&series, &series).is_empty());
            let above: Vec<f64> = series.iter().map(|v| v + 1.0).collect();
            let below: Vec<f64> = series.iter().map(|v| v - 1.0).collect();
            assert!(cross_marks(&above, &series).is_empty());
            assert!(cross_marks(&below, &series).is_empty());
            assert_eq!(count_by_kind(&above, &below), (0, 0));
        }
        assert!(cross_marks(&[], &[]).is_empty());
        assert!(cross_marks(&[5.0], &[1.0]).is_empty());
    }

    #[test]
    fn pair_cross_is_antisymmetric_on_exhaustive_grid() {
        let grid = [-2.0, -1.0, 0.0, 1.0, 2.0, f64::NAN, f64::INFINITY];
        for &prev_fast in &grid {
            for &prev_slow in &grid {
                for &curr_fast in &grid {
                    for &curr_slow in &grid {
                        let forward = pair_cross(prev_fast, prev_slow, curr_fast, curr_slow);
                        let swapped = pair_cross(prev_slow, prev_fast, curr_slow, curr_fast);
                        assert_eq!(swapped, forward.map(CrossKind::inverted));
                        // Inverting twice is the identity.
                        assert_eq!(forward.map(|k| k.inverted().inverted()), forward);
                    }
                }
            }
        }
        assert_eq!(pair_cross(1.0, 2.0, 3.0, 2.0), Some(CrossKind::Up));
        assert_eq!(pair_cross(3.0, 2.0, 1.0, 2.0), Some(CrossKind::Down));
        assert_eq!(pair_cross(1.0, 2.0, 2.0, 2.0), None);
    }
}
