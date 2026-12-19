//! Audit log entries for strategy comparison runs (Step 5).
//!
//! Records which strategies ran, which parameters each walk-forward fold
//! selected, each fold's return after costs, and each gate verdict. The
//! gate is fixed: pass only when out-of-sample compounded return is
//! strictly positive after costs; zero or negative fails, and nothing here
//! claims profit. Append-only, monotonic timestamps, no duplicate fold or
//! verdict per strategy. Entries serialize to one escaped line each, and
//! returns are integer basis points so serialization is exact.

use std::{collections::BTreeSet, fmt};

/// Strategy family evaluated in a comparison run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CompareStrategy {
    MaCrossover,
    RsiReversion,
    RsiRegime,
    BuyAndHold,
}

impl CompareStrategy {
    const LABELS: [(Self, &'static str); 4] = [
        (Self::MaCrossover, "ma_crossover"),
        (Self::RsiReversion, "rsi_reversion"),
        (Self::RsiRegime, "rsi_regime"),
        (Self::BuyAndHold, "buy_and_hold"),
    ];
    /// Stable lowercase label used in serialized audit lines.
    pub fn as_str(self) -> &'static str {
        Self::LABELS
            .iter()
            .find(|(s, _)| *s == self)
            .map_or("unknown", |(_, l)| *l)
    }
    /// Parses a label produced by [`CompareStrategy::as_str`].
    pub fn parse(label: &str) -> Option<Self> {
        Self::LABELS
            .iter()
            .find(|(_, l)| *l == label)
            .map(|(s, _)| *s)
    }
}

/// Kind of audit event recorded for a comparison run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CompareEventKind {
    RunStarted,
    FoldEvaluated,
    StrategyVerdict,
    RunCompleted,
    RunFailed,
}

impl CompareEventKind {
    const LABELS: [(Self, &'static str); 5] = [
        (Self::RunStarted, "run_started"),
        (Self::FoldEvaluated, "fold_evaluated"),
        (Self::StrategyVerdict, "strategy_verdict"),
        (Self::RunCompleted, "run_completed"),
        (Self::RunFailed, "run_failed"),
    ];
    /// Stable lowercase label used in serialized audit lines.
    pub fn as_str(self) -> &'static str {
        Self::LABELS
            .iter()
            .find(|(k, _)| *k == self)
            .map_or("unknown", |(_, l)| *l)
    }
    /// Parses a label produced by [`CompareEventKind::as_str`].
    pub fn parse(label: &str) -> Option<Self> {
        Self::LABELS
            .iter()
            .find(|(_, l)| *l == label)
            .map(|(k, _)| *k)
    }
    /// Whether this event ends the run; no entry may follow it.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::RunCompleted | Self::RunFailed)
    }
}

/// One immutable audit entry: `seq` gap-free from 0, `time_ms` non-decreasing,
/// optional fields `None` when the kind lacks them. `return_bps` is per-fold
/// or compounded out-of-sample, after costs; `passed` is derived (true exactly
/// when compounded return > 0); `params_label` names selected parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareAuditEntry {
    pub seq: u64,
    pub time_ms: i64,
    pub run_id: String,
    pub kind: CompareEventKind,
    pub strategy: Option<CompareStrategy>,
    pub fold_index: Option<u32>,
    pub return_bps: Option<i64>,
    pub trades: Option<u32>,
    pub passed: Option<bool>,
    pub params_label: String,
    pub detail: String,
}

/// Why an audit entry or serialized line was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareAuditError {
    NonMonotonicTime,
    Lifecycle(String),
    AlreadyTerminated,
    DuplicateFold,
    DuplicateVerdict,
    FoldOutOfRange,
    MalformedLine(String),
}

impl fmt::Display for CompareAuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::NonMonotonicTime => "timestamp went backwards".to_string(),
            Self::Lifecycle(m) => format!("lifecycle violation: {m}"),
            Self::AlreadyTerminated => "run already terminated".to_string(),
            Self::DuplicateFold => "duplicate fold for strategy".to_string(),
            Self::DuplicateVerdict => "duplicate verdict for strategy".to_string(),
            Self::FoldOutOfRange => "fold index out of range".to_string(),
            Self::MalformedLine(m) => format!("malformed audit line: {m}"),
        };
        write!(f, "{msg}")
    }
}

impl std::error::Error for CompareAuditError {}

type AuditResult = Result<(), CompareAuditError>;
use CompareAuditError as E;
use CompareEventKind as K;

/// Append-only audit log for one strategy comparison run.
#[derive(Debug, Clone)]
pub struct CompareAuditLog {
    run_id: String,
    entries: Vec<CompareAuditEntry>,
    expected_folds: Option<u32>,
    seen_folds: BTreeSet<(CompareStrategy, u32)>,
    seen_verdicts: BTreeSet<CompareStrategy>,
}

impl CompareAuditLog {
    /// Creates an empty log; `run_id` must be non-empty, without `|`/newline.
    pub fn new(run_id: &str) -> Result<Self, CompareAuditError> {
        let id = run_id.trim();
        if id.is_empty() || id.contains('|') || id.contains('\n') {
            return Err(E::Lifecycle("invalid run id".into()));
        }
        Ok(Self {
            run_id: id.to_string(),
            entries: Vec::new(),
            expected_folds: None,
            seen_folds: BTreeSet::new(),
            seen_verdicts: BTreeSet::new(),
        })
    }

    /// All entries in recording order.
    pub fn entries(&self) -> &[CompareAuditEntry] {
        &self.entries
    }

    /// Whether a terminal entry has closed the run.
    pub fn is_terminated(&self) -> bool {
        self.entries.last().is_some_and(|e| e.kind.is_terminal())
    }

    /// Records run start at `t` (ms); `folds` bounds later fold indices.
    pub fn record_started(&mut self, t: i64, dataset: &str, folds: u32) -> AuditResult {
        match (
            !self.entries.is_empty(),
            dataset.trim().is_empty(),
            folds == 0,
        ) {
            (true, _, _) => return Err(E::Lifecycle("run_started must be first".into())),
            (_, true, _) => return Err(E::Lifecycle("empty dataset label".into())),
            (_, _, true) => return Err(E::FoldOutOfRange),
            _ => {}
        }
        self.expected_folds = Some(folds);
        self.push(t, K::RunStarted, None, None, None, None, None, "", dataset)
    }

    /// Records fold `fold` of `s`: train-selected `p`, return `bps`, trades.
    pub fn record_fold(
        &mut self,
        t: i64,
        s: CompareStrategy,
        fold: u32,
        p: &str,
        bps: i64,
        trades: u32,
    ) -> AuditResult {
        self.require_running()?;
        if p.trim().is_empty() {
            return Err(E::Lifecycle("empty params label".into()));
        }
        if self.expected_folds.is_some_and(|n| fold >= n) {
            return Err(E::FoldOutOfRange);
        }
        if t < 0 || self.entries.last().is_some_and(|e| t < e.time_ms) {
            return Err(E::NonMonotonicTime);
        }
        if !self.seen_folds.insert((s, fold)) {
            return Err(E::DuplicateFold);
        }
        self.push(
            t,
            K::FoldEvaluated,
            Some(s),
            Some(fold),
            Some(bps),
            Some(trades),
            None,
            p,
            "",
        )
    }

    /// Records `s`'s verdict from compounded `bps`; > 0 passes. Returns it.
    pub fn record_verdict(&mut self, t: i64, s: CompareStrategy, bps: i64) -> Result<bool, E> {
        self.require_running()?;
        if !self.seen_verdicts.insert(s) {
            return Err(E::DuplicateVerdict);
        }
        let passed = bps > 0;
        let detail = if passed {
            "oos>0 after costs"
        } else {
            "oos<=0 after costs"
        };
        self.push(
            t,
            K::StrategyVerdict,
            Some(s),
            None,
            Some(bps),
            None,
            Some(passed),
            "",
            detail,
        )?;
        Ok(passed)
    }

    /// Records the terminal entry: completion, or failure with a reason.
    pub fn record_terminal(&mut self, t: i64, completed: bool, detail: &str) -> AuditResult {
        self.require_running()?;
        if !completed && detail.trim().is_empty() {
            return Err(E::Lifecycle("empty failure reason".into()));
        }
        let kind = if completed {
            K::RunCompleted
        } else {
            K::RunFailed
        };
        self.push(t, kind, None, None, None, None, None, "", detail)
    }

    /// Strategies whose verdict passed, in verdict order; empty is valid.
    pub fn passed_strategies(&self) -> Vec<CompareStrategy> {
        self.entries
            .iter()
            .filter(|e| e.passed == Some(true))
            .filter_map(|e| e.strategy)
            .collect()
    }

    /// Serializes every entry to one escaped line, in order.
    pub fn to_lines(&self) -> Vec<String> {
        self.entries.iter().map(serialize_entry).collect()
    }

    /// Rebuilds from [`CompareAuditLog::to_lines`], re-checking sequence,
    /// run id, time order, lifecycle, and verdict/return consistency. The
    /// fold bound is not serialized, so it is not restored.
    pub fn from_lines(lines: &[String]) -> Result<Self, CompareAuditError> {
        let mut parsed = Vec::with_capacity(lines.len());
        for line in lines {
            parsed.push(parse_entry(line)?);
        }
        let Some(first) = parsed.first() else {
            return Err(E::MalformedLine("no entries".into()));
        };
        if first.kind != K::RunStarted {
            return Err(E::MalformedLine("first entry not run_started".into()));
        }
        let mut log = Self::new(&first.run_id)?;
        for (i, e) in parsed.into_iter().enumerate() {
            if e.seq != i as u64 || e.run_id != log.run_id {
                return Err(E::MalformedLine("sequence or run id mismatch".into()));
            }
            if log.is_terminated() {
                return Err(E::AlreadyTerminated);
            }
            if log.entries.last().is_some_and(|p| e.time_ms < p.time_ms) {
                return Err(E::NonMonotonicTime);
            }
            if e.kind == K::RunStarted && i > 0 {
                return Err(E::Lifecycle("second run_started".into()));
            }
            if e.kind == K::StrategyVerdict && e.passed != e.return_bps.map(|b| b > 0) {
                return Err(E::MalformedLine("verdict contradicts return".into()));
            }
            // Keep duplicate guards consistent for any later appends.
            let fold_key = e
                .strategy
                .zip(e.fold_index)
                .filter(|_| e.kind == K::FoldEvaluated);
            log.seen_folds.extend(fold_key);
            log.seen_verdicts
                .extend(e.strategy.filter(|_| e.kind == K::StrategyVerdict));
            log.entries.push(e);
        }
        Ok(log)
    }

    fn require_running(&self) -> AuditResult {
        match (self.entries.is_empty(), self.is_terminated()) {
            (true, _) => Err(E::Lifecycle("entry before run_started".into())),
            (_, true) => Err(E::AlreadyTerminated),
            _ => Ok(()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        t: i64,
        kind: CompareEventKind,
        s: Option<CompareStrategy>,
        fold: Option<u32>,
        bps: Option<i64>,
        trades: Option<u32>,
        passed: Option<bool>,
        p: &str,
        detail: &str,
    ) -> AuditResult {
        if t < 0 || self.entries.last().is_some_and(|e| t < e.time_ms) {
            return Err(E::NonMonotonicTime);
        }
        self.entries.push(CompareAuditEntry {
            seq: self.entries.len() as u64,
            time_ms: t,
            run_id: self.run_id.clone(),
            kind,
            strategy: s,
            fold_index: fold,
            return_bps: bps,
            trades,
            passed,
            params_label: p.to_string(),
            detail: detail.to_string(),
        });
        Ok(())
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('|', "\\p")
        .replace('\n', "\\n")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut escaped = false;
    for c in text.chars() {
        match (escaped, c) {
            (true, 'p') => out.push('|'),
            (true, 'n') => out.push('\n'),
            (false, '\\') => {}
            (_, other) => out.push(other),
        }
        escaped = !escaped && c == '\\';
    }
    if escaped {
        out.push('\\');
    }
    out
}

fn opt<T: fmt::Display>(value: Option<T>) -> String {
    value.map_or("-".into(), |v| v.to_string())
}

fn serialize_entry(e: &CompareAuditEntry) -> String {
    let strategy = e.strategy.map_or("-", CompareStrategy::as_str);
    let passed = e.passed.map_or("-", |p| if p { "1" } else { "0" });
    format!(
        "v1|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        e.seq,
        e.time_ms,
        escape(&e.run_id),
        e.kind.as_str(),
        strategy,
        opt(e.fold_index),
        opt(e.return_bps),
        opt(e.trades),
        passed,
        escape(&e.params_label),
        escape(&e.detail),
    )
}

fn parse_opt<T: std::str::FromStr>(field: &str) -> Result<Option<T>, E> {
    let parsed = (field != "-").then(|| field.parse::<T>()).transpose();
    parsed.map_err(|_| E::MalformedLine(format!("bad number: {field}")))
}

fn parse_entry(line: &str) -> Result<CompareAuditEntry, E> {
    let f: Vec<&str> = line.split('|').collect();
    if f.len() != 12 || f[0] != "v1" {
        return Err(E::MalformedLine("field count".into()));
    }
    let bad = |what: &str| E::MalformedLine(what.into());
    let kind = CompareEventKind::parse(f[4]).ok_or_else(|| bad("kind"))?;
    let strategy = match f[5] {
        "-" => None,
        label => Some(CompareStrategy::parse(label).ok_or_else(|| bad("strategy"))?),
    };
    let passed = match f[9] {
        "1" => Some(true),
        "0" => Some(false),
        "-" => None,
        _ => return Err(bad("passed")),
    };
    Ok(CompareAuditEntry {
        seq: f[1].parse().map_err(|_| bad("seq"))?,
        time_ms: f[2].parse().map_err(|_| bad("time_ms"))?,
        run_id: unescape(f[3]),
        kind,
        strategy,
        fold_index: parse_opt(f[6])?,
        return_bps: parse_opt(f[7])?,
        trades: parse_opt(f[8])?,
        passed,
        params_label: unescape(f[10]),
        detail: unescape(f[11]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use CompareStrategy as S;

    fn started() -> CompareAuditLog {
        let mut log = CompareAuditLog::new("step5-compare-1").expect("id");
        log.record_started(1_000, "BTCUSDT 15m 12m wf 30d/7d/7d", 47)
            .expect("start");
        log
    }
    #[test]
    fn full_run_records_folds_verdicts_and_completion() {
        let mut log = started();
        log.record_fold(1_100, S::MaCrossover, 0, "fast=9,slow=21", -120, 14)
            .expect("fold");
        log.record_fold(1_200, S::RsiRegime, 0, "rsi=14,buy<30,exit>=60", 45, 3)
            .expect("fold");
        assert!(!log
            .record_verdict(1_300, S::MaCrossover, -1_799)
            .expect("verdict"));
        assert!(log
            .record_verdict(1_400, S::RsiRegime, 210)
            .expect("verdict"));
        log.record_terminal(1_500, true, "done").expect("complete");
        assert_eq!(log.entries().len(), 6);
        assert!(log.is_terminated());
        assert_eq!(log.passed_strategies(), vec![S::RsiRegime]);
    }
    #[test]
    fn zero_return_fails_the_gate() {
        let mut log = started();
        assert!(!log
            .record_verdict(1_100, S::BuyAndHold, 0)
            .expect("verdict"));
        assert!(log.passed_strategies().is_empty());
        assert_eq!(log.entries()[1].passed, Some(false));
    }
    #[test]
    fn lifecycle_is_enforced() {
        let mut log = CompareAuditLog::new("run-a").expect("id");
        assert!(log
            .record_fold(1, S::MaCrossover, 0, "fast=5,slow=21", 0, 0)
            .is_err());
        log.record_started(10, "dataset", 2).expect("start");
        assert!(log.record_started(11, "dataset", 2).is_err());
        log.record_terminal(12, false, "checksum mismatch")
            .expect("fail");
        assert_eq!(
            log.record_terminal(13, true, "late"),
            Err(E::AlreadyTerminated)
        );
        assert!(CompareAuditLog::new("  ").is_err());
        assert!(CompareAuditLog::new("a|b").is_err());
        let mut log = CompareAuditLog::new("run-b").expect("id");
        assert!(log.record_started(1, " ", 47).is_err());
        log.record_started(1, "dataset", 47).expect("start");
        assert!(log.record_fold(2, S::MaCrossover, 0, "", 0, 0).is_err());
    }
    #[test]
    fn duplicates_and_out_of_range_folds_are_rejected() {
        let mut log = started();
        let p = "rsi=7,buy<25,exit>=50";
        log.record_fold(1_100, S::RsiReversion, 3, p, 10, 2)
            .expect("fold");
        assert_eq!(
            log.record_fold(1_200, S::RsiReversion, 3, p, 10, 2),
            Err(E::DuplicateFold)
        );
        assert_eq!(
            log.record_fold(1_200, S::RsiReversion, 47, p, 10, 2),
            Err(E::FoldOutOfRange)
        );
        log.record_verdict(1_300, S::RsiReversion, -5)
            .expect("verdict");
        assert_eq!(
            log.record_verdict(1_400, S::RsiReversion, 500),
            Err(E::DuplicateVerdict)
        );
    }
    #[test]
    fn timestamps_must_not_go_backwards() {
        let mut log = started();
        let early = log.record_fold(999, S::MaCrossover, 0, "fast=5,slow=21", 0, 0);
        assert_eq!(early, Err(E::NonMonotonicTime));
        log.record_fold(1_000, S::MaCrossover, 0, "fast=5,slow=21", 0, 0)
            .expect("equal ok");
        assert_eq!(log.entries()[1].seq, 1);
    }
    #[test]
    fn lines_round_trip_and_tampering_is_rejected() {
        let mut log = started();
        log.record_fold(1_100, S::RsiRegime, 0, "rsi=14|adx<25", -33, 1)
            .expect("fold");
        log.record_verdict(1_200, S::RsiRegime, -33)
            .expect("verdict");
        log.record_terminal(1_300, true, "done \\ all")
            .expect("complete");
        let lines = log.to_lines();
        let restored = CompareAuditLog::from_lines(&lines).expect("restore");
        assert_eq!(restored.entries(), log.entries());
        assert_eq!(restored.to_lines(), lines);
        let mut tampered = lines.clone();
        tampered[2] = tampered[2].replace("|-33|-|0|", "|-33|-|1|");
        assert!(CompareAuditLog::from_lines(&tampered).is_err());
        assert!(CompareAuditLog::from_lines(&[]).is_err());
        assert!(CompareAuditLog::from_lines(&["nonsense".into()]).is_err());
    }
}
