//! Train-only parameter selection for walk-forward strategy comparison.
//!
//! Selection uses train-window scores only; the test window is recorded for
//! audit (it must start at or after the train window ends) but no test
//! result is accepted here. Ties break deterministically, so the same
//! candidate set always selects the same parameters regardless of input
//! order. Nothing here claims train-selected parameters profit out of sample.

use std::collections::BTreeSet;

/// Tolerance within which two primary scores count as tied.
pub const SCORE_EPSILON: f64 = 1e-12;
/// Drawdown floor for the risk-adjusted metric, bounding score inflation.
pub const DRAWDOWN_FLOOR: f64 = 0.01;

/// Primary metric used to rank candidates on the train window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMetric {
    /// Net train return alone (a fraction; `0.05` is +5%).
    NetReturn,
    /// Net train return over max drawdown, floored at [`DRAWDOWN_FLOOR`].
    RiskAdjusted,
}

/// Train/test boundaries for one fold, in epoch seconds or bar indices.
/// Train is `[train_start, train_end)`, test is `[test_start, test_end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldWindow {
    pub train_start: i64,
    pub train_end: i64,
    pub test_start: i64,
    pub test_end: i64,
}

impl FoldWindow {
    /// Checks both windows are non-empty and do not overlap.
    ///
    /// # Errors
    /// [`SelectionError::InvalidWindow`] describing the violation.
    pub fn validate(&self) -> Result<(), SelectionError> {
        if self.train_end <= self.train_start {
            return Err(SelectionError::InvalidWindow("train window is empty"));
        }
        if self.test_end <= self.test_start {
            return Err(SelectionError::InvalidWindow("test window is empty"));
        }
        if self.test_start < self.train_end {
            return Err(SelectionError::InvalidWindow("test overlaps train"));
        }
        Ok(())
    }
}

/// Train-window score for one parameter candidate. Only train results belong
/// here; feeding test results would defeat the walk-forward design.
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateScore {
    pub candidate_id: u32,
    /// Parameter label, e.g. `"ma_9_21"` or `"rsi_14_30_60"`.
    pub label: String,
    /// Net train return fraction after costs (`-0.02` is -2%).
    pub train_return: f64,
    pub train_max_drawdown: f64,
    pub train_trades: usize,
}

impl CandidateScore {
    /// Primary ranking score under `metric`; higher is better.
    #[must_use]
    pub fn primary_score(&self, metric: SelectionMetric) -> f64 {
        match metric {
            SelectionMetric::NetReturn => self.train_return,
            SelectionMetric::RiskAdjusted => {
                self.train_return / self.train_max_drawdown.max(DRAWDOWN_FLOOR)
            }
        }
    }

    fn validate(&self) -> Result<(), SelectionError> {
        let bad = |field| SelectionError::InvalidScore {
            candidate_id: self.candidate_id,
            field,
        };
        if self.label.trim().is_empty() {
            return Err(bad("label"));
        }
        if !self.train_return.is_finite() {
            return Err(bad("train_return"));
        }
        if !self.train_max_drawdown.is_finite() || self.train_max_drawdown < 0.0 {
            return Err(bad("train_max_drawdown"));
        }
        Ok(())
    }
}

/// Eligibility filters and ranking metric for one selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionConfig {
    pub metric: SelectionMetric,
    /// Minimum completed train trades to be eligible.
    pub min_trades: usize,
    /// Optional inclusive maximum train drawdown fraction.
    pub max_drawdown: Option<f64>,
    /// When true, only positive train returns are eligible.
    pub require_positive: bool,
}

impl Default for SelectionConfig {
    fn default() -> Self {
        Self {
            metric: SelectionMetric::NetReturn,
            min_trades: 1,
            max_drawdown: None,
            require_positive: false,
        }
    }
}

impl SelectionConfig {
    fn validate(&self) -> Result<(), SelectionError> {
        if let Some(limit) = self.max_drawdown {
            if !limit.is_finite() || limit < 0.0 {
                return Err(SelectionError::InvalidConfig("max_drawdown finite, >= 0"));
            }
        }
        Ok(())
    }

    fn is_eligible(&self, score: &CandidateScore) -> bool {
        if score.train_trades < self.min_trades {
            return false;
        }
        if self.require_positive && score.train_return <= 0.0 {
            return false;
        }
        match self.max_drawdown {
            Some(limit) => score.train_max_drawdown <= limit,
            None => true,
        }
    }
}

/// Auditable record of one train-only selection.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionRecord {
    pub window: FoldWindow,
    pub metric: SelectionMetric,
    pub selected_id: u32,
    pub selected_label: String,
    pub selected_score: f64,
    pub selected_train_return: f64,
    pub runner_up_id: Option<u32>,
    /// Selected minus runner-up primary score; `0.0` with no runner-up.
    pub margin: f64,
    /// True when the runner-up tied on primary score and a tie-break decided.
    pub tie_broken: bool,
    /// Candidates supplied / passing eligibility filters.
    pub considered: usize,
    pub eligible: usize,
}

impl SelectionRecord {
    /// One-line summary for logs and comparison reports.
    #[must_use]
    pub fn to_summary_line(&self) -> String {
        format!(
            "selected={} ({}) metric={:?} score={:.6} train_return={:.6} \
             margin={:.6} tie_broken={} eligible={}/{} train=[{},{}) test=[{},{})",
            self.selected_id,
            self.selected_label,
            self.metric,
            self.selected_score,
            self.selected_train_return,
            self.margin,
            self.tie_broken,
            self.eligible,
            self.considered,
            self.window.train_start,
            self.window.train_end,
            self.window.test_start,
            self.window.test_end,
        )
    }
}

/// Errors returned by parameter selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
    EmptyCandidates,
    NoEligibleCandidates {
        considered: usize,
    },
    InvalidWindow(&'static str),
    InvalidScore {
        candidate_id: u32,
        field: &'static str,
    },
    InvalidConfig(&'static str),
    DuplicateCandidateId(u32),
}

/// True when `a` ranks strictly ahead of `b`: primary score (within
/// [`SCORE_EPSILON`] is tied), then higher train return, lower drawdown,
/// more trades, lower id, smaller label — the last two make the outcome
/// independent of input order.
fn ranks_ahead(a: &CandidateScore, b: &CandidateScore, metric: SelectionMetric) -> bool {
    let diff = a.primary_score(metric) - b.primary_score(metric);
    if diff.abs() > SCORE_EPSILON {
        return diff > 0.0;
    }
    let diff = a.train_return - b.train_return;
    if diff.abs() > SCORE_EPSILON {
        return diff > 0.0;
    }
    let diff = a.train_max_drawdown - b.train_max_drawdown;
    if diff.abs() > SCORE_EPSILON {
        return diff < 0.0;
    }
    if a.train_trades != b.train_trades {
        return a.train_trades > b.train_trades;
    }
    if a.candidate_id != b.candidate_id {
        return a.candidate_id < b.candidate_id;
    }
    a.label < b.label
}

/// Selects the best candidate using train scores only, applying `config`
/// eligibility filters before ranking. The record carries the window,
/// runner-up, margin, and tie-break flag for later audit.
///
/// # Errors
/// Invalid window/config, empty input, duplicate ids, invalid scores, or no
/// eligible candidate.
pub fn select_best(
    window: FoldWindow,
    scores: &[CandidateScore],
    config: &SelectionConfig,
) -> Result<SelectionRecord, SelectionError> {
    window.validate()?;
    config.validate()?;
    if scores.is_empty() {
        return Err(SelectionError::EmptyCandidates);
    }
    let mut seen = BTreeSet::new();
    for score in scores {
        score.validate()?;
        if !seen.insert(score.candidate_id) {
            return Err(SelectionError::DuplicateCandidateId(score.candidate_id));
        }
    }
    let mut ranked: Vec<&CandidateScore> =
        scores.iter().filter(|s| config.is_eligible(s)).collect();
    if ranked.is_empty() {
        return Err(SelectionError::NoEligibleCandidates {
            considered: scores.len(),
        });
    }
    ranked.sort_by(|a, b| {
        if ranks_ahead(a, b, config.metric) {
            std::cmp::Ordering::Less
        } else if ranks_ahead(b, a, config.metric) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    let selected = ranked[0];
    let selected_score = selected.primary_score(config.metric);
    let (runner_up_id, margin, tie_broken) = match ranked.get(1) {
        Some(other) => {
            let diff = selected_score - other.primary_score(config.metric);
            (Some(other.candidate_id), diff, diff.abs() <= SCORE_EPSILON)
        }
        None => (None, 0.0, false),
    };
    Ok(SelectionRecord {
        window,
        metric: config.metric,
        selected_id: selected.candidate_id,
        selected_label: selected.label.clone(),
        selected_score,
        selected_train_return: selected.train_return,
        runner_up_id,
        margin,
        tie_broken,
        considered: scores.len(),
        eligible: ranked.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> FoldWindow {
        FoldWindow {
            train_start: 0,
            train_end: 30,
            test_start: 30,
            test_end: 37,
        }
    }

    fn score(id: u32, label: &str, ret: f64, dd: f64, trades: usize) -> CandidateScore {
        CandidateScore {
            candidate_id: id,
            label: label.to_string(),
            train_return: ret,
            train_max_drawdown: dd,
            train_trades: trades,
        }
    }

    #[test]
    fn picks_highest_train_return() {
        let scores = vec![
            score(1, "ma_5_21", 0.03, 0.05, 10),
            score(2, "ma_9_21", 0.08, 0.09, 8),
            score(3, "ma_12_50", -0.01, 0.02, 4),
        ];
        let r = select_best(window(), &scores, &SelectionConfig::default()).expect("ok");
        assert_eq!(r.selected_id, 2);
        assert_eq!(r.runner_up_id, Some(1));
        assert!((r.margin - 0.05).abs() < 1e-9);
        assert!(!r.tie_broken);
        assert_eq!((r.eligible, r.considered), (3, 3));
    }

    #[test]
    fn tie_break_prefers_lower_drawdown_more_trades_lower_id() {
        let scores = vec![
            score(7, "rsi_a", 0.05, 0.10, 20),
            score(3, "rsi_b", 0.05, 0.04, 5),
            score(9, "rsi_c", 0.05, 0.04, 12),
        ];
        let r = select_best(window(), &scores, &SelectionConfig::default()).expect("ok");
        assert_eq!(r.selected_id, 9);
        assert!(r.tie_broken);
        let scores = vec![score(7, "a", 0.05, 0.04, 12), score(3, "b", 0.05, 0.04, 12)];
        let r = select_best(window(), &scores, &SelectionConfig::default()).expect("ok");
        assert_eq!(r.selected_id, 3);
    }

    #[test]
    fn selection_is_independent_of_input_order() {
        let forward = vec![
            score(1, "a", 0.05, 0.04, 12),
            score(2, "b", 0.05, 0.04, 12),
            score(3, "c", 0.04, 0.01, 30),
        ];
        let mut reversed = forward.clone();
        reversed.reverse();
        let cfg = SelectionConfig::default();
        let first = select_best(window(), &forward, &cfg).expect("ok");
        let second = select_best(window(), &reversed, &cfg).expect("ok");
        assert_eq!(first, second);
    }

    #[test]
    fn eligibility_filters_exclude_candidates() {
        let scores = vec![
            score(1, "few_trades", 0.20, 0.05, 1),
            score(2, "deep_drawdown", 0.15, 0.40, 20),
            score(3, "modest", 0.02, 0.05, 20),
        ];
        let cfg = SelectionConfig {
            min_trades: 5,
            max_drawdown: Some(0.25),
            ..SelectionConfig::default()
        };
        let r = select_best(window(), &scores, &cfg).expect("ok");
        assert_eq!(r.selected_id, 3);
        assert_eq!((r.eligible, r.runner_up_id), (1, None));
        assert!(r.margin.abs() < 1e-12);
    }

    #[test]
    fn require_positive_can_leave_no_eligible_candidates() {
        let scores = vec![score(1, "a", -0.01, 0.05, 10), score(2, "b", 0.0, 0.01, 10)];
        let cfg = SelectionConfig {
            require_positive: true,
            ..SelectionConfig::default()
        };
        assert_eq!(
            select_best(window(), &scores, &cfg),
            Err(SelectionError::NoEligibleCandidates { considered: 2 })
        );
    }

    #[test]
    fn risk_adjusted_metric_prefers_return_per_drawdown() {
        let scores = vec![
            score(1, "bold", 0.12, 0.30, 10),
            score(2, "steady", 0.06, 0.05, 10),
        ];
        let cfg = SelectionConfig {
            metric: SelectionMetric::RiskAdjusted,
            ..SelectionConfig::default()
        };
        let r = select_best(window(), &scores, &cfg).expect("ok");
        assert_eq!(r.selected_id, 2);
        assert!((r.selected_score - 1.2).abs() < 1e-9);
    }

    #[test]
    fn overlapping_or_empty_windows_are_rejected() {
        let overlap = FoldWindow {
            train_start: 0,
            train_end: 30,
            test_start: 29,
            test_end: 37,
        };
        assert!(matches!(
            overlap.validate(),
            Err(SelectionError::InvalidWindow(_))
        ));
        let empty = FoldWindow {
            train_start: 0,
            train_end: 0,
            test_start: 0,
            test_end: 7,
        };
        assert!(matches!(
            empty.validate(),
            Err(SelectionError::InvalidWindow(_))
        ));
        let overlapping = FoldWindow {
            train_start: 0,
            train_end: 30,
            test_start: 20,
            test_end: 27,
        };
        let scores = vec![score(1, "a", 0.01, 0.01, 5)];
        assert!(matches!(
            select_best(overlapping, &scores, &SelectionConfig::default()),
            Err(SelectionError::InvalidWindow(_))
        ));
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let cfg = SelectionConfig::default();
        assert_eq!(
            select_best(window(), &[], &cfg),
            Err(SelectionError::EmptyCandidates)
        );
        let dup = vec![score(1, "a", 0.01, 0.01, 5), score(1, "b", 0.02, 0.01, 5)];
        assert_eq!(
            select_best(window(), &dup, &cfg),
            Err(SelectionError::DuplicateCandidateId(1))
        );
        let nan = vec![score(4, "a", f64::NAN, 0.01, 5)];
        assert_eq!(
            select_best(window(), &nan, &cfg),
            Err(SelectionError::InvalidScore {
                candidate_id: 4,
                field: "train_return"
            })
        );
        let bad = SelectionConfig {
            max_drawdown: Some(-0.1),
            ..SelectionConfig::default()
        };
        let scores = vec![score(1, "a", 0.01, 0.01, 5)];
        assert!(matches!(
            select_best(window(), &scores, &bad),
            Err(SelectionError::InvalidConfig(_))
        ));
    }

    #[test]
    fn summary_line_records_window_and_counts() {
        let scores = vec![score(2, "ma_9_21", 0.05, 0.04, 12)];
        let r = select_best(window(), &scores, &SelectionConfig::default()).expect("ok");
        let line = r.to_summary_line();
        assert!(line.contains("selected=2 (ma_9_21)"));
        assert!(line.contains("eligible=1/1"));
        assert!(line.contains("train=[0,30) test=[30,37)"));
    }
}
