//! Overfit warning badge derived from the in-sample / out-of-sample gap.
//!
//! Walk-forward selection chooses MA parameters on each train window only;
//! the following test window is out of sample (OOS). When the in-sample
//! (IS) return is much better than the OOS return, the selected parameters
//! may be fitting train-window noise rather than a durable effect. This
//! module turns that IS-OOS gap into a small badge model for the GUI.
//!
//! The thresholds below are a presentation heuristic, not a statistical
//! test and not evidence for or against future profitability. A low badge
//! does not imply an edge, and a high badge does not prove overfitting;
//! both returns are measured historical results only.

/// Minimum number of walk-forward folds before a badge is meaningful.
///
/// With fewer folds the gap is dominated by a single test window, so the
/// badge reports insufficient data instead of guessing a level.
pub const MIN_FOLDS_FOR_BADGE: usize = 3;

/// Gap (IS minus OOS, as a return fraction) at or above which the badge
/// is at least [`OverfitLevel::Moderate`]. `0.10` means ten percentage
/// points, e.g. IS `+12%` versus OOS `+2%`.
pub const MODERATE_GAP: f64 = 0.10;

/// Gap at or above which the badge is at least [`OverfitLevel::High`].
pub const HIGH_GAP: f64 = 0.25;

/// Gap at or above which the badge is [`OverfitLevel::Severe`].
pub const SEVERE_GAP: f64 = 0.50;

/// Severity of the overfit warning shown next to walk-forward results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OverfitLevel {
    /// Too few folds, or non-finite inputs: no level can be stated.
    InsufficientData,
    /// OOS kept most of the IS result; no strong gap signal.
    Low,
    /// Noticeable IS-OOS gap; treat selected parameters with caution.
    Moderate,
    /// Large gap or a sign flip from IS profit to OOS loss.
    High,
    /// Very large gap: IS result largely vanished out of sample.
    Severe,
}

impl OverfitLevel {
    /// Short badge label, e.g. `"Overfit risk: high"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::InsufficientData => "Overfit risk: unknown",
            Self::Low => "Overfit risk: low",
            Self::Moderate => "Overfit risk: moderate",
            Self::High => "Overfit risk: high",
            Self::Severe => "Overfit risk: severe",
        }
    }

    /// Theme colour token for the badge; rendering stays in the GUI layer.
    pub fn color_token(self) -> &'static str {
        match self {
            Self::InsufficientData => "grey",
            Self::Low => "green",
            Self::Moderate => "amber",
            Self::High => "orange",
            Self::Severe => "red",
        }
    }

    /// Whether the badge should be visually emphasised as a warning.
    pub fn is_warning(self) -> bool {
        matches!(self, Self::Moderate | Self::High | Self::Severe)
    }
}

/// Badge model: the level plus the measured numbers behind it, so the GUI
/// can show the gap instead of only a colour.
#[derive(Debug, Clone, PartialEq)]
pub struct OverfitBadge {
    /// Warning severity derived from the gap.
    pub level: OverfitLevel,
    /// In-sample return as a fraction (`0.12` means `+12%`).
    pub in_sample_return: f64,
    /// Out-of-sample return as a fraction (`-0.18` means `-18%`).
    pub out_of_sample_return: f64,
    /// `in_sample_return - out_of_sample_return`, in return fractions.
    /// Positive means performance degraded out of sample.
    pub gap: f64,
    /// `out_of_sample_return / in_sample_return` when IS was positive:
    /// `1.0` means OOS matched IS, `0.0` means it vanished, negative
    /// means it flipped to a loss. `None` when IS was not positive,
    /// where a retention ratio would be misleading.
    pub retention: Option<f64>,
    /// Number of walk-forward folds the returns were measured over.
    pub folds: usize,
}

impl OverfitBadge {
    /// Classify measured IS/OOS returns (fractions, not percents).
    ///
    /// Rules, in order: non-finite inputs or fewer than
    /// [`MIN_FOLDS_FOR_BADGE`] folds give `InsufficientData`; otherwise
    /// the level follows the gap thresholds, escalated to at least
    /// `High` when IS was profitable but OOS lost money (sign flip),
    /// and capped at `Moderate` when neither window was profitable
    /// (a gap between two losses is weak overfit evidence).
    pub fn classify(in_sample_return: f64, out_of_sample_return: f64, folds: usize) -> Self {
        let gap = in_sample_return - out_of_sample_return;
        let retention = if in_sample_return > 0.0 && out_of_sample_return.is_finite() {
            Some(out_of_sample_return / in_sample_return)
        } else {
            None
        };
        let level = if !in_sample_return.is_finite()
            || !out_of_sample_return.is_finite()
            || folds < MIN_FOLDS_FOR_BADGE
        {
            OverfitLevel::InsufficientData
        } else if gap >= SEVERE_GAP {
            OverfitLevel::Severe
        } else if gap >= HIGH_GAP || (in_sample_return > 0.0 && out_of_sample_return < 0.0) {
            OverfitLevel::High
        } else if gap >= MODERATE_GAP {
            OverfitLevel::Moderate
        } else {
            OverfitLevel::Low
        };
        let level = if matches!(level, OverfitLevel::High | OverfitLevel::Severe)
            && in_sample_return <= 0.0
            && out_of_sample_return <= 0.0
        {
            // Both windows lost money: report caution, not a severe
            // overfit claim the numbers do not support.
            OverfitLevel::Moderate
        } else {
            level
        };
        Self {
            level,
            in_sample_return,
            out_of_sample_return,
            gap,
            retention,
            folds,
        }
    }

    /// Convenience constructor taking percents (`12.0` means `+12%`).
    pub fn from_percents(in_sample_pct: f64, out_of_sample_pct: f64, folds: usize) -> Self {
        Self::classify(in_sample_pct / 100.0, out_of_sample_pct / 100.0, folds)
    }

    /// Gap in percentage points, for display next to the badge.
    pub fn gap_percentage_points(&self) -> f64 {
        self.gap * 100.0
    }

    /// One-line honest summary, e.g.
    /// `"Overfit risk: high (IS +12.0%, OOS -4.0%, gap 16.0 pp, 8 folds)"`.
    ///
    /// States measured returns only; it makes no claim about future
    /// performance.
    pub fn summary(&self) -> String {
        if self.level == OverfitLevel::InsufficientData {
            return format!(
                "{} ({} folds; need at least {})",
                self.level.label(),
                self.folds,
                MIN_FOLDS_FOR_BADGE,
            );
        }
        format!(
            "{} (IS {:+.1}%, OOS {:+.1}%, gap {:.1} pp, {} folds)",
            self.level.label(),
            self.in_sample_return * 100.0,
            self.out_of_sample_return * 100.0,
            self.gap_percentage_points(),
            self.folds,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn small_gap_is_low() {
        let badge = OverfitBadge::classify(0.12, 0.10, 8);
        assert_eq!(badge.level, OverfitLevel::Low);
        assert!(!badge.level.is_warning());
        approx(badge.gap, 0.02);
        approx(badge.retention.expect("IS positive"), 0.10 / 0.12);
    }

    #[test]
    fn moderate_and_high_gap_thresholds() {
        assert_eq!(
            OverfitBadge::classify(0.20, 0.08, 8).level,
            OverfitLevel::Moderate,
        );
        assert_eq!(
            OverfitBadge::classify(0.40, 0.10, 8).level,
            OverfitLevel::High,
        );
    }

    #[test]
    fn very_large_gap_is_severe() {
        // Shape of a strong train result collapsing out of sample.
        let badge = OverfitBadge::classify(0.45, -0.18, 8);
        assert_eq!(badge.level, OverfitLevel::Severe);
        assert_eq!(badge.level.color_token(), "red");
        approx(badge.gap_percentage_points(), 63.0);
        assert!(badge.retention.expect("IS positive") < 0.0);
    }

    #[test]
    fn sign_flip_escalates_to_high_even_with_small_gap() {
        let badge = OverfitBadge::classify(0.03, -0.02, 8);
        assert_eq!(badge.level, OverfitLevel::High);
        assert!(badge.level.is_warning());
    }

    #[test]
    fn oos_beating_is_is_low_with_retention_above_one() {
        let badge = OverfitBadge::classify(0.05, 0.09, 8);
        assert_eq!(badge.level, OverfitLevel::Low);
        approx(badge.retention.expect("IS positive"), 1.8);
    }

    #[test]
    fn two_losing_windows_cap_at_moderate() {
        // Gap is huge, but IS never showed an edge to overfit to.
        let badge = OverfitBadge::classify(-0.05, -0.70, 8);
        assert_eq!(badge.level, OverfitLevel::Moderate);
        assert_eq!(badge.retention, None);
    }

    #[test]
    fn insufficient_folds_or_non_finite_is_unknown() {
        assert_eq!(
            OverfitBadge::classify(0.50, -0.50, 2).level,
            OverfitLevel::InsufficientData,
        );
        assert_eq!(
            OverfitBadge::classify(f64::NAN, 0.0, 8).level,
            OverfitLevel::InsufficientData,
        );
        assert_eq!(
            OverfitBadge::classify(0.10, f64::INFINITY, 8).level,
            OverfitLevel::InsufficientData,
        );
    }

    #[test]
    fn percents_constructor_and_summary_text() {
        let badge = OverfitBadge::from_percents(12.0, -4.0, 8);
        assert_eq!(badge.level, OverfitLevel::High);
        approx(badge.gap, 0.16);
        assert_eq!(
            badge.summary(),
            "Overfit risk: high (IS +12.0%, OOS -4.0%, gap 16.0 pp, 8 folds)",
        );
        let unknown = OverfitBadge::classify(0.10, 0.05, 1);
        assert!(unknown.summary().contains("need at least 3"));
    }
}
