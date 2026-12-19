//! Exit code constants and mapping for the Trading Bot Expert CLI.
//!
//! The CLI uses a small, stable set of process exit codes so scripts and
//! CI jobs can distinguish a usage mistake from a configuration problem,
//! a transient network failure, or an internal software error. Codes
//! follow the conventions of `sysexits.h` where a suitable value exists:
//! `0` for success, `1` for a general failure, `2` for a usage error,
//! and the `64..=78` range for specific failure classes. `130`
//! (`128 + SIGINT`) reports interruption by the user.
//!
//! This module is self-contained and performs no I/O. Callers map their
//! own error kinds onto [`CliExitCode`] (directly or via
//! [`CliErrorKind`]) and then terminate with [`CliExitCode::code`] or
//! [`CliExitCode::to_process_exit_code`]. Exit codes carry no promise
//! about trading outcomes; they only describe how the program itself ran.

use std::fmt;

/// Process exit code for successful completion.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code for a general, unclassified failure.
pub const EXIT_GENERAL_ERROR: i32 = 1;
/// Process exit code for an invalid command line (bad flag or argument).
pub const EXIT_USAGE_ERROR: i32 = 2;
/// Process exit code for invalid or malformed input data (`EX_DATAERR`).
pub const EXIT_DATA_ERROR: i32 = 65;
/// Process exit code for missing input, such as an absent file
/// (`EX_NOINPUT`).
pub const EXIT_INPUT_ERROR: i32 = 66;
/// Process exit code for a required service being unavailable
/// (`EX_UNAVAILABLE`).
pub const EXIT_UNAVAILABLE: i32 = 69;
/// Process exit code for an internal software error (`EX_SOFTWARE`).
pub const EXIT_SOFTWARE_ERROR: i32 = 70;
/// Process exit code for a temporary failure worth retrying
/// (`EX_TEMPFAIL`), such as a transient network error.
pub const EXIT_TEMPORARY_FAILURE: i32 = 75;
/// Process exit code for insufficient permission (`EX_NOPERM`).
pub const EXIT_PERMISSION_ERROR: i32 = 77;
/// Process exit code for a configuration error (`EX_CONFIG`).
pub const EXIT_CONFIG_ERROR: i32 = 78;
/// Process exit code for interruption by the user (`128 + SIGINT`).
pub const EXIT_INTERRUPTED: i32 = 130;

/// Broad class of an exit code, for grouping in logs and summaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitCategory {
    /// The program completed successfully.
    Success,
    /// The user can fix the problem (usage, input, config, permission).
    User,
    /// The failure may clear on its own; retrying can help.
    Transient,
    /// An internal or environment failure outside the user's control.
    System,
}

impl ExitCategory {
    /// Stable lowercase name of the category, suitable for log output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::User => "user",
            Self::Transient => "transient",
            Self::System => "system",
        }
    }
}

impl fmt::Display for ExitCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A process exit code understood by the CLI.
///
/// The numeric values are stable: scripts may rely on them. New
/// variants may be added, but existing codes never change meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliExitCode {
    /// Successful completion.
    Success,
    /// General, unclassified failure.
    GeneralError,
    /// Invalid command line: unknown flag or bad argument value.
    UsageError,
    /// Invalid or malformed input data.
    DataError,
    /// Missing input, such as a file that does not exist.
    InputError,
    /// A required service is unavailable.
    Unavailable,
    /// Internal software error; this indicates a bug.
    SoftwareError,
    /// Temporary failure, such as a transient network error.
    TemporaryFailure,
    /// Insufficient permission for the requested action.
    PermissionError,
    /// Configuration is missing, invalid, or inconsistent.
    ConfigError,
    /// The user interrupted the program (for example with Ctrl-C).
    Interrupted,
}

impl CliExitCode {
    /// Every exit code the CLI can produce, in ascending numeric order.
    pub const ALL: &'static [Self] = &[
        Self::Success,
        Self::GeneralError,
        Self::UsageError,
        Self::DataError,
        Self::InputError,
        Self::Unavailable,
        Self::SoftwareError,
        Self::TemporaryFailure,
        Self::PermissionError,
        Self::ConfigError,
        Self::Interrupted,
    ];

    /// Numeric process exit code for this variant.
    pub fn code(self) -> i32 {
        match self {
            Self::Success => EXIT_SUCCESS,
            Self::GeneralError => EXIT_GENERAL_ERROR,
            Self::UsageError => EXIT_USAGE_ERROR,
            Self::DataError => EXIT_DATA_ERROR,
            Self::InputError => EXIT_INPUT_ERROR,
            Self::Unavailable => EXIT_UNAVAILABLE,
            Self::SoftwareError => EXIT_SOFTWARE_ERROR,
            Self::TemporaryFailure => EXIT_TEMPORARY_FAILURE,
            Self::PermissionError => EXIT_PERMISSION_ERROR,
            Self::ConfigError => EXIT_CONFIG_ERROR,
            Self::Interrupted => EXIT_INTERRUPTED,
        }
    }

    /// Stable machine-readable name, suitable for logs and `--json`
    /// output. Names use lowercase snake case and never change.
    pub fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::GeneralError => "general_error",
            Self::UsageError => "usage_error",
            Self::DataError => "data_error",
            Self::InputError => "input_error",
            Self::Unavailable => "unavailable",
            Self::SoftwareError => "software_error",
            Self::TemporaryFailure => "temporary_failure",
            Self::PermissionError => "permission_error",
            Self::ConfigError => "config_error",
            Self::Interrupted => "interrupted",
        }
    }

    /// Short human-readable explanation of what the code means.
    pub fn description(self) -> &'static str {
        match self {
            Self::Success => "completed successfully",
            Self::GeneralError => "general failure",
            Self::UsageError => "invalid command line usage",
            Self::DataError => "invalid or malformed input data",
            Self::InputError => "required input is missing",
            Self::Unavailable => "a required service is unavailable",
            Self::SoftwareError => "internal software error",
            Self::TemporaryFailure => "temporary failure; retry may succeed",
            Self::PermissionError => "insufficient permission",
            Self::ConfigError => "configuration error",
            Self::Interrupted => "interrupted by the user",
        }
    }

    /// Broad category this code belongs to.
    pub fn category(self) -> ExitCategory {
        match self {
            Self::Success => ExitCategory::Success,
            Self::UsageError
            | Self::DataError
            | Self::InputError
            | Self::PermissionError
            | Self::ConfigError => ExitCategory::User,
            Self::Unavailable | Self::TemporaryFailure => ExitCategory::Transient,
            Self::GeneralError | Self::SoftwareError | Self::Interrupted => ExitCategory::System,
        }
    }

    /// Whether this code reports successful completion.
    pub fn is_success(self) -> bool {
        self.code() == EXIT_SUCCESS
    }

    /// Whether retrying the same command unchanged may succeed.
    ///
    /// Only transient failures qualify. Usage, configuration, data, and
    /// permission errors need a change first, and an interruption was a
    /// deliberate user action.
    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Unavailable | Self::TemporaryFailure)
    }

    /// Looks up the variant for a numeric code, if the CLI defines one.
    ///
    /// Unknown codes (including negative values) return `None` rather
    /// than being coerced, so foreign exit codes stay distinguishable.
    pub fn from_code(code: i32) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|variant| variant.code() == code)
    }

    /// Converts to [`std::process::ExitCode`] for returning from `main`.
    ///
    /// Every defined code fits in a `u8`; the fallback only guards
    /// against a future variant being added with an out-of-range value.
    pub fn to_process_exit_code(self) -> std::process::ExitCode {
        match u8::try_from(self.code()) {
            Ok(byte) => std::process::ExitCode::from(byte),
            Err(_) => std::process::ExitCode::FAILURE,
        }
    }
}

impl fmt::Display for CliExitCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name(), self.code())
    }
}

impl From<CliExitCode> for i32 {
    fn from(exit_code: CliExitCode) -> Self {
        exit_code.code()
    }
}

/// Classification of a CLI failure, independent of numeric codes.
///
/// Command implementations classify their errors with this enum and let
/// [`CliErrorKind::exit_code`] pick the process code, which keeps the
/// numeric mapping in exactly one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliErrorKind {
    /// Unclassified failure.
    General,
    /// Invalid command line usage.
    Usage,
    /// Invalid or malformed input data.
    InvalidData,
    /// Required input is missing.
    MissingInput,
    /// A required service is unavailable.
    Unavailable,
    /// Internal software error; this indicates a bug.
    Internal,
    /// Transient failure, such as a network timeout.
    Temporary,
    /// Insufficient permission.
    Permission,
    /// Configuration problem.
    Config,
    /// The user interrupted the program.
    Interrupted,
}

impl CliErrorKind {
    /// Every error kind, in the order of their exit codes.
    pub const ALL: &'static [Self] = &[
        Self::General,
        Self::Usage,
        Self::InvalidData,
        Self::MissingInput,
        Self::Unavailable,
        Self::Internal,
        Self::Temporary,
        Self::Permission,
        Self::Config,
        Self::Interrupted,
    ];

    /// Exit code the process should terminate with for this error kind.
    pub fn exit_code(self) -> CliExitCode {
        match self {
            Self::General => CliExitCode::GeneralError,
            Self::Usage => CliExitCode::UsageError,
            Self::InvalidData => CliExitCode::DataError,
            Self::MissingInput => CliExitCode::InputError,
            Self::Unavailable => CliExitCode::Unavailable,
            Self::Internal => CliExitCode::SoftwareError,
            Self::Temporary => CliExitCode::TemporaryFailure,
            Self::Permission => CliExitCode::PermissionError,
            Self::Config => CliExitCode::ConfigError,
            Self::Interrupted => CliExitCode::Interrupted,
        }
    }

    /// Stable machine-readable name of the error kind.
    pub fn name(self) -> &'static str {
        self.exit_code().name()
    }
}

impl From<CliErrorKind> for CliExitCode {
    fn from(kind: CliErrorKind) -> Self {
        kind.exit_code()
    }
}

/// Whether a numeric code reports success.
pub fn is_success_code(code: i32) -> bool {
    code == EXIT_SUCCESS
}

/// Whether a numeric code is one the CLI defines.
pub fn is_known_code(code: i32) -> bool {
    CliExitCode::from_code(code).is_some()
}

/// Human-readable description for a numeric code, if it is known.
pub fn describe_code(code: i32) -> Option<&'static str> {
    CliExitCode::from_code(code).map(CliExitCode::description)
}

/// Maps an error name to its exit code.
///
/// Matching is case-insensitive and ignores surrounding whitespace and
/// `-` versus `_` separators, so `config-error`, `Config_Error`, and
/// ` config error ` style inputs from scripts still resolve. A small
/// set of aliases (`network`, `timeout`, `not_found`, `cancelled`) is
/// accepted. Empty or unrecognised names return `None`.
pub fn exit_code_for_error_name(name: &str) -> Option<CliExitCode> {
    let normalized: String = name
        .trim()
        .chars()
        .map(|ch| match ch {
            '-' | ' ' => '_',
            other => other.to_ascii_lowercase(),
        })
        .collect();
    let exit_code = match normalized.as_str() {
        "" => return None,
        "success" | "ok" => CliExitCode::Success,
        "general" | "general_error" | "error" | "failure" => CliExitCode::GeneralError,
        "usage" | "usage_error" | "invalid_argument" | "bad_argument" => CliExitCode::UsageError,
        "data" | "data_error" | "invalid_data" | "parse_error" => CliExitCode::DataError,
        "input" | "input_error" | "missing_input" | "not_found" | "no_input" => {
            CliExitCode::InputError
        }
        "unavailable" | "service_unavailable" => CliExitCode::Unavailable,
        "software" | "software_error" | "internal" | "internal_error" | "bug" => {
            CliExitCode::SoftwareError
        }
        "temporary" | "temporary_failure" | "tempfail" | "network" | "network_error"
        | "timeout" => CliExitCode::TemporaryFailure,
        "permission" | "permission_error" | "forbidden" | "not_permitted" => {
            CliExitCode::PermissionError
        }
        "config" | "config_error" | "configuration" | "configuration_error" => {
            CliExitCode::ConfigError
        }
        "interrupted" | "interrupt" | "cancelled" | "canceled" | "sigint" => {
            CliExitCode::Interrupted
        }
        _ => return None,
    };
    Some(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_enum_codes() {
        assert_eq!(CliExitCode::Success.code(), EXIT_SUCCESS);
        assert_eq!(CliExitCode::GeneralError.code(), EXIT_GENERAL_ERROR);
        assert_eq!(CliExitCode::UsageError.code(), EXIT_USAGE_ERROR);
        assert_eq!(CliExitCode::DataError.code(), EXIT_DATA_ERROR);
        assert_eq!(CliExitCode::InputError.code(), EXIT_INPUT_ERROR);
        assert_eq!(CliExitCode::Unavailable.code(), EXIT_UNAVAILABLE);
        assert_eq!(CliExitCode::SoftwareError.code(), EXIT_SOFTWARE_ERROR);
        assert_eq!(CliExitCode::TemporaryFailure.code(), EXIT_TEMPORARY_FAILURE);
        assert_eq!(CliExitCode::PermissionError.code(), EXIT_PERMISSION_ERROR);
        assert_eq!(CliExitCode::ConfigError.code(), EXIT_CONFIG_ERROR);
        assert_eq!(CliExitCode::Interrupted.code(), EXIT_INTERRUPTED);
    }

    #[test]
    fn all_codes_are_unique_sorted_and_round_trip() {
        let mut previous: Option<i32> = None;
        for variant in CliExitCode::ALL {
            let code = variant.code();
            if let Some(prev) = previous {
                assert!(code > prev, "codes must ascend without duplicates");
            }
            previous = Some(code);
            assert_eq!(CliExitCode::from_code(code), Some(*variant));
            assert!(is_known_code(code));
            assert!(!variant.name().is_empty());
            assert!(!variant.description().is_empty());
        }
        assert_eq!(CliExitCode::ALL.len(), 11);
    }

    #[test]
    fn unknown_codes_are_rejected_without_panicking() {
        for code in [-1, 3, 42, 64, 129, 255, i32::MIN, i32::MAX] {
            assert_eq!(CliExitCode::from_code(code), None);
            assert!(!is_known_code(code));
            assert_eq!(describe_code(code), None);
        }
        assert!(is_success_code(EXIT_SUCCESS));
        assert!(!is_success_code(EXIT_GENERAL_ERROR));
        assert_eq!(
            describe_code(EXIT_CONFIG_ERROR),
            Some("configuration error")
        );
    }

    #[test]
    fn error_kinds_map_to_expected_codes() {
        assert_eq!(CliErrorKind::Usage.exit_code().code(), EXIT_USAGE_ERROR);
        assert_eq!(CliErrorKind::Config.exit_code().code(), EXIT_CONFIG_ERROR);
        assert_eq!(
            CliErrorKind::Temporary.exit_code().code(),
            EXIT_TEMPORARY_FAILURE
        );
        assert_eq!(
            CliExitCode::from(CliErrorKind::Interrupted),
            CliExitCode::Interrupted
        );
        for kind in CliErrorKind::ALL {
            assert!(!kind.exit_code().is_success());
            assert_eq!(kind.name(), kind.exit_code().name());
        }
    }

    #[test]
    fn retryable_and_category_classification() {
        assert!(CliExitCode::Success.is_success());
        assert!(!CliExitCode::Success.is_retryable());
        assert!(CliExitCode::TemporaryFailure.is_retryable());
        assert!(CliExitCode::Unavailable.is_retryable());
        assert!(!CliExitCode::UsageError.is_retryable());
        assert!(!CliExitCode::Interrupted.is_retryable());
        assert_eq!(CliExitCode::Success.category(), ExitCategory::Success);
        assert_eq!(CliExitCode::ConfigError.category(), ExitCategory::User);
        assert_eq!(
            CliExitCode::TemporaryFailure.category(),
            ExitCategory::Transient
        );
        assert_eq!(CliExitCode::SoftwareError.category(), ExitCategory::System);
        assert_eq!(ExitCategory::Transient.name(), "transient");
    }

    #[test]
    fn error_names_resolve_with_aliases_and_normalisation() {
        assert_eq!(
            exit_code_for_error_name("config_error"),
            Some(CliExitCode::ConfigError)
        );
        assert_eq!(
            exit_code_for_error_name("  Config-Error "),
            Some(CliExitCode::ConfigError)
        );
        assert_eq!(
            exit_code_for_error_name("network"),
            Some(CliExitCode::TemporaryFailure)
        );
        assert_eq!(
            exit_code_for_error_name("not found"),
            Some(CliExitCode::InputError)
        );
        assert_eq!(
            exit_code_for_error_name("cancelled"),
            Some(CliExitCode::Interrupted)
        );
        assert_eq!(exit_code_for_error_name(""), None);
        assert_eq!(exit_code_for_error_name("   "), None);
        assert_eq!(exit_code_for_error_name("nonsense"), None);
        for variant in CliExitCode::ALL {
            assert_eq!(exit_code_for_error_name(variant.name()), Some(*variant));
        }
    }

    #[test]
    fn display_and_process_conversion_are_stable() {
        assert_eq!(CliExitCode::UsageError.to_string(), "usage_error (2)");
        assert_eq!(i32::from(CliExitCode::Interrupted), 130);
        // Process exit codes are opaque; converting must not panic for
        // any defined variant, including the largest code (130).
        for variant in CliExitCode::ALL {
            let _process_code = variant.to_process_exit_code();
        }
    }
}
