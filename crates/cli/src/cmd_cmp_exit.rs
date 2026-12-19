//! Exit-code mapping for the strategy `compare` command.
//!
//! Compare runs walk-forward evaluation (train 30d, test 7d, step 7d)
//! over recorded BTCUSDT 15m data for MA crossover, RSI mean-reversion,
//! and RSI plus regime filter, beside a buy-and-hold benchmark, with
//! fees and slippage per side. A candidate passes only when its
//! out-of-sample compounded return is strictly positive after costs;
//! zero or negative is a failed gate, reported as such. No
//! profitability or accuracy claim is made anywhere here.
//!
//! Codes separate: completed and passed `0`; completed with a valid
//! report but no candidate passed `3` ([`CMP_EXIT_GATE_FAILED`], a
//! research result, not a program error); and runs that produced no
//! trustworthy report, which use `sysexits.h`-style codes matching the
//! CLI (`2` usage, `65` data, `66` missing input, `70` internal, `73`
//! output, `77` permission, `78` config, `130` interrupted). Under
//! [`GatePolicy::ReportOnly`] a completed run exits `0` even when all
//! candidates fail; errors are non-zero under both policies, so a gate
//! verdict never comes from a failed run. Buy-and-hold is a benchmark,
//! not a candidate, and never counts toward passing: callers pass only
//! candidate returns to [`GateVerdict::from_oos_returns`]. Self-contained,
//! no I/O. Testnet-only; live requests are refused before comparison.

use std::fmt;
use std::io;

/// Completed run; under gate enforcement at least one candidate passed.
pub const CMP_EXIT_SUCCESS: i32 = 0;
/// General, unclassified failure.
pub const CMP_EXIT_GENERAL_ERROR: i32 = 1;
/// Invalid compare parameters from the command line.
pub const CMP_EXIT_USAGE_ERROR: i32 = 2;
/// Completed, valid report, but no candidate passed the gate.
/// Distinct from error codes: "strategy failed", not "program failed".
pub const CMP_EXIT_GATE_FAILED: i32 = 3;
/// Dataset or result data present but unusable (`EX_DATAERR`).
pub const CMP_EXIT_DATA_ERROR: i32 = 65;
/// Dataset missing or unreadable (`EX_NOINPUT`).
pub const CMP_EXIT_INPUT_ERROR: i32 = 66;
/// Internal software error (`EX_SOFTWARE`).
pub const CMP_EXIT_SOFTWARE_ERROR: i32 = 70;
/// Report output cannot be created (`EX_CANTCREAT`).
pub const CMP_EXIT_OUTPUT_ERROR: i32 = 73;
/// Insufficient permission (`EX_NOPERM`).
pub const CMP_EXIT_PERMISSION_ERROR: i32 = 77;
/// Configuration error (`EX_CONFIG`); also refused live execution
/// (testnet-only tool: no orders, no keys).
pub const CMP_EXIT_CONFIG_ERROR: i32 = 78;
/// Interrupted by the user (`128 + SIGINT`).
pub const CMP_EXIT_INTERRUPTED: i32 = 130;

/// Whether a completed comparison must pass the gate to exit `0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GatePolicy {
    /// Exit `0` whenever a valid report was produced.
    ReportOnly,
    /// Exit [`CMP_EXIT_GATE_FAILED`] when no candidate passed.
    EnforcePassGate,
}

impl GatePolicy {
    /// Stable machine-readable name (lowercase snake case).
    pub fn name(self) -> &'static str {
        match self {
            Self::ReportOnly => "report_only",
            Self::EnforcePassGate => "enforce_pass_gate",
        }
    }
}

impl fmt::Display for GatePolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Pass-gate verdict over candidate strategies (never the benchmark).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateVerdict {
    candidate_count: usize,
    passing_count: usize,
    best_oos_return: f64,
}

impl GateVerdict {
    /// Evaluates the gate from candidate OOS compounded returns
    /// (fractions net of costs). Strictly positive passes; zero fails.
    /// `None` for no candidates or any non-finite return: neither
    /// supports an honest verdict, so map it to an error outcome.
    pub fn from_oos_returns(oos_returns: &[f64]) -> Option<Self> {
        if oos_returns.is_empty() || oos_returns.iter().any(|value| !value.is_finite()) {
            return None;
        }
        let passing_count = oos_returns.iter().filter(|value| **value > 0.0).count();
        let best_oos_return = oos_returns
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        Some(Self {
            candidate_count: oos_returns.len(),
            passing_count,
            best_oos_return,
        })
    }

    /// Number of candidate strategies evaluated.
    pub fn candidate_count(self) -> usize {
        self.candidate_count
    }

    /// Number of candidates with strictly positive OOS return.
    pub fn passing_count(self) -> usize {
        self.passing_count
    }

    /// Highest candidate OOS return, kept signed when all are negative.
    pub fn best_oos_return(self) -> f64 {
        self.best_oos_return
    }

    /// Whether at least one candidate passed the gate.
    pub fn passed(self) -> bool {
        self.passing_count > 0
    }

    /// Exit code for a completed run with this verdict.
    pub fn exit_code(self, policy: GatePolicy) -> i32 {
        match policy {
            GatePolicy::ReportOnly => CMP_EXIT_SUCCESS,
            GatePolicy::EnforcePassGate if self.passed() => CMP_EXIT_SUCCESS,
            GatePolicy::EnforcePassGate => CMP_EXIT_GATE_FAILED,
        }
    }
}

/// How a compare run ended, classified for exit-code mapping.
/// Several kinds share a code; name/description carry the detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompareOutcome {
    /// Report produced; at least one candidate passed the gate.
    CompletedGatePassed,
    /// Report produced; no candidate passed. Valid, not an error.
    CompletedGateFailed,
    /// Invalid windows, grids, thresholds, or cost assumptions.
    InvalidParameters,
    /// The recorded dataset file does not exist or cannot be read.
    DatasetMissing,
    /// Reading the dataset was denied by file permissions.
    DatasetPermissionDenied,
    /// Dataset empty, malformed, out of order, or checksum mismatch.
    DatasetInvalid,
    /// Too few candles for warmup or for even one walk-forward fold.
    InsufficientData,
    /// No candidate strategies were configured to compare.
    NoCandidates,
    /// A computed OOS return was non-finite, so no verdict is honest.
    InvalidResult,
    /// Live execution was requested and refused (testnet-only tool).
    LiveRefused,
    /// The report output file could not be created or written.
    OutputWriteFailed,
    /// The user interrupted the run.
    Interrupted,
    /// Internal software error; this indicates a bug.
    Internal,
    /// Unclassified failure.
    General,
}

impl CompareOutcome {
    /// Every compare outcome, completed runs first.
    pub const ALL: &'static [Self] = &[
        Self::CompletedGatePassed,
        Self::CompletedGateFailed,
        Self::InvalidParameters,
        Self::DatasetMissing,
        Self::DatasetPermissionDenied,
        Self::DatasetInvalid,
        Self::InsufficientData,
        Self::NoCandidates,
        Self::InvalidResult,
        Self::LiveRefused,
        Self::OutputWriteFailed,
        Self::Interrupted,
        Self::Internal,
        Self::General,
    ];

    /// Outcome for a completed run, from its gate verdict.
    pub fn completed(verdict: GateVerdict) -> Self {
        if verdict.passed() {
            Self::CompletedGatePassed
        } else {
            Self::CompletedGateFailed
        }
    }

    /// Numeric exit code; policy affects only `CompletedGateFailed`.
    pub fn exit_code(self, policy: GatePolicy) -> i32 {
        match self {
            Self::CompletedGatePassed => CMP_EXIT_SUCCESS,
            Self::CompletedGateFailed => match policy {
                GatePolicy::ReportOnly => CMP_EXIT_SUCCESS,
                GatePolicy::EnforcePassGate => CMP_EXIT_GATE_FAILED,
            },
            Self::InvalidParameters => CMP_EXIT_USAGE_ERROR,
            Self::DatasetMissing => CMP_EXIT_INPUT_ERROR,
            Self::DatasetPermissionDenied => CMP_EXIT_PERMISSION_ERROR,
            Self::DatasetInvalid | Self::InsufficientData => CMP_EXIT_DATA_ERROR,
            Self::NoCandidates | Self::LiveRefused => CMP_EXIT_CONFIG_ERROR,
            Self::InvalidResult | Self::Internal => CMP_EXIT_SOFTWARE_ERROR,
            Self::OutputWriteFailed => CMP_EXIT_OUTPUT_ERROR,
            Self::Interrupted => CMP_EXIT_INTERRUPTED,
            Self::General => CMP_EXIT_GENERAL_ERROR,
        }
    }

    /// Stable machine-readable name (lowercase snake case).
    pub fn name(self) -> &'static str {
        match self {
            Self::CompletedGatePassed => "completed_gate_passed",
            Self::CompletedGateFailed => "completed_gate_failed",
            Self::InvalidParameters => "invalid_parameters",
            Self::DatasetMissing => "dataset_missing",
            Self::DatasetPermissionDenied => "dataset_permission_denied",
            Self::DatasetInvalid => "dataset_invalid",
            Self::InsufficientData => "insufficient_data",
            Self::NoCandidates => "no_candidates",
            Self::InvalidResult => "invalid_result",
            Self::LiveRefused => "live_refused",
            Self::OutputWriteFailed => "output_write_failed",
            Self::Interrupted => "interrupted",
            Self::Internal => "internal_error",
            Self::General => "general_error",
        }
    }

    /// Short human-readable explanation, including what to check.
    pub fn description(self) -> &'static str {
        match self {
            Self::CompletedGatePassed => "report complete; a candidate passed the gate",
            Self::CompletedGateFailed => "report complete; no candidate passed the gate",
            Self::InvalidParameters => "invalid compare parameters; check grids and costs",
            Self::DatasetMissing => "recorded dataset not found or unreadable; check the path",
            Self::DatasetPermissionDenied => "permission denied reading the recorded dataset",
            Self::DatasetInvalid => "recorded dataset is malformed or failed its checksum",
            Self::InsufficientData => "dataset too short for warmup or one walk-forward fold",
            Self::NoCandidates => "no candidate strategies configured to compare",
            Self::InvalidResult => "computed OOS return was not finite; no verdict is honest",
            Self::LiveRefused => "live execution refused; this tool is testnet-only",
            Self::OutputWriteFailed => "report output could not be written",
            Self::Interrupted => "interrupted by the user",
            Self::Internal => "internal software error; this is a bug",
            Self::General => "general failure",
        }
    }

    /// Whether a valid report was produced (failed gate included).
    pub fn is_completed(self) -> bool {
        matches!(self, Self::CompletedGatePassed | Self::CompletedGateFailed)
    }

    /// Whether this is a run error, not a research result.
    pub fn is_error(self) -> bool {
        !self.is_completed()
    }

    /// Whether the user can fix it without a code change.
    pub fn is_user_fixable(self) -> bool {
        matches!(
            self,
            Self::InvalidParameters
                | Self::DatasetMissing
                | Self::DatasetPermissionDenied
                | Self::DatasetInvalid
                | Self::InsufficientData
                | Self::NoCandidates
                | Self::LiveRefused
                | Self::OutputWriteFailed
        )
    }

    /// Classifies an I/O error raised while opening the dataset.
    pub fn from_dataset_io_error_kind(kind: io::ErrorKind) -> Self {
        match kind {
            io::ErrorKind::NotFound => Self::DatasetMissing,
            io::ErrorKind::PermissionDenied => Self::DatasetPermissionDenied,
            _ => Self::DatasetMissing,
        }
    }
}

impl fmt::Display for CompareOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name(), self.description())
    }
}

/// Exit code for a run; an error always wins over the gate verdict,
/// so a broken run can never exit as a pass.
pub fn compare_exit_code(result: Result<GateVerdict, CompareOutcome>, policy: GatePolicy) -> i32 {
    match result {
        Ok(verdict) => verdict.exit_code(policy),
        Err(outcome) => outcome.exit_code(policy),
    }
}

/// Every numeric exit code this module can produce, ascending.
pub const CMP_EXIT_CODES: &[i32] = &[
    CMP_EXIT_SUCCESS,
    CMP_EXIT_GENERAL_ERROR,
    CMP_EXIT_USAGE_ERROR,
    CMP_EXIT_GATE_FAILED,
    CMP_EXIT_DATA_ERROR,
    CMP_EXIT_INPUT_ERROR,
    CMP_EXIT_SOFTWARE_ERROR,
    CMP_EXIT_OUTPUT_ERROR,
    CMP_EXIT_PERMISSION_ERROR,
    CMP_EXIT_CONFIG_ERROR,
    CMP_EXIT_INTERRUPTED,
];

/// Whether a numeric code is one this module defines.
pub fn is_cmp_exit_code(code: i32) -> bool {
    CMP_EXIT_CODES.contains(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_passes_only_on_strictly_positive_oos_return() {
        let verdict = GateVerdict::from_oos_returns(&[-0.18, 0.0, 0.02])
            .expect("finite non-empty returns give a verdict");
        assert_eq!(verdict.candidate_count(), 3);
        assert_eq!(verdict.passing_count(), 1);
        assert!(verdict.passed());
        assert!((verdict.best_oos_return() - 0.02).abs() < 1e-12);
        let zero_only = GateVerdict::from_oos_returns(&[0.0]).expect("zero gives a verdict");
        assert!(!zero_only.passed(), "exactly zero must fail the gate");
    }

    #[test]
    fn negative_result_is_gate_failure_not_program_error() {
        let verdict = GateVerdict::from_oos_returns(&[-0.18, -0.04, -0.25]).expect("verdict");
        assert!(!verdict.passed());
        assert!((verdict.best_oos_return() - (-0.04)).abs() < 1e-12);
        let outcome = CompareOutcome::completed(verdict);
        assert_eq!(outcome, CompareOutcome::CompletedGateFailed);
        assert!(outcome.is_completed());
        assert!(!outcome.is_error());
        assert_eq!(outcome.exit_code(GatePolicy::EnforcePassGate), 3);
        assert_eq!(outcome.exit_code(GatePolicy::ReportOnly), 0);
        assert_eq!(verdict.exit_code(GatePolicy::EnforcePassGate), 3);
    }

    #[test]
    fn empty_or_non_finite_returns_give_no_verdict() {
        assert!(GateVerdict::from_oos_returns(&[]).is_none());
        assert!(GateVerdict::from_oos_returns(&[0.01, f64::NAN]).is_none());
        assert!(GateVerdict::from_oos_returns(&[f64::INFINITY]).is_none());
        assert_eq!(
            CompareOutcome::NoCandidates.exit_code(GatePolicy::ReportOnly),
            CMP_EXIT_CONFIG_ERROR
        );
        assert_eq!(
            CompareOutcome::InvalidResult.exit_code(GatePolicy::EnforcePassGate),
            CMP_EXIT_SOFTWARE_ERROR
        );
    }

    #[test]
    fn error_outcomes_map_to_sysexits_codes_under_both_policies() {
        let cases = [
            (CompareOutcome::InvalidParameters, 2),
            (CompareOutcome::DatasetInvalid, 65),
            (CompareOutcome::InsufficientData, 65),
            (CompareOutcome::DatasetMissing, 66),
            (CompareOutcome::Internal, 70),
            (CompareOutcome::OutputWriteFailed, 73),
            (CompareOutcome::DatasetPermissionDenied, 77),
            (CompareOutcome::LiveRefused, 78),
            (CompareOutcome::Interrupted, 130),
            (CompareOutcome::General, 1),
        ];
        for (outcome, code) in cases {
            for policy in [GatePolicy::ReportOnly, GatePolicy::EnforcePassGate] {
                assert_eq!(outcome.exit_code(policy), code, "{}", outcome.name());
            }
            assert!(outcome.is_error());
            assert!(!outcome.is_completed());
        }
        assert!(CompareOutcome::LiveRefused.is_user_fixable());
        assert!(!CompareOutcome::Internal.is_user_fixable());
        assert!(!CompareOutcome::CompletedGateFailed.is_user_fixable());
    }

    #[test]
    fn run_result_prefers_error_over_gate_verdict() {
        let passing = GateVerdict::from_oos_returns(&[0.03]).expect("verdict");
        assert_eq!(
            compare_exit_code(Ok(passing), GatePolicy::EnforcePassGate),
            0
        );
        let failing = GateVerdict::from_oos_returns(&[-0.03]).expect("verdict");
        assert_eq!(
            compare_exit_code(Ok(failing), GatePolicy::EnforcePassGate),
            3
        );
        assert_eq!(compare_exit_code(Ok(failing), GatePolicy::ReportOnly), 0);
        let err = Err(CompareOutcome::DatasetInvalid);
        assert_eq!(
            compare_exit_code(err, GatePolicy::ReportOnly),
            CMP_EXIT_DATA_ERROR
        );
    }

    #[test]
    fn all_outcomes_have_unique_names_and_known_codes() {
        let mut names: Vec<&str> = CompareOutcome::ALL.iter().map(|o| o.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CompareOutcome::ALL.len());
        for outcome in CompareOutcome::ALL {
            assert!(!outcome.description().is_empty(), "{}", outcome.name());
            for policy in [GatePolicy::ReportOnly, GatePolicy::EnforcePassGate] {
                assert!(is_cmp_exit_code(outcome.exit_code(policy)));
            }
            assert_eq!(outcome.is_error(), !outcome.is_completed());
        }
        assert_eq!(GatePolicy::EnforcePassGate.name(), "enforce_pass_gate");
        assert_eq!(GatePolicy::ReportOnly.to_string(), "report_only");
    }

    #[test]
    fn code_table_is_sorted_and_gate_code_is_distinct() {
        let mut previous: Option<i32> = None;
        for code in CMP_EXIT_CODES {
            if let Some(prev) = previous {
                assert!(*code > prev, "codes must ascend without duplicates");
            }
            previous = Some(*code);
        }
        for code in [-1, 4, 64, 67, 79, 129, i32::MAX] {
            assert!(!is_cmp_exit_code(code));
        }
        assert_ne!(CMP_EXIT_GATE_FAILED, CMP_EXIT_GENERAL_ERROR);
        assert_ne!(CMP_EXIT_GATE_FAILED, CMP_EXIT_USAGE_ERROR);
    }

    #[test]
    fn io_kinds_and_display_are_stable() {
        let from_io = CompareOutcome::from_dataset_io_error_kind;
        assert_eq!(
            from_io(io::ErrorKind::NotFound),
            CompareOutcome::DatasetMissing
        );
        assert_eq!(
            from_io(io::ErrorKind::PermissionDenied),
            CompareOutcome::DatasetPermissionDenied
        );
        assert_eq!(
            from_io(io::ErrorKind::InvalidData),
            CompareOutcome::DatasetMissing
        );
        assert_eq!(
            CompareOutcome::CompletedGateFailed.to_string(),
            "completed_gate_failed: report complete; no candidate passed the gate"
        );
    }
}
