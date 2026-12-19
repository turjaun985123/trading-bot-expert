//! Honest max-drawdown and drawdown-duration reporting from equity marks.
//!
//! A return figure alone hides how bad the ride was, so every Step 5
//! strategy report should carry its worst peak-to-trough decline and
//! how long equity stayed underwater. This module computes that from
//! equity marks (one per bar, e.g. closed-bar equity after fees and
//! slippage) and refuses to guess when marks are unusable: empty
//! input, non-finite or non-positive equity, or bar indices that do
//! not strictly increase are errors, not silently repaired data.
//!
//! Depth is `(peak - trough) / peak`, in `[0, 1)` for positive equity
//! (`0.25` = fell 25% from the prior peak), never a positive "return".
//! An episode starts at a peak, troughs at the lowest mark before
//! equity first returns to at least the peak (recovery), and is
//! unrecovered if the series ends first; then observed underwater
//! time (peak to last mark) is only a lower bound. Durations are in
//! bars. Deepest and longest episodes differ; both are reported.
//!
//! Limits: marks are discrete (bar closes), so intrabar drawdown can
//! be deeper. Depth/duration describe this sample only, are not a
//! bound on future drawdown, and say nothing about profitability.

use std::fmt;

/// One equity observation at a known bar index. Durations are computed
/// from these indices, so gaps in the data show up as longer durations
/// instead of being hidden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityMark {
    /// Bar index of this mark; must strictly increase across a series.
    pub bar: usize,
    /// Account equity at this mark, after all modelled costs.
    /// Must be finite and strictly positive.
    pub equity: f64,
}

impl EquityMark {
    /// Creates a mark. Validation happens in [`analyze_drawdown`],
    /// which sees the whole series and can report the bad position.
    pub fn new(bar: usize, equity: f64) -> Self {
        Self { bar, equity }
    }
}

/// Why a series of equity marks cannot be analysed honestly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrawdownError {
    /// No marks at all: there is no equity curve to measure.
    Empty,
    /// Equity at `position` is NaN or infinite.
    NonFiniteEquity {
        /// Zero-based position of the offending mark in the slice.
        position: usize,
    },
    /// Equity at `position` is zero or negative: a drawdown fraction
    /// relative to a non-positive peak is meaningless.
    NonPositiveEquity {
        /// Zero-based position of the offending mark in the slice.
        position: usize,
        /// The offending equity value.
        equity: f64,
    },
    /// Bar indices must strictly increase; durations would be wrong.
    NonIncreasingBar {
        /// Zero-based position of the offending mark in the slice.
        position: usize,
        /// Bar index of the previous mark.
        previous_bar: usize,
        /// Bar index of the offending mark.
        bar: usize,
    },
}

impl fmt::Display for DrawdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "no equity marks to analyse"),
            Self::NonFiniteEquity { position } => {
                write!(f, "equity at position {position} is not finite")
            }
            Self::NonPositiveEquity { position, equity } => {
                write!(f, "equity at position {position} is {equity}, not positive")
            }
            Self::NonIncreasingBar {
                position,
                previous_bar,
                bar,
            } => write!(
                f,
                "bar index at position {position} is {bar}, not after {previous_bar}"
            ),
        }
    }
}

impl std::error::Error for DrawdownError {}

/// One peak-to-trough-to-recovery drawdown episode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownEpisode {
    /// Bar index of the peak that started the episode.
    pub peak_bar: usize,
    /// Equity at the peak.
    pub peak_equity: f64,
    /// Bar index of the lowest mark in the episode (earliest on ties).
    pub trough_bar: usize,
    /// Equity at the trough.
    pub trough_equity: f64,
    /// Bar where equity first returned to at least the peak, or `None`
    /// if the series ended while still underwater.
    pub recovery_bar: Option<usize>,
    /// Depth as a fraction of peak equity, in `(0, 1)`.
    pub depth_fraction: f64,
}

impl DrawdownEpisode {
    /// Bars from peak to trough.
    pub fn decline_bars(&self) -> usize {
        self.trough_bar - self.peak_bar
    }

    /// Bars from trough to recovery, or `None` if unrecovered.
    pub fn recovery_bars(&self) -> Option<usize> {
        self.recovery_bar.map(|bar| bar - self.trough_bar)
    }

    /// Bars from peak to recovery, or `None` if unrecovered.
    pub fn total_underwater_bars(&self) -> Option<usize> {
        self.recovery_bar.map(|bar| bar - self.peak_bar)
    }

    /// Underwater bars actually observed: peak to recovery when
    /// recovered, otherwise peak to `last_bar` (a lower bound then).
    pub fn observed_underwater_bars(&self, last_bar: usize) -> usize {
        self.recovery_bar.unwrap_or(last_bar) - self.peak_bar
    }

    /// Whether equity returned to the peak within the series.
    pub fn recovered(&self) -> bool {
        self.recovery_bar.is_some()
    }
}

/// Summary of drawdown depth and duration for one equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownReport {
    /// Number of equity marks analysed.
    pub marks: usize,
    /// Equity of the first mark.
    pub initial_equity: f64,
    /// Equity of the last mark.
    pub final_equity: f64,
    /// Deepest decline as a fraction of peak equity, in `[0, 1)`.
    pub max_drawdown_fraction: f64,
    /// Peak bar of the deepest episode (highest mark if none).
    pub peak_bar: usize,
    /// Trough bar of the deepest episode (`peak_bar` if none).
    pub trough_bar: usize,
    /// Recovery bar of the deepest episode, or `None` if it never
    /// recovered or there was no drawdown (see `recovered`).
    pub recovery_bar: Option<usize>,
    /// Whether the deepest episode recovered (`true` if no drawdown).
    pub recovered: bool,
    /// Bars from the deepest episode's peak to its trough.
    pub decline_bars: usize,
    /// Trough-to-recovery bars, or `None` if unrecovered/none.
    pub recovery_bars: Option<usize>,
    /// Observed underwater bars of the deepest episode (peak to
    /// recovery, or to the final mark if unrecovered).
    pub observed_underwater_bars: usize,
    /// Longest observed underwater stretch of any episode, in bars;
    /// can come from a shallower episode than the deepest.
    pub longest_underwater_bars: usize,
    /// Number of distinct drawdown episodes in the series.
    pub episode_count: usize,
    /// Fraction of marks strictly below the highest prior mark.
    pub underwater_mark_fraction: f64,
    /// Final mark's drawdown below the series peak, as a fraction.
    pub current_drawdown_fraction: f64,
}

impl DrawdownReport {
    /// Deepest drawdown in basis points (1 bp = 0.01%), the same unit
    /// as the fee and slippage assumptions elsewhere in Step 5.
    pub fn max_drawdown_bps(&self) -> f64 {
        self.max_drawdown_fraction * 10_000.0
    }
}

/// Validates marks and returns every drawdown episode in order; a
/// series that never falls below a prior peak yields an empty vector.
pub fn drawdown_episodes(marks: &[EquityMark]) -> Result<Vec<DrawdownEpisode>, DrawdownError> {
    validate(marks)?;
    let mut episodes = Vec::new();
    let mut peak = marks[0];
    let mut open: Option<DrawdownEpisode> = None;
    for mark in &marks[1..] {
        if mark.equity >= peak.equity {
            if let Some(mut episode) = open.take() {
                episode.recovery_bar = Some(mark.bar);
                episodes.push(episode);
            }
            peak = *mark;
        } else if let Some(episode) = &mut open {
            if mark.equity < episode.trough_equity {
                episode.trough_bar = mark.bar;
                episode.trough_equity = mark.equity;
                episode.depth_fraction = depth(peak.equity, mark.equity);
            }
        } else {
            open = Some(DrawdownEpisode {
                peak_bar: peak.bar,
                peak_equity: peak.equity,
                trough_bar: mark.bar,
                trough_equity: mark.equity,
                recovery_bar: None,
                depth_fraction: depth(peak.equity, mark.equity),
            });
        }
    }
    if let Some(episode) = open {
        episodes.push(episode);
    }
    Ok(episodes)
}

/// Computes the full drawdown report. Deepest episode wins; ties go
/// to the earliest. A single mark reports zero drawdown: with one
/// observation there is no decline to measure.
pub fn analyze_drawdown(marks: &[EquityMark]) -> Result<DrawdownReport, DrawdownError> {
    let episodes = drawdown_episodes(marks)?;
    let first = marks[0];
    let last = marks[marks.len() - 1];
    let mut highest = first;
    let mut underwater_marks = 0usize;
    for mark in &marks[1..] {
        if mark.equity < highest.equity {
            underwater_marks += 1;
        } else {
            highest = *mark;
        }
    }
    let mut report = DrawdownReport {
        marks: marks.len(),
        initial_equity: first.equity,
        final_equity: last.equity,
        max_drawdown_fraction: 0.0,
        peak_bar: highest.bar,
        trough_bar: highest.bar,
        recovery_bar: None,
        recovered: true,
        decline_bars: 0,
        recovery_bars: None,
        observed_underwater_bars: 0,
        longest_underwater_bars: episodes
            .iter()
            .map(|episode| episode.observed_underwater_bars(last.bar))
            .max()
            .unwrap_or(0),
        episode_count: episodes.len(),
        underwater_mark_fraction: underwater_marks as f64 / marks.len() as f64,
        current_drawdown_fraction: depth(highest.equity, last.equity),
    };
    let deepest = episodes
        .iter()
        .fold(None::<&DrawdownEpisode>, |best, episode| match best {
            Some(current) if current.depth_fraction >= episode.depth_fraction => best,
            _ => Some(episode),
        });
    if let Some(episode) = deepest {
        report.max_drawdown_fraction = episode.depth_fraction;
        report.peak_bar = episode.peak_bar;
        report.trough_bar = episode.trough_bar;
        report.recovery_bar = episode.recovery_bar;
        report.recovered = episode.recovered();
        report.decline_bars = episode.decline_bars();
        report.recovery_bars = episode.recovery_bars();
        report.observed_underwater_bars = episode.observed_underwater_bars(last.bar);
    }
    Ok(report)
}

/// Convenience wrapper using slice position as the bar index; use
/// [`analyze_drawdown`] when marks are not one per consecutive bar.
pub fn analyze_equities(equities: &[f64]) -> Result<DrawdownReport, DrawdownError> {
    let marks: Vec<EquityMark> = equities
        .iter()
        .enumerate()
        .map(|(bar, &equity)| EquityMark::new(bar, equity))
        .collect();
    analyze_drawdown(&marks)
}

/// Converts bars to days at `bars_per_day` (96 for 15-minute bars);
/// `None` for a non-finite or non-positive rate.
pub fn bars_to_days(bars: usize, bars_per_day: f64) -> Option<f64> {
    if bars_per_day.is_finite() && bars_per_day > 0.0 {
        Some(bars as f64 / bars_per_day)
    } else {
        None
    }
}

/// Caveats that must travel with any drawdown figure taken from here.
pub fn honesty_notes() -> &'static [&'static str] {
    &[
        "Marks are discrete (bar closes); intrabar drawdown can be deeper.",
        "Depth and duration describe this recorded sample only, not a future bound.",
        "An unrecovered episode's observed duration is a lower bound.",
        "Drawdown is only as honest as the equity marks: costs must already be in them.",
        "A small drawdown does not imply a strategy is profitable or safe.",
    ]
}

/// Depth of `equity` below `peak` as a fraction of the peak. Callers
/// pass validated finite positive values with `equity <= peak`, so the
/// result is in `[0, 1)`.
fn depth(peak: f64, equity: f64) -> f64 {
    (peak - equity) / peak
}

/// Checks the invariants every public entry point relies on.
fn validate(marks: &[EquityMark]) -> Result<(), DrawdownError> {
    if marks.is_empty() {
        return Err(DrawdownError::Empty);
    }
    for (position, mark) in marks.iter().enumerate() {
        if !mark.equity.is_finite() {
            return Err(DrawdownError::NonFiniteEquity { position });
        }
        if mark.equity <= 0.0 {
            return Err(DrawdownError::NonPositiveEquity {
                position,
                equity: mark.equity,
            });
        }
        if position > 0 && mark.bar <= marks[position - 1].bar {
            return Err(DrawdownError::NonIncreasingBar {
                position,
                previous_bar: marks[position - 1].bar,
                bar: mark.bar,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn deepest_episode_depth_and_duration() {
        // Episode 1: 120 -> 90 -> 130 (0.25, bars 1..4); episode 2:
        // 130 -> 65 -> 130 (0.50, bars 4..6), shallower but longer first.
        let series = [100.0, 120.0, 90.0, 110.0, 130.0, 65.0, 130.0];
        let r = analyze_equities(&series).expect("valid marks");
        close(r.max_drawdown_fraction, 0.5);
        close(r.max_drawdown_bps(), 5_000.0);
        assert_eq!((r.peak_bar, r.trough_bar, r.recovery_bar), (4, 5, Some(6)));
        assert!(r.recovered);
        assert_eq!((r.decline_bars, r.recovery_bars), (1, Some(1)));
        assert_eq!(
            (r.observed_underwater_bars, r.longest_underwater_bars),
            (2, 3)
        );
        assert_eq!(r.episode_count, 2);
        close(r.underwater_mark_fraction, 3.0 / 7.0); // 90, 110, 65 underwater
        close(r.current_drawdown_fraction, 0.0);
        close(r.initial_equity, 100.0);
        close(r.final_equity, 130.0);
    }

    #[test]
    fn monotonic_rise_and_single_mark_have_zero_drawdown() {
        let r = analyze_equities(&[100.0, 100.0, 101.0, 150.0]).expect("valid");
        close(r.max_drawdown_fraction, 0.0);
        assert_eq!((r.episode_count, r.longest_underwater_bars), (0, 0));
        assert_eq!((r.peak_bar, r.trough_bar, r.recovery_bar), (3, 3, None));
        assert!(r.recovered);
        close(r.underwater_mark_fraction, 0.0);
        let single = analyze_equities(&[42.0]).expect("one mark is valid");
        assert_eq!(single.marks, 1);
        close(single.max_drawdown_fraction, 0.0);
        close(single.final_equity, 42.0);
    }

    #[test]
    fn unrecovered_drawdown_reports_lower_bound_duration() {
        let r = analyze_equities(&[100.0, 80.0, 90.0]).expect("valid marks");
        close(r.max_drawdown_fraction, 0.2);
        assert_eq!((r.peak_bar, r.trough_bar, r.recovery_bar), (0, 1, None));
        assert!(!r.recovered);
        assert_eq!(r.recovery_bars, None);
        // Still underwater at the last mark: observed, not final.
        assert_eq!(
            (r.observed_underwater_bars, r.longest_underwater_bars),
            (2, 2)
        );
        close(r.current_drawdown_fraction, 0.1);
    }

    #[test]
    fn longest_can_be_shallower_and_ties_go_to_earliest() {
        // Shallow 1% dip underwater 4 bars, then a 50% dip for 2.
        let series = [100.0, 99.0, 99.0, 99.0, 100.0, 50.0, 100.0];
        let r = analyze_equities(&series).expect("valid marks");
        close(r.max_drawdown_fraction, 0.5);
        assert_eq!(
            (r.peak_bar, r.longest_underwater_bars, r.episode_count),
            (4, 4, 2)
        );
        let tied = analyze_equities(&[100.0, 50.0, 100.0, 50.0, 100.0]).expect("valid");
        assert_eq!(
            (tied.peak_bar, tied.trough_bar, tied.recovery_bar),
            (0, 1, Some(2))
        );
    }

    #[test]
    fn episodes_carry_peak_trough_recovery_and_gaps() {
        let marks = [
            EquityMark::new(10, 200.0),
            EquityMark::new(12, 150.0),
            EquityMark::new(20, 210.0),
            EquityMark::new(21, 105.0),
        ];
        let eps = drawdown_episodes(&marks).expect("valid marks");
        assert_eq!(eps.len(), 2);
        close(eps[0].depth_fraction, 0.25);
        assert_eq!(
            (eps[0].decline_bars(), eps[0].recovery_bars()),
            (2, Some(8))
        );
        assert_eq!(eps[0].total_underwater_bars(), Some(10));
        assert!(eps[0].recovered());
        close(eps[1].depth_fraction, 0.5);
        assert_eq!(eps[1].total_underwater_bars(), None);
        assert_eq!(eps[1].observed_underwater_bars(21), 1);
        // Bar gaps are missing data; duration must show them, not hide them.
        let gapped = [
            EquityMark::new(0, 100.0),
            EquityMark::new(100, 50.0),
            EquityMark::new(200, 100.0),
        ];
        let r = analyze_drawdown(&gapped).expect("valid marks");
        assert_eq!((r.decline_bars, r.recovery_bars), (100, Some(100)));
        assert_eq!(r.observed_underwater_bars, 200);
    }

    #[test]
    fn invalid_marks_are_errors_not_repairs() {
        assert_eq!(analyze_equities(&[]), Err(DrawdownError::Empty));
        let non_finite = Err(DrawdownError::NonFiniteEquity { position: 1 });
        assert_eq!(analyze_equities(&[100.0, f64::NAN]), non_finite);
        assert_eq!(analyze_equities(&[100.0, f64::INFINITY]), non_finite);
        for bad in [0.0, -5.0] {
            let expected = Err(DrawdownError::NonPositiveEquity {
                position: 1,
                equity: bad,
            });
            assert_eq!(analyze_equities(&[100.0, bad]), expected);
        }
        let repeated = [EquityMark::new(7, 100.0), EquityMark::new(7, 90.0)];
        assert_eq!(
            analyze_drawdown(&repeated),
            Err(DrawdownError::NonIncreasingBar {
                position: 1,
                previous_bar: 7,
                bar: 7,
            })
        );
        let backwards = [EquityMark::new(7, 100.0), EquityMark::new(3, 90.0)];
        assert!(matches!(
            analyze_drawdown(&backwards),
            Err(DrawdownError::NonIncreasingBar { position: 1, .. })
        ));
    }

    #[test]
    fn bars_to_days_and_error_messages() {
        close(bars_to_days(192, 96.0).expect("valid rate"), 2.0); // 15m bars
        close(bars_to_days(0, 96.0).expect("valid rate"), 0.0);
        for rate in [0.0, -96.0, f64::NAN, f64::INFINITY] {
            assert_eq!(bars_to_days(10, rate), None);
        }
        assert!(DrawdownError::Empty.to_string().contains("no equity marks"));
        let err = DrawdownError::NonPositiveEquity {
            position: 2,
            equity: -1.0,
        };
        assert!(err.to_string().contains("position 2"));
        assert!(!honesty_notes().is_empty());
    }
}
