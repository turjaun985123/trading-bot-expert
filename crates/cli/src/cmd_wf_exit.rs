//! Exit codes for dataset and walk-forward errors.
//!
//! The walk-forward command reads a recorded candle dataset (for
//! example `data/btcusdt_15m_recorded.csv`), selects MA parameters on
//! each train window only, and reports out-of-sample metrics. When it
//! cannot run, scripts and CI need to tell apart a missing dataset, a
//! malformed dataset, a bad parameter grid, and an internal bug, so
//! each failure class maps to a stable process exit code. Values
//! follow `sysexits.h` and match the CLI-wide conventions. This
//! module is self-contained and performs no I/O. Exit codes describe
//! how the program ran; a successful run can still report a negative
//! out-of-sample result.

use std::fmt;
use std::io;

/// Completed walk-forward run.
pub const WF_EXIT_SUCCESS: i32 = 0;
/// General, unclassified failure.
pub const WF_EXIT_GENERAL_ERROR: i32 = 1;
/// Invalid walk-forward parameters from the command line.
pub const WF_EXIT_USAGE_ERROR: i32 = 2;
/// Dataset present but unusable (`EX_DATAERR`).
pub const WF_EXIT_DATA_ERROR: i32 = 65;
/// Dataset missing or unreadable (`EX_NOINPUT`).
pub const WF_EXIT_INPUT_ERROR: i32 = 66;
/// Internal software error (`EX_SOFTWARE`).
pub const WF_EXIT_SOFTWARE_ERROR: i32 = 70;
/// Report output cannot be created (`EX_CANTCREAT`).
pub const WF_EXIT_OUTPUT_ERROR: i32 = 73;
/// Insufficient permission (`EX_NOPERM`).
pub const WF_EXIT_PERMISSION_ERROR: i32 = 77;

/// A dataset or walk-forward failure, classified for exit-code mapping.
///
/// Command code classifies its error with this enum and lets
/// [`WfErrorKind::exit_code`] pick the process code, which keeps the
/// numeric mapping in exactly one place. Several kinds share a code
/// (for example every malformed-dataset kind is `65`); the kind name
/// and description carry the specific detail for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WfErrorKind {
    /// The dataset file does not exist.
    DatasetNotFound,
    /// The dataset file exists but cannot be read (other I/O error).
    DatasetUnreadable,
    /// Reading the dataset was denied by file permissions.
    DatasetPermissionDenied,
    /// The dataset contains no candles.
    DatasetEmpty,
    /// A row failed to parse or held invalid values (non-finite or
    /// non-positive prices, negative volume).
    DatasetMalformed,
    /// Timestamps are not strictly increasing, so closed-bar signals
    /// and next-open fills cannot be trusted.
    DatasetOutOfOrder,
    /// The checksum does not match the recorded value, so the file
    /// is not the dataset the run claims to use.
    DatasetChecksumMismatch,
    /// Fewer candles than the slowest MA period needs for warmup.
    InsufficientCandles,
    /// The dataset is too short for even one train/test fold.
    NoFoldsProduced,
    /// Train, test, or step window sizes are invalid.
    InvalidWindow,
    /// The MA grid is empty or has no pair with `fast < slow`.
    InvalidGrid,
    /// Fee or slippage assumptions are negative or non-finite.
    InvalidCost,
    /// The report output file could not be created or written.
    OutputWriteFailed,
    /// Internal software error; this indicates a bug.
    Internal,
    /// Unclassified failure.
    General,
}

impl WfErrorKind {
    /// Every walk-forward error kind, grouped by category.
    pub const ALL: &'static [Self] = &[
        Self::DatasetNotFound,
        Self::DatasetUnreadable,
        Self::DatasetPermissionDenied,
        Self::DatasetEmpty,
        Self::DatasetMalformed,
        Self::DatasetOutOfOrder,
        Self::DatasetChecksumMismatch,
        Self::InsufficientCandles,
        Self::NoFoldsProduced,
        Self::InvalidWindow,
        Self::InvalidGrid,
        Self::InvalidCost,
        Self::OutputWriteFailed,
        Self::Internal,
        Self::General,
    ];

    /// Numeric process exit code for this failure.
    pub fn exit_code(self) -> i32 {
        match self {
            Self::DatasetNotFound | Self::DatasetUnreadable => WF_EXIT_INPUT_ERROR,
            Self::DatasetPermissionDenied => WF_EXIT_PERMISSION_ERROR,
            Self::DatasetEmpty
            | Self::DatasetMalformed
            | Self::DatasetOutOfOrder
            | Self::DatasetChecksumMismatch
            | Self::InsufficientCandles
            | Self::NoFoldsProduced => WF_EXIT_DATA_ERROR,
            Self::InvalidWindow | Self::InvalidGrid | Self::InvalidCost => WF_EXIT_USAGE_ERROR,
            Self::OutputWriteFailed => WF_EXIT_OUTPUT_ERROR,
            Self::Internal => WF_EXIT_SOFTWARE_ERROR,
            Self::General => WF_EXIT_GENERAL_ERROR,
        }
    }

    /// Stable machine-readable name (lowercase snake case, never
    /// changes), suitable for logs and `--json` output.
    pub fn name(self) -> &'static str {
        match self {
            Self::DatasetNotFound => "dataset_not_found",
            Self::DatasetUnreadable => "dataset_unreadable",
            Self::DatasetPermissionDenied => "dataset_permission_denied",
            Self::DatasetEmpty => "dataset_empty",
            Self::DatasetMalformed => "dataset_malformed",
            Self::DatasetOutOfOrder => "dataset_out_of_order",
            Self::DatasetChecksumMismatch => "dataset_checksum_mismatch",
            Self::InsufficientCandles => "insufficient_candles",
            Self::NoFoldsProduced => "no_folds_produced",
            Self::InvalidWindow => "invalid_window",
            Self::InvalidGrid => "invalid_grid",
            Self::InvalidCost => "invalid_cost",
            Self::OutputWriteFailed => "output_write_failed",
            Self::Internal => "internal_error",
            Self::General => "general_error",
        }
    }

    /// Short human-readable explanation, including what to check.
    pub fn description(self) -> &'static str {
        match self {
            Self::DatasetNotFound => "dataset file not found; check the path",
            Self::DatasetUnreadable => "dataset file could not be read",
            Self::DatasetPermissionDenied => "permission denied reading dataset",
            Self::DatasetEmpty => "dataset contains no candles",
            Self::DatasetMalformed => "dataset contains malformed rows",
            Self::DatasetOutOfOrder => "dataset timestamps are not increasing",
            Self::DatasetChecksumMismatch => "dataset checksum mismatch",
            Self::InsufficientCandles => "not enough candles for MA warmup",
            Self::NoFoldsProduced => "dataset too short for one fold",
            Self::InvalidWindow => "invalid train/test/step window",
            Self::InvalidGrid => "grid needs at least one fast < slow pair",
            Self::InvalidCost => "fees and slippage must be finite and >= 0 bps",
            Self::OutputWriteFailed => "report output could not be written",
            Self::Internal => "internal software error; this is a bug",
            Self::General => "general failure",
        }
    }

    /// Whether the user can fix the problem without a code change:
    /// dataset, parameter, and output failures yes; internal and
    /// unclassified failures no.
    pub fn is_user_fixable(self) -> bool {
        !matches!(self, Self::Internal | Self::General)
    }

    /// Classifies an I/O error raised while opening the dataset.
    ///
    /// A missing file and a permission denial keep their distinct
    /// codes; every other I/O failure is unreadable input.
    pub fn from_dataset_io_error_kind(kind: io::ErrorKind) -> Self {
        match kind {
            io::ErrorKind::NotFound => Self::DatasetNotFound,
            io::ErrorKind::PermissionDenied => Self::DatasetPermissionDenied,
            _ => Self::DatasetUnreadable,
        }
    }
}

impl fmt::Display for WfErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.name(),
            self.exit_code(),
            self.description()
        )
    }
}

impl From<WfErrorKind> for i32 {
    fn from(kind: WfErrorKind) -> Self {
        kind.exit_code()
    }
}

/// Exit code for a walk-forward run result: `0` on success,
/// otherwise the code mapped from the failure kind.
pub fn wf_exit_code(result: Result<(), WfErrorKind>) -> i32 {
    match result {
        Ok(()) => WF_EXIT_SUCCESS,
        Err(kind) => kind.exit_code(),
    }
}

/// Every numeric exit code this module can produce, ascending.
pub const WF_EXIT_CODES: &[i32] = &[
    WF_EXIT_SUCCESS,
    WF_EXIT_GENERAL_ERROR,
    WF_EXIT_USAGE_ERROR,
    WF_EXIT_DATA_ERROR,
    WF_EXIT_INPUT_ERROR,
    WF_EXIT_SOFTWARE_ERROR,
    WF_EXIT_OUTPUT_ERROR,
    WF_EXIT_PERMISSION_ERROR,
];

/// Whether a numeric code is one this module defines.
pub fn is_wf_exit_code(code: i32) -> bool {
    WF_EXIT_CODES.contains(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dataset_errors_map_to_data_and_input_codes() {
        assert_eq!(WfErrorKind::DatasetNotFound.exit_code(), 66);
        assert_eq!(WfErrorKind::DatasetUnreadable.exit_code(), 66);
        assert_eq!(WfErrorKind::DatasetPermissionDenied.exit_code(), 77);
        for kind in [
            WfErrorKind::DatasetEmpty,
            WfErrorKind::DatasetMalformed,
            WfErrorKind::DatasetOutOfOrder,
            WfErrorKind::DatasetChecksumMismatch,
            WfErrorKind::InsufficientCandles,
            WfErrorKind::NoFoldsProduced,
        ] {
            assert_eq!(kind.exit_code(), WF_EXIT_DATA_ERROR, "{}", kind.name());
            assert!(kind.is_user_fixable());
        }
    }

    #[test]
    fn parameter_errors_are_usage_errors() {
        for kind in [
            WfErrorKind::InvalidWindow,
            WfErrorKind::InvalidGrid,
            WfErrorKind::InvalidCost,
        ] {
            assert_eq!(kind.exit_code(), WF_EXIT_USAGE_ERROR);
            assert!(kind.is_user_fixable());
        }
        assert_eq!(WfErrorKind::OutputWriteFailed.exit_code(), 73);
        assert_eq!(WfErrorKind::Internal.exit_code(), 70);
        assert_eq!(WfErrorKind::General.exit_code(), 1);
        assert!(!WfErrorKind::Internal.is_user_fixable());
        assert!(!WfErrorKind::General.is_user_fixable());
    }

    #[test]
    fn all_kinds_have_unique_names_and_known_codes() {
        let mut names: Vec<&str> = WfErrorKind::ALL.iter().map(|k| k.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), WfErrorKind::ALL.len());
        for kind in WfErrorKind::ALL {
            assert!(is_wf_exit_code(kind.exit_code()), "{}", kind.name());
            assert!(!kind.description().is_empty());
            assert_ne!(kind.exit_code(), WF_EXIT_SUCCESS);
        }
    }

    #[test]
    fn io_error_kinds_classify_dataset_failures() {
        assert_eq!(
            WfErrorKind::from_dataset_io_error_kind(io::ErrorKind::NotFound),
            WfErrorKind::DatasetNotFound
        );
        assert_eq!(
            WfErrorKind::from_dataset_io_error_kind(io::ErrorKind::PermissionDenied),
            WfErrorKind::DatasetPermissionDenied
        );
        assert_eq!(
            WfErrorKind::from_dataset_io_error_kind(io::ErrorKind::InvalidData),
            WfErrorKind::DatasetUnreadable
        );
    }

    #[test]
    fn run_result_maps_to_success_or_failure_code() {
        assert_eq!(wf_exit_code(Ok(())), WF_EXIT_SUCCESS);
        assert_eq!(
            wf_exit_code(Err(WfErrorKind::NoFoldsProduced)),
            WF_EXIT_DATA_ERROR
        );
        assert_eq!(i32::from(WfErrorKind::InvalidGrid), WF_EXIT_USAGE_ERROR);
    }

    #[test]
    fn code_table_is_sorted_without_duplicates() {
        let mut previous: Option<i32> = None;
        for code in WF_EXIT_CODES {
            if let Some(prev) = previous {
                assert!(*code > prev, "codes must ascend without duplicates");
            }
            previous = Some(*code);
        }
        for code in [-1, 3, 64, 67, 78, 130, i32::MAX] {
            assert!(!is_wf_exit_code(code));
        }
    }

    #[test]
    fn display_format_is_stable() {
        assert_eq!(
            WfErrorKind::DatasetMalformed.to_string(),
            "dataset_malformed (65): dataset contains malformed rows"
        );
        assert_eq!(
            WfErrorKind::InvalidGrid.to_string(),
            "invalid_grid (2): grid needs at least one fast < slow pair"
        );
    }
}
