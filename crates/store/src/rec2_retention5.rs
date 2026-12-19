//! Retention policy model for the Step 5 recorded dataset: twelve
//! months of BTCUSDT 15m candles (2025-12..2026-11, 35,040 candles,
//! Binance public archive, checksum-verified). Pure policy only: no
//! file-system access, no deletion; it returns a deterministic
//! [`RetentionPlan5`] the caller may log, dry-run, or apply.
//!
//! Rules, in order: future months kept (clock-skew guard); months
//! referenced by a recorded walk-forward run protected so results stay
//! reproducible; incomplete/unverified months held for review; newest
//! `min_keep_months` kept hot; inside `hot_months` hot; inside
//! `keep_months` demoted to archive; older months delete candidates.
//! An optional byte cap demotes (never deletes) oldest unprotected
//! hot months and reports overage it cannot clear.
//!
//! Limits: decides nothing about profitability or data quality;
//! `checksum_verified` is a caller-supplied fact it trusts. Applying
//! a plan (moving/removing files) is the caller's job, not done here.

use std::collections::BTreeSet;
use std::fmt;

/// First month of the Step 5 twelve-month recorded window.
pub const STEP5_FIRST_MONTH: MonthId5 = MonthId5 {
    year: 2025,
    month: 12,
};
/// Number of months in the Step 5 recorded window.
pub const STEP5_MONTH_COUNT: u32 = 12;
/// Candles per day at a 15-minute interval.
pub const CANDLES_PER_DAY_15M: u32 = 96;
/// Hard cap on policy month counts (100 years), a sanity bound.
pub const MAX_POLICY_MONTHS5: u32 = 1_200;

/// A calendar year-month, the granularity recorded data is kept at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonthId5 {
    pub year: i32,
    pub month: u8,
}

impl MonthId5 {
    /// Build a month id; `None` if `month` is not in 1..=12.
    pub fn new(year: i32, month: u8) -> Option<Self> {
        (1..=12).contains(&month).then_some(Self { year, month })
    }

    /// Parse the canonical `YYYY-MM` form (e.g. `2025-12`).
    pub fn parse(text: &str) -> Option<Self> {
        let (year, month) = text.split_once('-')?;
        if year.len() != 4 || month.len() != 2 {
            return None;
        }
        Self::new(year.parse().ok()?, month.parse().ok()?)
    }

    /// Absolute month index (`year * 12 + month - 1`); order-preserving.
    pub fn index(self) -> i64 {
        i64::from(self.year) * 12 + i64::from(self.month) - 1
    }

    /// Shift by `delta` months (negative shifts into the past).
    pub fn add_months(self, delta: i64) -> Self {
        let index = self.index().saturating_add(delta);
        let year = index.div_euclid(12);
        Self {
            year: i32::try_from(year).unwrap_or(if year < 0 { i32::MIN } else { i32::MAX }),
            month: u8::try_from(index.rem_euclid(12) + 1).expect("remainder is in 1..=12"),
        }
    }

    /// Whole months from `self` to `later` (negative if `later` is earlier).
    pub fn months_until(self, later: MonthId5) -> i64 {
        later.index().saturating_sub(self.index())
    }

    /// Days in this calendar month, leap years included.
    pub fn days_in_month(self) -> u32 {
        match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ if is_leap_year(self.year) => 29,
            _ => 28,
        }
    }

    /// Expected 15m candle count for a complete month of this length.
    pub fn expected_candles_15m(self) -> u32 {
        self.days_in_month() * CANDLES_PER_DAY_15M
    }
}

impl fmt::Display for MonthId5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

/// Gregorian leap-year test.
pub fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Metadata for one recorded month, as supplied by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedMonth5 {
    pub month: MonthId5,
    pub candles: u32,
    pub bytes: u64,
    pub checksum_verified: bool,
    pub referenced_by_run: bool,
}

impl RecordedMonth5 {
    /// True when the candle count matches a full 15m month exactly.
    pub fn is_complete(&self) -> bool {
        self.candles == self.month.expected_candles_15m()
    }

    /// Fraction of the expected candles present, clamped to 0.0..=1.0.
    pub fn completeness(&self) -> f64 {
        let expected = f64::from(self.month.expected_candles_15m());
        (f64::from(self.candles) / expected).clamp(0.0, 1.0)
    }
}

/// What the policy says to do with one recorded month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionAction5 {
    KeepHot,
    DemoteToArchive,
    DeleteCandidate,
    HoldForReview,
    ProtectedByRun,
    FutureMonth,
}

impl RetentionAction5 {
    /// True when the month's data is retained under this action.
    pub fn retains_data(self) -> bool {
        !matches!(self, RetentionAction5::DeleteCandidate)
    }
}

/// One retention decision, echoing the month it applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionDecision5 {
    pub month: MonthId5,
    pub action: RetentionAction5,
    pub bytes: u64,
}

/// Tiered retention policy. Defaults keep the whole Step 5 window:
/// 12 months hot, 24 retained in total, floor of 3 hot, no byte cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionPolicy5 {
    pub hot_months: u32,
    pub keep_months: u32,
    pub min_keep_months: u32,
    pub max_hot_bytes: Option<u64>,
}

impl Default for RetentionPolicy5 {
    fn default() -> Self {
        Self {
            hot_months: 12,
            keep_months: 24,
            min_keep_months: 3,
            max_hot_bytes: None,
        }
    }
}

impl RetentionPolicy5 {
    /// Validate the policy; `Err` describes the first problem found.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.hot_months == 0 || self.keep_months == 0 {
            return Err("hot_months and keep_months must be at least 1");
        }
        if self.hot_months > self.keep_months {
            return Err("hot_months must not exceed keep_months");
        }
        if self.keep_months > MAX_POLICY_MONTHS5 || self.min_keep_months > MAX_POLICY_MONTHS5 {
            return Err("month counts must not exceed MAX_POLICY_MONTHS5");
        }
        if self.max_hot_bytes == Some(0) {
            return Err("max_hot_bytes must be positive when set");
        }
        Ok(())
    }
}

/// The outcome of applying a policy: decisions plus byte totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPlan5 {
    pub decisions: Vec<RetentionDecision5>,
    pub hot_bytes: u64,
    pub archive_bytes: u64,
    pub delete_bytes: u64,
    pub cap_overage_bytes: u64,
}

impl RetentionPlan5 {
    /// Count of decisions with the given action.
    pub fn count(&self, action: RetentionAction5) -> usize {
        self.decisions.iter().filter(|d| d.action == action).count()
    }

    /// True when no month is a delete candidate.
    pub fn deletes_nothing(&self) -> bool {
        self.count(RetentionAction5::DeleteCandidate) == 0
    }
}

/// The expected Step 5 window (2025-12 through 2026-11).
pub fn step5_window() -> Vec<MonthId5> {
    (0..i64::from(STEP5_MONTH_COUNT))
        .map(|offset| STEP5_FIRST_MONTH.add_months(offset))
        .collect()
}

/// Step 5 window months absent from `months`, oldest first.
pub fn missing_step5_months(months: &[RecordedMonth5]) -> Vec<MonthId5> {
    let present: BTreeSet<MonthId5> = months.iter().map(|m| m.month).collect();
    step5_window()
        .into_iter()
        .filter(|month| !present.contains(month))
        .collect()
}

/// Apply `policy` to `months` as of the `reference` month.
///
/// Deterministic: decisions are sorted by month regardless of input
/// order, and byte-cap demotion takes the oldest demotable hot month
/// first. Age is whole months from the reference month, so with
/// `hot_months = 12` at reference 2026-12 the month 2025-12 (age 12)
/// demotes to archive while 2026-01 (age 11) stays hot. Empty input
/// yields an empty plan. The policy is applied as given; call
/// [`RetentionPolicy5::validate`] first if it came from user input.
pub fn plan_retention5(
    months: &[RecordedMonth5],
    reference: MonthId5,
    policy: &RetentionPolicy5,
) -> RetentionPlan5 {
    let distinct: BTreeSet<MonthId5> = months.iter().map(|m| m.month).collect();
    let floor: BTreeSet<MonthId5> = distinct
        .iter()
        .rev()
        .take(policy.min_keep_months as usize)
        .copied()
        .collect();
    let mut sorted: Vec<&RecordedMonth5> = months.iter().collect();
    sorted.sort_by_key(|m| m.month);

    let mut decisions: Vec<RetentionDecision5> = sorted
        .iter()
        .map(|m| {
            let age = m.month.months_until(reference);
            let action = if m.month > reference {
                RetentionAction5::FutureMonth
            } else if m.referenced_by_run {
                RetentionAction5::ProtectedByRun
            } else if !m.is_complete() || !m.checksum_verified {
                RetentionAction5::HoldForReview
            } else if floor.contains(&m.month) || age < i64::from(policy.hot_months.max(1)) {
                RetentionAction5::KeepHot
            } else if age < i64::from(policy.keep_months.max(1)) {
                RetentionAction5::DemoteToArchive
            } else {
                RetentionAction5::DeleteCandidate
            };
            RetentionDecision5 {
                month: m.month,
                action,
                bytes: m.bytes,
            }
        })
        .collect();

    // Byte cap: decisions are oldest-first; only plain KeepHot months
    // may be demoted to satisfy it. Protected, held, and future
    // months stay, and any remainder is reported as overage.
    let hot_total = |ds: &[RetentionDecision5]| {
        ds.iter()
            .filter(|d| d.action != RetentionAction5::DemoteToArchive)
            .filter(|d| d.action != RetentionAction5::DeleteCandidate)
            .fold(0u64, |acc, d| acc.saturating_add(d.bytes))
    };
    let mut hot_bytes = hot_total(&decisions);
    if let Some(cap) = policy.max_hot_bytes {
        for decision in decisions.iter_mut() {
            if hot_bytes <= cap {
                break;
            }
            if decision.action == RetentionAction5::KeepHot {
                decision.action = RetentionAction5::DemoteToArchive;
                hot_bytes = hot_bytes.saturating_sub(decision.bytes);
            }
        }
    }
    let sum_action = |action: RetentionAction5| {
        decisions
            .iter()
            .filter(|d| d.action == action)
            .fold(0u64, |acc, d| acc.saturating_add(d.bytes))
    };
    RetentionPlan5 {
        archive_bytes: sum_action(RetentionAction5::DemoteToArchive),
        delete_bytes: sum_action(RetentionAction5::DeleteCandidate),
        cap_overage_bytes: policy
            .max_hot_bytes
            .map_or(0, |cap| hot_bytes.saturating_sub(cap)),
        decisions,
        hot_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ym(year: i32, month: u8) -> MonthId5 {
        MonthId5::new(year, month).expect("valid test month")
    }

    /// A complete, checksum-verified month with 100 bytes stored.
    fn full_month(year: i32, month: u8) -> RecordedMonth5 {
        let id = ym(year, month);
        RecordedMonth5 {
            month: id,
            candles: id.expected_candles_15m(),
            bytes: 100,
            checksum_verified: true,
            referenced_by_run: false,
        }
    }

    fn step5_months() -> Vec<RecordedMonth5> {
        step5_window()
            .into_iter()
            .map(|m| full_month(m.year, m.month))
            .collect()
    }

    #[test]
    fn month_arithmetic_and_calendar() {
        assert_eq!(MonthId5::parse("2025-12"), Some(STEP5_FIRST_MONTH));
        assert_eq!(MonthId5::parse("2026-13"), None);
        assert_eq!(MonthId5::parse("2026-1"), None);
        assert_eq!(ym(2025, 12).add_months(11), ym(2026, 11));
        assert_eq!(ym(2026, 1).add_months(-1), ym(2025, 12));
        assert_eq!(ym(2025, 12).months_until(ym(2026, 12)), 12);
        assert_eq!(ym(2026, 2).days_in_month(), 28);
        assert_eq!(ym(2028, 2).days_in_month(), 29);
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert_eq!(STEP5_FIRST_MONTH.to_string(), "2025-12");
    }

    #[test]
    fn step5_window_is_twelve_months_and_35040_candles() {
        let window = step5_window();
        assert_eq!(window.len(), 12);
        assert_eq!(window[0], ym(2025, 12));
        assert_eq!(window[11], ym(2026, 11));
        let total: u32 = window.iter().map(|m| m.expected_candles_15m()).sum();
        assert_eq!(total, 35_040);
        assert!(missing_step5_months(&step5_months()).is_empty());
        let partial: Vec<RecordedMonth5> = step5_months()
            .into_iter()
            .filter(|m| m.month != ym(2026, 3))
            .collect();
        assert_eq!(missing_step5_months(&partial), vec![ym(2026, 3)]);
    }

    #[test]
    fn default_policy_keeps_whole_window_hot_at_window_end() {
        let plan = plan_retention5(&step5_months(), ym(2026, 11), &RetentionPolicy5::default());
        assert_eq!(plan.count(RetentionAction5::KeepHot), 12);
        assert!(plan.deletes_nothing());
        assert_eq!((plan.hot_bytes, plan.archive_bytes), (1_200, 0));
    }

    #[test]
    fn aging_demotes_then_marks_delete_candidates() {
        let months = step5_months();
        // One month past the window: 2025-12 (age 12) demotes, rest hot.
        let plan = plan_retention5(&months, ym(2026, 12), &RetentionPolicy5::default());
        assert_eq!(plan.count(RetentionAction5::DemoteToArchive), 1);
        assert_eq!(plan.decisions[0].month, ym(2025, 12));
        assert!(plan.deletes_nothing());
        // Far future: all past keep_months, but the floor of 3 stays hot.
        let plan = plan_retention5(&months, ym(2026, 11), &RetentionPolicy5::default());
        assert_eq!(plan.count(RetentionAction5::KeepHot), 3);
        assert_eq!(plan.count(RetentionAction5::DeleteCandidate), 9);
        assert_eq!(plan.delete_bytes, 900);
    }

    #[test]
    fn referenced_incomplete_and_unverified_months_are_held() {
        let mut referenced = full_month(2025, 12);
        referenced.referenced_by_run = true;
        let mut incomplete = full_month(2026, 1);
        incomplete.candles -= 96;
        let mut unverified = full_month(2026, 2);
        unverified.checksum_verified = false;
        let months = vec![
            referenced,
            incomplete.clone(),
            unverified,
            full_month(2027, 1),
        ];
        let plan = plan_retention5(&months, ym(2026, 11), &RetentionPolicy5::default());
        assert_eq!(plan.decisions[0].action, RetentionAction5::ProtectedByRun);
        assert_eq!(plan.decisions[1].action, RetentionAction5::HoldForReview);
        assert_eq!(plan.decisions[2].action, RetentionAction5::HoldForReview);
        assert_eq!(plan.decisions[3].action, RetentionAction5::FutureMonth);
        assert!(plan.deletes_nothing());
        assert!(!incomplete.is_complete());
        assert!((incomplete.completeness() - 0.967_741_9).abs() < 1e-6);
    }

    #[test]
    fn byte_cap_demotes_oldest_hot_and_reports_overage() {
        let mut policy = RetentionPolicy5 {
            max_hot_bytes: Some(1_000),
            ..RetentionPolicy5::default()
        };
        let plan = plan_retention5(&step5_months(), ym(2026, 11), &policy);
        // 1200 hot bytes, cap 1000: two oldest demote, none deleted.
        assert_eq!(plan.count(RetentionAction5::DemoteToArchive), 2);
        assert_eq!(plan.decisions[0].month, ym(2025, 12));
        assert_eq!((plan.hot_bytes, plan.cap_overage_bytes), (1_000, 0));
        assert!(plan.deletes_nothing());

        // A protected month alone over the cap: overage is reported,
        // the month is not demoted behind the run's back.
        let mut referenced = full_month(2026, 11);
        referenced.referenced_by_run = true;
        referenced.bytes = 500;
        policy.max_hot_bytes = Some(100);
        let plan = plan_retention5(&[referenced], ym(2026, 11), &policy);
        assert_eq!(plan.decisions[0].action, RetentionAction5::ProtectedByRun);
        assert_eq!(plan.cap_overage_bytes, 400);
    }

    #[test]
    fn deterministic_order_empty_input_and_validation() {
        let mut shuffled = step5_months();
        shuffled.reverse();
        let plan = plan_retention5(&shuffled, ym(2026, 11), &RetentionPolicy5::default());
        assert_eq!(plan.decisions[0].month, ym(2025, 12));
        assert_eq!(plan.decisions[11].month, ym(2026, 11));

        let empty = plan_retention5(&[], ym(2026, 11), &RetentionPolicy5::default());
        assert!(empty.decisions.is_empty());
        assert_eq!((empty.hot_bytes, empty.delete_bytes), (0, 0));

        assert!(RetentionPolicy5::default().validate().is_ok());
        let bad = RetentionPolicy5 {
            hot_months: 0,
            ..RetentionPolicy5::default()
        };
        assert!(bad.validate().is_err());
        let bad = RetentionPolicy5 {
            hot_months: RetentionPolicy5::default().keep_months + 1,
            ..RetentionPolicy5::default()
        };
        assert!(bad.validate().is_err());
        let bad = RetentionPolicy5 {
            max_hot_bytes: Some(0),
            ..RetentionPolicy5::default()
        };
        assert!(bad.validate().is_err());
        assert!(RetentionAction5::KeepHot.retains_data());
        assert!(!RetentionAction5::DeleteCandidate.retains_data());
    }
}
