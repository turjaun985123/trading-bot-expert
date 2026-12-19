//! Recorded-dataset default path resolution and guards.
//!
//! The recorded BTCUSDT 15m dataset (Sep-Nov 2026, 8736 candles, from the
//! data.binance.vision public archive) is integrated by the coordinator as
//! `data/btcusdt_15m_recorded.csv` relative to the repository root. This
//! module resolves that default location from common starting points
//! (repository root, a crate directory, or an arbitrary working directory)
//! and validates candidate paths before any reader opens them.
//!
//! Guards are deliberately strict: the file name must match exactly, the
//! extension must be `.csv`, parent-directory traversal components are
//! rejected, and only the recorded dataset is accepted — synthetic fixture
//! files and live/testnet endpoint names are refused so a backtest can
//! never silently run on the wrong input. Resolution is pure path logic:
//! no file system access, no network, no keys, no orders. Existence checks
//! are left to the caller, which owns I/O and error reporting.

use std::path::{Component, Path, PathBuf};

/// Directory (relative to the repository root) holding recorded datasets.
pub const RECORDED_DATA_DIR: &str = "data";

/// Exact file name of the recorded BTCUSDT 15m dataset.
pub const RECORDED_DATASET_FILE: &str = "btcusdt_15m_recorded.csv";

/// Expected number of candles in the recorded dataset (Sep-Nov 2026, 15m).
pub const RECORDED_CANDLE_COUNT: usize = 8736;

/// Why a candidate recorded-dataset path was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatasetPathError {
    /// The path was empty.
    Empty,
    /// A `..` component would escape the intended directory.
    ParentTraversal,
    /// The final component is not the recorded dataset file name.
    WrongFileName,
    /// The extension is not `.csv`.
    WrongExtension,
    /// The name marks the file as a synthetic fixture, not recorded data.
    SyntheticFixture,
    /// The name references a live/testnet endpoint rather than a dataset.
    EndpointName,
}

impl DatasetPathError {
    /// Stable, human-readable description of the rejection.
    pub fn message(self) -> &'static str {
        match self {
            DatasetPathError::Empty => "dataset path is empty",
            DatasetPathError::ParentTraversal => {
                "dataset path must not contain parent-directory traversal"
            }
            DatasetPathError::WrongFileName => {
                "dataset file name must be btcusdt_15m_recorded.csv"
            }
            DatasetPathError::WrongExtension => "dataset file must use the .csv extension",
            DatasetPathError::SyntheticFixture => {
                "synthetic fixture files are not recorded data"
            }
            DatasetPathError::EndpointName => {
                "dataset path must not reference a live or testnet endpoint"
            }
        }
    }
}

impl std::fmt::Display for DatasetPathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for DatasetPathError {}

/// Default recorded-dataset path relative to the repository root:
/// `data/btcusdt_15m_recorded.csv`.
pub fn default_relative_path() -> PathBuf {
    Path::new(RECORDED_DATA_DIR).join(RECORDED_DATASET_FILE)
}

/// Resolve the default dataset path under an explicit repository root.
pub fn resolve_from_repo_root(repo_root: &Path) -> PathBuf {
    repo_root.join(default_relative_path())
}

/// Resolve the default dataset path from a crate directory such as
/// `<repo>/crates/store`: walks up two levels to the repository root.
/// Returns `None` if the crate directory has fewer than two ancestors.
pub fn resolve_from_crate_dir(crate_dir: &Path) -> Option<PathBuf> {
    let repo_root = crate_dir.parent()?.parent()?;
    Some(resolve_from_repo_root(repo_root))
}

/// Candidate default locations to probe, in order, given a working
/// directory that may be the repository root, a crate directory, or a
/// directory inside `data/`. Duplicates are removed, order is preserved.
/// Probing (existence checks) is the caller's job; this only enumerates.
pub fn candidate_paths(working_dir: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![resolve_from_repo_root(working_dir)];
    if let Some(from_crate) = resolve_from_crate_dir(working_dir) {
        candidates.push(from_crate);
    }
    // Already inside `data/`: the file sits directly in the working dir.
    candidates.push(working_dir.join(RECORDED_DATASET_FILE));
    candidates.dedup();
    candidates
}

/// Validate a candidate path as the recorded dataset. Checks, in order:
/// non-empty, no parent traversal, no endpoint names, not a synthetic
/// fixture, `.csv` extension, and the exact recorded file name.
pub fn validate_dataset_path(path: &Path) -> Result<(), DatasetPathError> {
    if path.as_os_str().is_empty() {
        return Err(DatasetPathError::Empty);
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(DatasetPathError::ParentTraversal);
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(DatasetPathError::WrongFileName)?;
    let lower = file_name.to_ascii_lowercase();
    if lower.contains("testnet") || lower.contains("live") || lower.contains("api.") {
        return Err(DatasetPathError::EndpointName);
    }
    if lower.contains("synthetic") || lower.contains("fixture") {
        return Err(DatasetPathError::SyntheticFixture);
    }
    if path.extension().and_then(|ext| ext.to_str()) != Some("csv") {
        return Err(DatasetPathError::WrongExtension);
    }
    if file_name != RECORDED_DATASET_FILE {
        return Err(DatasetPathError::WrongFileName);
    }
    Ok(())
}

/// True when `path` passes [`validate_dataset_path`].
pub fn is_recorded_dataset_path(path: &Path) -> bool {
    validate_dataset_path(path).is_ok()
}

/// Validate an explicit override path (e.g. from a CLI flag). Overrides
/// must still name the recorded dataset exactly; only the directory may
/// differ from the default, so results stay comparable across runs.
pub fn validate_override_path(path: &Path) -> Result<PathBuf, DatasetPathError> {
    validate_dataset_path(path)?;
    Ok(path.to_path_buf())
}

/// Pick the first candidate that both validates and satisfies `exists`.
/// The existence predicate is injected so this stays pure and testable;
/// production callers pass a `Path::is_file` check.
pub fn first_existing_candidate<F>(candidates: &[PathBuf], exists: F) -> Option<PathBuf>
where
    F: Fn(&Path) -> bool,
{
    candidates
        .iter()
        .find(|candidate| is_recorded_dataset_path(candidate) && exists(candidate))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_relative_path_is_data_dir_plus_recorded_file() {
        assert_eq!(
            default_relative_path(),
            PathBuf::from("data").join("btcusdt_15m_recorded.csv"),
        );
        assert_eq!(RECORDED_CANDLE_COUNT, 8736);
    }

    #[test]
    fn resolve_from_repo_root_appends_default() {
        let resolved = resolve_from_repo_root(Path::new("/repo"));
        assert_eq!(
            resolved,
            PathBuf::from("/repo/data/btcusdt_15m_recorded.csv"),
        );
    }

    #[test]
    fn resolve_from_crate_dir_walks_up_two_levels() {
        let resolved = resolve_from_crate_dir(Path::new("/repo/crates/store"));
        assert_eq!(
            resolved,
            Some(PathBuf::from("/repo/data/btcusdt_15m_recorded.csv")),
        );
        assert_eq!(resolve_from_crate_dir(Path::new("/")), None);
    }

    #[test]
    fn candidate_paths_cover_root_crate_and_data_dir() {
        let candidates = candidate_paths(Path::new("/repo/crates/store"));
        assert_eq!(
            candidates,
            vec![
                PathBuf::from("/repo/crates/store/data/btcusdt_15m_recorded.csv"),
                PathBuf::from("/repo/data/btcusdt_15m_recorded.csv"),
                PathBuf::from("/repo/crates/store/btcusdt_15m_recorded.csv"),
            ],
        );
        for candidate in &candidates {
            assert!(is_recorded_dataset_path(candidate));
        }
    }

    #[test]
    fn validate_accepts_recorded_dataset_anywhere() {
        assert!(validate_dataset_path(&default_relative_path()).is_ok());
        assert!(validate_dataset_path(Path::new("/elsewhere/btcusdt_15m_recorded.csv")).is_ok());
    }

    #[test]
    fn validate_rejects_empty_and_traversal() {
        assert_eq!(
            validate_dataset_path(Path::new("")),
            Err(DatasetPathError::Empty),
        );
        assert_eq!(
            validate_dataset_path(Path::new("../data/btcusdt_15m_recorded.csv")),
            Err(DatasetPathError::ParentTraversal),
        );
    }

    #[test]
    fn validate_rejects_wrong_name_and_extension() {
        assert_eq!(
            validate_dataset_path(Path::new("data/ethusdt_15m_recorded.csv")),
            Err(DatasetPathError::WrongFileName),
        );
        assert_eq!(
            validate_dataset_path(Path::new("data/btcusdt_15m_recorded.json")),
            Err(DatasetPathError::WrongExtension),
        );
    }

    #[test]
    fn validate_rejects_synthetic_and_endpoint_names() {
        assert_eq!(
            validate_dataset_path(Path::new("data/btcusdt_15m_synthetic_fixture.csv")),
            Err(DatasetPathError::SyntheticFixture),
        );
        assert_eq!(
            validate_dataset_path(Path::new("data/testnet_btcusdt_15m_recorded.csv")),
            Err(DatasetPathError::EndpointName),
        );
    }

    #[test]
    fn override_must_still_name_recorded_dataset() {
        let ok = validate_override_path(Path::new("/mnt/data/btcusdt_15m_recorded.csv"));
        assert_eq!(
            ok,
            Ok(PathBuf::from("/mnt/data/btcusdt_15m_recorded.csv")),
        );
        assert!(validate_override_path(Path::new("/mnt/data/other.csv")).is_err());
    }

    #[test]
    fn first_existing_candidate_skips_missing_and_invalid() {
        let candidates = vec![
            PathBuf::from("/repo/data/other.csv"),
            PathBuf::from("/repo/data/btcusdt_15m_recorded.csv"),
            PathBuf::from("/repo/btcusdt_15m_recorded.csv"),
        ];
        let picked = first_existing_candidate(&candidates, |path| {
            path != Path::new("/repo/data/btcusdt_15m_recorded.csv")
        });
        assert_eq!(
            picked,
            Some(PathBuf::from("/repo/btcusdt_15m_recorded.csv")),
        );
        assert_eq!(first_existing_candidate(&candidates, |_| false), None);
    }

    #[test]
    fn error_messages_are_stable_and_nonempty() {
        let errors = [
            DatasetPathError::Empty,
            DatasetPathError::ParentTraversal,
            DatasetPathError::WrongFileName,
            DatasetPathError::WrongExtension,
            DatasetPathError::SyntheticFixture,
            DatasetPathError::EndpointName,
        ];
        for error in errors {
            assert!(!error.message().is_empty());
            assert_eq!(error.to_string(), error.message());
        }
    }
}
