//! Retention policy for recorded datasets, in whole calendar months.
//!
//! Recorded data (e.g. BTCUSDT 15m, Sep-Nov 2026, integrated as
//! `data/btcusdt_15m_recorded.csv`) is kept or pruned a month at a time.
//! This module is the pure policy half: no file-system access, it
//! inspects per-month metadata and returns a deterministic
//! [`RetentionPlan`] the caller may log, dry-run, or apply. Rules, in
//! order: future months always kept (clock-skew guard); pinned months
//! kept unless pruning them is opted in; the newest `min_keep_months`
//! distinct months always kept; months aged `keep_months` or more
//! expire; then an optional byte cap prunes oldest unprotected months,
//! reporting any overage it cannot clear without breaking a protection
//! rule. Age is whole months from the reference month (`keep_months = 3`
//! at `2026-12` keeps Oct/Nov/Dec, expires Sep). Empty input, empty plan.

use std::collections::BTreeSet;

/// Defaults: keep 12 months, floor of 3, hard cap of 1200 (100 years).
pub const DEFAULT_KEEP_MONTHS: u32 = 12;
pub const DEFAULT_MIN_KEEP_MONTHS: u32 = 3;
pub const MAX_KEEP_MONTHS: u32 = 1_200;

/// A calendar year-month, the granularity recorded data is kept at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearMonth {
    pub year: i32,
    pub month: u8,
}

impl YearMonth {
    /// Build a year-month; `None` if `month` is not in 1..=12.
    pub fn new(year: i32, month: u8) -> Option<Self> {
        (1..=12).contains(&month).then_some(Self { year, month })
    }
    /// Parse the canonical `YYYY-MM` form (e.g. `2026-09`).
    pub fn parse(text: &str) -> Option<Self> {
        let (year, month) = text.split_once('-')?;
        if year.len() != 4 || month.len() != 2 {
            return None;
        }
        Self::new(year.parse().ok()?, month.parse().ok()?)
    }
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
    pub fn months_until(self, later: YearMonth) -> i64 {
        later.index().saturating_sub(self.index())
    }
}

/// Metadata for one recorded month of one dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedMonth {
    pub dataset: String,
    pub month: YearMonth,
    pub bytes: u64,
    pub pinned: bool,
}

/// Why a recorded month is kept or pruned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionReason {
    WithinWindow,
    FutureMonth,
    Pinned,
    MinKeepFloor,
    Expired,
    OverByteCap,
}

/// One keep/prune decision, echoing the input month it applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionDecision {
    pub dataset: String,
    pub month: YearMonth,
    pub keep: bool,
    pub reason: RetentionReason,
    pub bytes: u64,
}

/// Retention policy for recorded datasets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedRetentionPolicy {
    pub keep_months: u32,
    pub min_keep_months: u32,
    pub max_total_bytes: Option<u64>,
    pub prune_pinned: bool,
}

impl Default for RecordedRetentionPolicy {
    fn default() -> Self {
        Self {
            keep_months: DEFAULT_KEEP_MONTHS,
            min_keep_months: DEFAULT_MIN_KEEP_MONTHS,
            max_total_bytes: None,
            prune_pinned: false,
        }
    }
}

impl RecordedRetentionPolicy {
    /// Validate the policy; `Err` describes the first problem.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.keep_months == 0 {
            return Err("keep_months must be at least 1");
        }
        if self.keep_months > MAX_KEEP_MONTHS || self.min_keep_months > MAX_KEEP_MONTHS {
            return Err("month counts must not exceed MAX_KEEP_MONTHS");
        }
        if self.max_total_bytes == Some(0) {
            return Err("max_total_bytes must be positive when set");
        }
        Ok(())
    }

    /// Expired at `reference` by age alone (ignores protections).
    pub fn is_expired(&self, month: YearMonth, reference: YearMonth) -> bool {
        month.months_until(reference) >= i64::from(self.keep_months.max(1))
    }
}

/// The outcome of applying a policy: decisions plus byte totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPlan {
    pub decisions: Vec<RetentionDecision>,
    pub kept_bytes: u64,
    pub pruned_bytes: u64,
    pub cap_overage_bytes: u64,
}

impl RetentionPlan {
    pub fn kept_count(&self) -> usize {
        self.decisions.iter().filter(|d| d.keep).count()
    }

    pub fn pruned_count(&self) -> usize {
        self.decisions.iter().filter(|d| !d.keep).count()
    }
}

/// Apply `policy` to `months` as of the `reference` month.
///
/// Deterministic: decisions are sorted by (month, dataset) regardless
/// of input order, and byte-cap pruning takes the oldest unprotected
/// month first (dataset name breaks ties).
pub fn plan_retention(
    months: &[RecordedMonth],
    reference: YearMonth,
    policy: &RecordedRetentionPolicy,
) -> RetentionPlan {
    let distinct: BTreeSet<YearMonth> = months.iter().map(|m| m.month).collect();
    let floor: BTreeSet<YearMonth> = distinct
        .iter()
        .rev()
        .take(policy.min_keep_months as usize)
        .copied()
        .collect();
    let mut sorted: Vec<&RecordedMonth> = months.iter().collect();
    sorted.sort_by(|a, b| (a.month, &a.dataset).cmp(&(b.month, &b.dataset)));

    let mut decisions: Vec<RetentionDecision> = sorted
        .iter()
        .map(|m| {
            let (keep, reason) = if m.month > reference {
                (true, RetentionReason::FutureMonth)
            } else if m.pinned && !policy.prune_pinned {
                (true, RetentionReason::Pinned)
            } else if floor.contains(&m.month) {
                (true, RetentionReason::MinKeepFloor)
            } else if policy.is_expired(m.month, reference) {
                (false, RetentionReason::Expired)
            } else {
                (true, RetentionReason::WithinWindow)
            };
            RetentionDecision {
                dataset: m.dataset.clone(),
                month: m.month,
                keep,
                reason,
                bytes: m.bytes,
            }
        })
        .collect();

    // Byte cap: decisions are oldest-first; only unprotected
    // (WithinWindow) months may be pruned to satisfy it.
    let total = |keep: bool, ds: &[RetentionDecision]| {
        ds.iter()
            .filter(|d| d.keep == keep)
            .fold(0u64, |acc, d| acc.saturating_add(d.bytes))
    };
    let mut kept_bytes = total(true, &decisions);
    if let Some(cap) = policy.max_total_bytes {
        for decision in decisions.iter_mut() {
            if kept_bytes <= cap {
                break;
            }
            if decision.keep && decision.reason == RetentionReason::WithinWindow {
                decision.keep = false;
                decision.reason = RetentionReason::OverByteCap;
                kept_bytes = kept_bytes.saturating_sub(decision.bytes);
            }
        }
    }
    RetentionPlan {
        pruned_bytes: total(false, &decisions),
        cap_overage_bytes: policy
            .max_total_bytes
            .map_or(0, |cap| kept_bytes.saturating_sub(cap)),
        decisions,
        kept_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ym(year: i32, month: u8) -> YearMonth {
        YearMonth::new(year, month).expect("valid test month")
    }

    fn month(year: i32, month: u8, bytes: u64) -> RecordedMonth {
        let dataset = "btcusdt_15m".to_string();
        RecordedMonth {
            dataset,
            month: ym(year, month),
            bytes,
            pinned: false,
        }
    }
    fn policy(keep_months: u32, min_keep_months: u32) -> RecordedRetentionPolicy {
        RecordedRetentionPolicy {
            keep_months,
            min_keep_months,
            ..Default::default()
        }
    }
    #[test]
    fn year_month_arithmetic() {
        assert_eq!(YearMonth::parse("2026-09"), Some(ym(2026, 9)));
        assert_eq!(YearMonth::parse("2026-13"), None);
        assert_eq!(ym(2026, 11).add_months(2), ym(2027, 1));
        assert_eq!(ym(2026, 1).add_months(-1), ym(2025, 12));
        assert_eq!(ym(2026, 9).months_until(ym(2026, 12)), 3);
        assert_eq!(ym(2026, 12).months_until(ym(2026, 9)), -3);
    }

    #[test]
    fn default_policy_keeps_recorded_sep_to_nov_2026() {
        let months = vec![
            month(2026, 9, 100),
            month(2026, 10, 100),
            month(2026, 11, 100),
        ];
        let plan = plan_retention(&months, ym(2026, 12), &RecordedRetentionPolicy::default());
        assert_eq!((plan.kept_count(), plan.pruned_count()), (3, 0));
        assert_eq!((plan.kept_bytes, plan.cap_overage_bytes), (300, 0));
    }

    #[test]
    fn keep_three_months_expires_the_fourth_oldest() {
        let months = vec![
            month(2026, 9, 10),
            month(2026, 10, 10),
            month(2026, 11, 10),
            month(2026, 12, 10),
        ];
        let pol = policy(3, 0);
        assert!(pol.is_expired(ym(2026, 9), ym(2026, 12)));
        assert!(!pol.is_expired(ym(2026, 10), ym(2026, 12)));
        let plan = plan_retention(&months, ym(2026, 12), &pol);
        assert_eq!((plan.kept_count(), plan.pruned_count()), (3, 1));
        assert_eq!(plan.decisions[0].month, ym(2026, 9));
        assert_eq!(plan.decisions[0].reason, RetentionReason::Expired);
        assert_eq!(plan.pruned_bytes, 10);
    }

    #[test]
    fn min_keep_floor_protects_newest_months_past_window() {
        // Reference far ahead: all expired by age, newest two survive.
        let months = vec![month(2026, 9, 10), month(2026, 10, 10), month(2026, 11, 10)];
        let plan = plan_retention(&months, ym(2028, 1), &policy(3, 2));
        assert_eq!((plan.kept_count(), plan.pruned_count()), (2, 1));
        assert_eq!(plan.decisions[1].reason, RetentionReason::MinKeepFloor);
        assert_eq!(plan.decisions[2].reason, RetentionReason::MinKeepFloor);
    }

    #[test]
    fn pinned_and_future_months_are_never_expired() {
        let mut pinned = month(2025, 1, 10);
        pinned.pinned = true;
        let months = vec![pinned, month(2027, 6, 10)];
        let plan = plan_retention(&months, ym(2026, 12), &policy(3, 0));
        assert_eq!(plan.kept_count(), 2);
        assert_eq!(plan.decisions[0].reason, RetentionReason::Pinned);
        assert_eq!(plan.decisions[1].reason, RetentionReason::FutureMonth);
        // Opting in expires the pinned month; future stays protected.
        let mut opt_in = policy(3, 0);
        opt_in.prune_pinned = true;
        let plan = plan_retention(&months, ym(2026, 12), &opt_in);
        assert_eq!(plan.kept_count(), 1);
        assert_eq!(plan.decisions[0].reason, RetentionReason::Expired);
    }

    #[test]
    fn byte_cap_prunes_oldest_unprotected_first() {
        let months = vec![
            month(2026, 9, 100),
            month(2026, 10, 100),
            month(2026, 11, 100),
            month(2026, 12, 100),
        ];
        let mut pol = policy(12, 1);
        pol.max_total_bytes = Some(250);
        let plan = plan_retention(&months, ym(2026, 12), &pol);
        assert_eq!((plan.kept_bytes, plan.pruned_bytes), (200, 200));
        assert_eq!(plan.decisions[0].reason, RetentionReason::OverByteCap);
        assert_eq!(plan.decisions[1].reason, RetentionReason::OverByteCap);
        assert!(plan.decisions[3].keep);
        assert_eq!(plan.cap_overage_bytes, 0);
    }

    #[test]
    fn byte_cap_reports_overage_when_only_protected_data_remains() {
        let mut pinned = month(2026, 11, 500);
        pinned.pinned = true;
        let months = vec![pinned, month(2026, 12, 500)];
        let mut pol = policy(12, 1);
        pol.max_total_bytes = Some(100);
        let plan = plan_retention(&months, ym(2026, 12), &pol);
        // Pinned Nov and floor-protected Dec cannot be pruned for cap.
        assert_eq!(plan.kept_count(), 2);
        assert_eq!((plan.kept_bytes, plan.cap_overage_bytes), (1_000, 900));
    }

    #[test]
    fn deterministic_order_empty_input_and_validation() {
        let mut eth = month(2026, 11, 10);
        eth.dataset = "ethusdt_15m".to_string();
        let shuffled = vec![eth, month(2026, 11, 10), month(2026, 9, 10)];
        let plan = plan_retention(&shuffled, ym(2026, 12), &policy(12, 0));
        let order: Vec<(&str, YearMonth)> = plan
            .decisions
            .iter()
            .map(|d| (d.dataset.as_str(), d.month))
            .collect();
        assert_eq!(
            order,
            vec![
                ("btcusdt_15m", ym(2026, 9)),
                ("btcusdt_15m", ym(2026, 11)),
                ("ethusdt_15m", ym(2026, 11))
            ]
        );
        let empty = plan_retention(&[], ym(2026, 12), &RecordedRetentionPolicy::default());
        assert!(empty.decisions.is_empty());
        assert_eq!((empty.kept_bytes, empty.pruned_bytes), (0, 0));
        assert!(RecordedRetentionPolicy::default().validate().is_ok());
        assert!(policy(0, 0).validate().is_err());
        assert!(policy(MAX_KEEP_MONTHS + 1, 0).validate().is_err());
        let mut zero_cap = policy(12, 3);
        zero_cap.max_total_bytes = Some(0);
        assert!(zero_cap.validate().is_err());
    }
}
