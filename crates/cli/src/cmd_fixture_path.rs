//! Default fixture path resolution and existence hint text (pure logic).
//!
//! Step 3 of Trading Bot Expert replays a BTCUSDT 15m MA-crossover
//! (fast 9 / slow 21) strategy against a fixture file. That fixture is
//! synthetic and testnet-shaped, and it is labelled as such everywhere it
//! is mentioned: a live fetch from the build VM returned HTTP 451, so CI
//! must not depend on the live network and instead runs offline from the
//! committed fixture. Binance Spot testnet is the only venue this project
//! targets; no API keys are needed to read a local fixture, and this
//! module performs no network or file I/O at all.
//!
//! The caller owns every real filesystem check. It passes the explicit
//! `--fixture` value (if any), the environment value (if any), candidate
//! base directories, and either a probe closure or a list of paths it has
//! already confirmed to exist. This module only decides which path wins,
//! in which order candidates are tried, and what hint text to show when
//! the chosen fixture is missing.
//!
//! Resolution policy, in priority order:
//!
//! 1. An explicit `--fixture PATH` always wins and never silently falls
//!    back to the default, even when it does not exist. Substituting a
//!    different file than the one the user named would hide a typo and
//!    replay the wrong data.
//! 2. A non-empty environment value wins next, with the same
//!    no-silent-fallback rule.
//! 3. Otherwise the default relative path is tried first, then the
//!    default path under each supplied base directory, in order. The
//!    first existing candidate wins; if none exists, the default
//!    relative path is reported together with every path that was tried.

/// Directory, relative to the repository root, holding the fixture.
pub const DEFAULT_FIXTURE_DIR: &str = "parity";

/// File name of the default synthetic BTCUSDT 15m fixture.
pub const DEFAULT_FIXTURE_FILE_NAME: &str = "btcusdt_15m_fixture.json";

/// Default fixture path, relative to the repository root.
///
/// Running the CLI from the repository root makes this path resolve
/// without any flag, which is also how CI invokes it.
pub const DEFAULT_FIXTURE_PATH: &str = "parity/btcusdt_15m_fixture.json";

/// CLI flag that overrides the fixture path explicitly.
pub const FIXTURE_CLI_FLAG: &str = "--fixture";

/// Environment variable that overrides the fixture path when no flag is
/// given. The caller reads the environment; this module only names it.
pub const FIXTURE_ENV_VAR: &str = "TBE_FIXTURE_PATH";

/// Honesty label printed wherever the fixture is mentioned.
pub const FIXTURE_LABEL: &str = "synthetic-testnet-shaped";

/// Symbol the default fixture describes (owner gate for Step 3).
pub const FIXTURE_SYMBOL: &str = "BTCUSDT";

/// Candle interval the default fixture describes (owner gate for Step 3).
pub const FIXTURE_INTERVAL: &str = "15m";

/// Maximum number of characters of a user-supplied path echoed in hints.
pub const MAX_DISPLAY_PATH_CHARS: usize = 160;

/// Where a resolved fixture path came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PathSource {
    /// Passed explicitly with `--fixture PATH`.
    Explicit,
    /// Taken from the fixture environment variable.
    Environment,
    /// The built-in default, relative to the working directory.
    #[default]
    DefaultRelative,
    /// The built-in default joined under a supplied base directory.
    DefaultUnderBase,
}

impl PathSource {
    /// Stable machine-readable name, safe for `key=value` status lines.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Environment => "environment",
            Self::DefaultRelative => "default-relative",
            Self::DefaultUnderBase => "default-under-base",
        }
    }

    /// Short human-readable description for hint text.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Explicit => "the --fixture flag",
            Self::Environment => "the fixture environment variable",
            Self::DefaultRelative => "the default relative path",
            Self::DefaultUnderBase => "the default path under a base directory",
        }
    }

    /// True when the user named this path, directly or via environment.
    pub fn is_user_supplied(&self) -> bool {
        matches!(self, Self::Explicit | Self::Environment)
    }

    /// True when resolution may fall through to the next candidate.
    ///
    /// User-supplied paths never fall back silently; only the built-in
    /// default candidates are searched in order.
    pub fn allows_fallback(&self) -> bool {
        !self.is_user_supplied()
    }
}

/// What is known about a fixture path's existence.
///
/// The caller performs the actual check; this type only carries the
/// result so hint text can be chosen without touching the filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FixtureExistence {
    /// Nobody has checked yet.
    #[default]
    Unknown,
    /// The caller confirmed the path exists.
    Present,
    /// The caller confirmed the path does not exist.
    Missing,
}

impl FixtureExistence {
    /// Builds an existence value from an optional probe result.
    pub fn from_option(value: Option<bool>) -> Self {
        match value {
            Some(true) => Self::Present,
            Some(false) => Self::Missing,
            None => Self::Unknown,
        }
    }

    /// Stable machine-readable name, safe for `key=value` status lines.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Present => "present",
            Self::Missing => "missing",
        }
    }

    /// True only when the path is confirmed to exist.
    pub fn is_present(&self) -> bool {
        matches!(self, Self::Present)
    }

    /// True when a missing-fixture hint should be shown.
    pub fn needs_hint(&self) -> bool {
        matches!(self, Self::Missing)
    }
}

/// One fixture path that resolution may try, in priority order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixtureCandidate {
    /// Normalized candidate path.
    pub path: String,
    /// Where this candidate came from.
    pub source: PathSource,
    /// Probe result when known; `None` means not checked yet.
    pub exists: Option<bool>,
}

impl FixtureCandidate {
    /// Creates a candidate whose existence has not been checked yet.
    pub fn new(path: impl Into<String>, source: PathSource) -> Self {
        Self {
            path: path.into(),
            source,
            exists: None,
        }
    }

    /// Records a probe result for this candidate.
    pub fn with_existence(mut self, exists: bool) -> Self {
        self.exists = Some(exists);
        self
    }

    /// Existence as a [`FixtureExistence`] value.
    pub fn existence(&self) -> FixtureExistence {
        FixtureExistence::from_option(self.exists)
    }

    /// True only when this candidate is confirmed to exist.
    pub fn is_known_present(&self) -> bool {
        self.existence().is_present()
    }

    /// True only when this candidate is confirmed missing.
    pub fn is_known_missing(&self) -> bool {
        self.existence().needs_hint()
    }
}

/// The outcome of fixture path resolution.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixtureResolution {
    /// The winning path, or the path to report when nothing exists.
    pub path: String,
    /// Where the winning path came from.
    pub source: PathSource,
    /// Whether the caller-supplied probe found the winning path.
    pub exists: bool,
    /// Every candidate path that was probed, in the order tried.
    pub tried: Vec<String>,
}

impl FixtureResolution {
    /// Creates a resolution from its parts.
    pub fn new(
        path: impl Into<String>,
        source: PathSource,
        exists: bool,
        tried: Vec<String>,
    ) -> Self {
        Self {
            path: path.into(),
            source,
            exists,
            tried,
        }
    }

    /// True when the resolved fixture is confirmed present.
    pub fn is_present(&self) -> bool {
        self.exists
    }

    /// True when the resolved fixture is confirmed missing.
    pub fn is_missing(&self) -> bool {
        !self.exists
    }

    /// Existence as a [`FixtureExistence`] value.
    pub fn existence(&self) -> FixtureExistence {
        FixtureExistence::from_option(Some(self.exists))
    }

    /// Number of candidate paths that were probed.
    pub fn tried_count(&self) -> usize {
        self.tried.len()
    }

    /// One-line `key=value` status, including the synthetic label.
    pub fn status_line(&self) -> String {
        let display = sanitize_for_display(&self.path, MAX_DISPLAY_PATH_CHARS);
        format!(
            "fixture={display} source={} exists={} label={FIXTURE_LABEL} \
             symbol={FIXTURE_SYMBOL} interval={FIXTURE_INTERVAL}",
            self.source.as_str(),
            self.exists
        )
    }

    /// Missing-fixture hint, or `None` when the fixture is present.
    pub fn missing_hint(&self) -> Option<String> {
        if self.exists {
            None
        } else {
            Some(self.existence_hint())
        }
    }

    /// Hint text for either outcome: a found line, or the full
    /// missing-fixture guidance including every path that was tried.
    pub fn existence_hint(&self) -> String {
        if self.exists {
            let display = sanitize_for_display(&self.path, MAX_DISPLAY_PATH_CHARS);
            return format!(
                "fixture found: {display} (from {}; {FIXTURE_LABEL} \
                 {FIXTURE_SYMBOL} {FIXTURE_INTERVAL})",
                self.source.label()
            );
        }
        let mut hint = missing_fixture_hint(&self.path, self.source);
        if self.tried.len() > 1 {
            let tried: Vec<String> = self
                .tried
                .iter()
                .map(|path| sanitize_for_display(path, MAX_DISPLAY_PATH_CHARS))
                .collect();
            hint.push_str(&format!("\nTried: {}", tried.join(", ")));
        }
        hint
    }
}

/// Inputs to fixture path resolution, gathered by the caller.
///
/// The caller reads flags and the environment itself; this struct only
/// carries the values so resolution stays pure and testable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixturePathRequest {
    /// Value of `--fixture PATH`, when the user passed it.
    pub explicit: Option<String>,
    /// Value of the fixture environment variable, when set.
    pub env_value: Option<String>,
    /// Base directories under which the default path is also tried.
    pub base_dirs: Vec<String>,
}

impl FixturePathRequest {
    /// Creates an empty request: no flag, no environment, no bases.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the explicit `--fixture` value.
    pub fn with_explicit(mut self, path: impl Into<String>) -> Self {
        self.explicit = Some(path.into());
        self
    }

    /// Sets the environment value.
    pub fn with_env_value(mut self, path: impl Into<String>) -> Self {
        self.env_value = Some(path.into());
        self
    }

    /// Adds one base directory to search under for the default path.
    pub fn with_base_dir(mut self, base_dir: impl Into<String>) -> Self {
        self.base_dirs.push(base_dir.into());
        self
    }

    /// Adds several base directories, preserving their order.
    pub fn with_base_dirs(mut self, base_dirs: &[&str]) -> Self {
        for base_dir in base_dirs {
            self.base_dirs.push((*base_dir).to_string());
        }
        self
    }

    /// Candidate paths for this request, in the order they are tried.
    pub fn candidates(&self) -> Vec<FixtureCandidate> {
        let bases: Vec<&str> = self.base_dirs.iter().map(String::as_str).collect();
        candidate_paths(self.explicit.as_deref(), self.env_value.as_deref(), &bases)
    }

    /// Resolves using a caller-supplied existence probe.
    pub fn resolve_with_probe<F>(&self, probe: F) -> FixtureResolution
    where
        F: FnMut(&str) -> bool,
    {
        let bases: Vec<&str> = self.base_dirs.iter().map(String::as_str).collect();
        resolve_with_probe(
            self.explicit.as_deref(),
            self.env_value.as_deref(),
            &bases,
            probe,
        )
    }

    /// Resolves against paths the caller already confirmed to exist.
    pub fn resolve_from_existing(&self, existing: &[&str]) -> FixtureResolution {
        let bases: Vec<&str> = self.base_dirs.iter().map(String::as_str).collect();
        resolve_from_existing(
            self.explicit.as_deref(),
            self.env_value.as_deref(),
            &bases,
            existing,
        )
    }
}

/// A reason a path does not look like a usable fixture file path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    /// The path is empty or only whitespace.
    Empty,
    /// The path contains a control character (newline, escape, ...).
    ContainsControlCharacter,
    /// The path ends with a separator, so it names a directory.
    EndsWithSeparator,
    /// The path has no usable file name component.
    NoFileName,
    /// The file name does not end in `.json`.
    MissingJsonExtension,
}

impl PathProblem {
    /// Stable machine-readable name, safe for `key=value` status lines.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::ContainsControlCharacter => "contains-control-character",
            Self::EndsWithSeparator => "ends-with-separator",
            Self::NoFileName => "no-file-name",
            Self::MissingJsonExtension => "missing-json-extension",
        }
    }

    /// Short human-readable description for hint text.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Empty => "path is empty",
            Self::ContainsControlCharacter => "path contains a control character",
            Self::EndsWithSeparator => "path ends with a separator (a directory?)",
            Self::NoFileName => "path has no file name",
            Self::MissingJsonExtension => "fixture file name should end in .json",
        }
    }
}

/// The built-in default fixture path, relative to the repository root.
pub fn default_fixture_path() -> &'static str {
    DEFAULT_FIXTURE_PATH
}

/// The default fixture path joined under a base directory.
pub fn default_fixture_under(base_dir: &str) -> String {
    join_path(base_dir, DEFAULT_FIXTURE_PATH)
}

/// The default fixture path, optionally under a base directory.
///
/// An absent, empty, or whitespace-only base yields the plain default.
pub fn fixture_path_for(base_dir: Option<&str>) -> String {
    match base_dir {
        Some(base) if !base.trim().is_empty() => default_fixture_under(base),
        _ => DEFAULT_FIXTURE_PATH.to_string(),
    }
}

/// Removes one pair of matching surrounding single or double quotes.
///
/// Shells normally strip quotes before the CLI sees a value, but values
/// copied from documentation or config files often keep them.
pub fn strip_surrounding_quotes(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(inner) = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return inner.trim().to_string();
    }
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return inner.trim().to_string();
    }
    trimmed.to_string()
}

/// True when the path starts with a Windows drive prefix like `C:`.
pub fn has_drive_prefix(path: &str) -> bool {
    let bytes = path.trim().as_bytes();
    bytes.len() >= 2
        && bytes.first().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.get(1) == Some(&b':')
}

/// True when the path is absolute on POSIX or Windows.
///
/// Recognizes `/...`, `\...`, `C:/...`, and `C:\...`. A bare drive
/// prefix such as `C:fixture.json` is drive-relative, not absolute.
pub fn is_absolute_path(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    has_drive_prefix(trimmed)
        && bytes
            .get(2)
            .is_some_and(|byte| *byte == b'/' || *byte == b'\\')
}

/// Lexically normalizes a path without touching the filesystem.
///
/// Trims whitespace and surrounding quotes, converts backslashes to
/// forward slashes, collapses duplicate separators and `.` segments,
/// and resolves `..` segments where that is lexically possible.
/// Leading `..` segments of a relative path are preserved, `..` never
/// climbs above a root, and a path that reduces to nothing becomes
/// `.` (or the root itself). Empty input stays empty.
pub fn normalize_path(input: &str) -> String {
    let replaced = strip_surrounding_quotes(input).replace('\\', "/");
    if replaced.is_empty() {
        return String::new();
    }
    let (prefix, rest, absolute) = if let Some(stripped) = replaced.strip_prefix("//") {
        (
            "//".to_string(),
            stripped.trim_start_matches('/').to_string(),
            true,
        )
    } else if let Some(stripped) = replaced.strip_prefix('/') {
        ("/".to_string(), stripped.to_string(), true)
    } else if has_drive_prefix(&replaced) {
        let drive = replaced.get(..2).unwrap_or_default().to_string();
        let after = replaced.get(2..).unwrap_or_default();
        match after.strip_prefix('/') {
            Some(stripped) => (format!("{drive}/"), stripped.to_string(), true),
            None => (drive, after.to_string(), false),
        }
    } else {
        (String::new(), replaced, false)
    };
    let mut stack: Vec<&str> = Vec::new();
    for segment in rest.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                let top_is_name = matches!(stack.last(), Some(last) if *last != "..");
                let unc_server = prefix == "//" && stack.len() <= 1;
                if top_is_name && !unc_server {
                    let _ = stack.pop();
                } else if !absolute {
                    stack.push(segment);
                }
            }
            _ => stack.push(segment),
        }
    }
    if stack.is_empty() {
        if prefix.is_empty() {
            return ".".to_string();
        }
        return prefix;
    }
    format!("{prefix}{}", stack.join("/"))
}

/// Joins a relative path under a base directory, lexically.
///
/// An absolute (or drive-prefixed) `relative` wins outright. An empty
/// or `.` base yields the normalized relative path. `..` segments in
/// `relative` may climb out of `base`, exactly as the filesystem
/// would resolve them.
pub fn join_path(base: &str, relative: &str) -> String {
    let relative_normalized = normalize_path(relative);
    if relative_normalized.is_empty() {
        return normalize_path(base);
    }
    if is_absolute_path(&relative_normalized) || has_drive_prefix(&relative_normalized) {
        return relative_normalized;
    }
    let base_normalized = normalize_path(base);
    if base_normalized.is_empty() || base_normalized == "." {
        return relative_normalized;
    }
    if base_normalized.ends_with('/') {
        normalize_path(&format!("{base_normalized}{relative_normalized}"))
    } else {
        normalize_path(&format!("{base_normalized}/{relative_normalized}"))
    }
}

/// Expands a leading `~` using a caller-supplied home directory.
///
/// Pure: the caller reads the home directory itself. Without a usable
/// home value the path is returned normalized but unexpanded.
pub fn expand_tilde(path: &str, home: Option<&str>) -> String {
    let trimmed = strip_surrounding_quotes(path);
    let home = match home {
        Some(value) if !value.trim().is_empty() => value,
        _ => return normalize_path(&trimmed),
    };
    if trimmed == "~" {
        return normalize_path(home);
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        return join_path(home, rest);
    }
    normalize_path(&trimmed)
}

/// Final path component, when the path names a file at all.
pub fn fixture_file_name(path: &str) -> Option<&str> {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let name = trimmed.rsplit(['/', '\\']).next()?;
    if name.is_empty() || name == "." || name == ".." {
        None
    } else {
        Some(name)
    }
}

/// Parent directory of a path, or an empty string when there is none.
pub fn parent_dir(path: &str) -> String {
    let normalized = normalize_path(path);
    match normalized.rfind('/') {
        None => String::new(),
        Some(0) => "/".to_string(),
        Some(index) => match normalized.get(..index) {
            Some(parent) if parent.ends_with(':') => format!("{parent}/"),
            Some(parent) => parent.to_string(),
            None => String::new(),
        },
    }
}

/// True when the path names a `.json` file with a non-empty stem.
pub fn looks_like_fixture_path(path: &str) -> bool {
    match fixture_file_name(path) {
        Some(name) => {
            let lower = name.to_ascii_lowercase();
            lower.len() > ".json".len() && lower.ends_with(".json")
        }
        None => false,
    }
}

/// Every reason `path` does not look like a usable fixture path.
///
/// An empty result means the path is plausible; existence is a
/// separate question answered by the caller's probe.
pub fn validate_fixture_path(path: &str) -> Vec<PathProblem> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return vec![PathProblem::Empty];
    }
    let mut problems = Vec::new();
    if trimmed.chars().any(|ch| ch.is_control()) {
        problems.push(PathProblem::ContainsControlCharacter);
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') {
        problems.push(PathProblem::EndsWithSeparator);
    }
    if fixture_file_name(trimmed).is_none() {
        problems.push(PathProblem::NoFileName);
    }
    if !looks_like_fixture_path(trimmed) {
        problems.push(PathProblem::MissingJsonExtension);
    }
    problems
}

/// True when [`validate_fixture_path`] finds nothing wrong.
pub fn is_plausible_fixture_path(path: &str) -> bool {
    validate_fixture_path(path).is_empty()
}

/// Makes a user-supplied path safe to echo in terminal hint text.
///
/// Control characters (including escape sequences) become `?`, and
/// overlong paths are truncated with an ellipsis. `max_chars` counts
/// characters, not bytes, so multibyte text is never split.
pub fn sanitize_for_display(path: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let cleaned: String = path
        .chars()
        .map(|ch| if ch.is_control() { '?' } else { ch })
        .collect();
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    if max_chars <= 3 {
        return cleaned.chars().take(max_chars).collect();
    }
    let head: String = cleaned.chars().take(max_chars - 3).collect();
    format!("{head}...")
}

/// Appends a candidate unless an identical path is already present.
///
/// The first occurrence wins, so earlier (higher-priority) sources
/// keep their label when a later candidate duplicates their path.
pub fn push_unique_candidate(
    candidates: &mut Vec<FixtureCandidate>,
    path: String,
    source: PathSource,
) {
    if path.is_empty() {
        return;
    }
    if candidates.iter().any(|candidate| candidate.path == path) {
        return;
    }
    candidates.push(FixtureCandidate::new(path, source));
}

/// Candidate paths in the order resolution tries them.
///
/// A non-empty explicit value yields exactly one candidate, as does a
/// non-empty environment value: user-supplied paths never fall back.
/// Otherwise the default relative path comes first, followed by the
/// default under each base directory, deduplicated.
pub fn candidate_paths(
    explicit: Option<&str>,
    env_value: Option<&str>,
    base_dirs: &[&str],
) -> Vec<FixtureCandidate> {
    let mut candidates = Vec::new();
    let explicit_cleaned = explicit.map(normalize_path).unwrap_or_default();
    if !explicit_cleaned.is_empty() {
        push_unique_candidate(&mut candidates, explicit_cleaned, PathSource::Explicit);
        return candidates;
    }
    let env_cleaned = env_value.map(normalize_path).unwrap_or_default();
    if !env_cleaned.is_empty() {
        push_unique_candidate(&mut candidates, env_cleaned, PathSource::Environment);
        return candidates;
    }
    push_unique_candidate(
        &mut candidates,
        DEFAULT_FIXTURE_PATH.to_string(),
        PathSource::DefaultRelative,
    );
    for base_dir in base_dirs {
        if base_dir.trim().is_empty() {
            continue;
        }
        let joined = default_fixture_under(base_dir);
        push_unique_candidate(&mut candidates, joined, PathSource::DefaultUnderBase);
    }
    candidates
}

/// Default candidates only: the relative path plus one per base dir.
pub fn default_candidate_paths(base_dirs: &[&str]) -> Vec<FixtureCandidate> {
    candidate_paths(None, None, base_dirs)
}

/// Resolves the fixture path using a caller-supplied existence probe.
///
/// The probe is the only place filesystem knowledge enters; tests pass
/// a closure over a fixed set, and the CLI passes a real existence
/// check. When nothing exists, the first candidate (the explicit or
/// environment path, else the default relative path) is reported with
/// `exists == false` and every tried path recorded.
pub fn resolve_with_probe<F>(
    explicit: Option<&str>,
    env_value: Option<&str>,
    base_dirs: &[&str],
    mut probe: F,
) -> FixtureResolution
where
    F: FnMut(&str) -> bool,
{
    let candidates = candidate_paths(explicit, env_value, base_dirs);
    let fallback = candidates.first().cloned().unwrap_or_else(|| {
        FixtureCandidate::new(DEFAULT_FIXTURE_PATH, PathSource::DefaultRelative)
    });
    let mut tried = Vec::new();
    for candidate in candidates {
        tried.push(candidate.path.clone());
        if probe(&candidate.path) {
            return FixtureResolution::new(candidate.path, candidate.source, true, tried);
        }
    }
    FixtureResolution::new(fallback.path, fallback.source, false, tried)
}

/// Resolves against paths the caller already confirmed to exist.
///
/// Existing paths are normalized before comparison, so separator and
/// `.` segment differences do not cause false misses.
pub fn resolve_from_existing(
    explicit: Option<&str>,
    env_value: Option<&str>,
    base_dirs: &[&str],
    existing: &[&str],
) -> FixtureResolution {
    let normalized_existing: Vec<String> =
        existing.iter().map(|path| normalize_path(path)).collect();
    resolve_with_probe(explicit, env_value, base_dirs, |path| {
        normalized_existing.iter().any(|item| item.as_str() == path)
    })
}

/// Guidance shown when the resolved fixture does not exist.
///
/// The text always names the synthetic, testnet-shaped nature of the
/// fixture and the offline CI story, so a missing file never sends the
/// user hunting for API keys or a live endpoint.
pub fn missing_fixture_hint(path: &str, source: PathSource) -> String {
    let display = sanitize_for_display(path, MAX_DISPLAY_PATH_CHARS);
    let mut lines = vec![format!("fixture not found: {display}")];
    match source {
        PathSource::Explicit => {
            lines.push(format!(
                "The path came from {FIXTURE_CLI_FLAG}, so no default was \
                 substituted. Check the spelling, or pass a different \
                 {FIXTURE_CLI_FLAG} PATH."
            ));
        }
        PathSource::Environment => {
            lines.push(format!(
                "The path came from {FIXTURE_ENV_VAR}, so no default was \
                 substituted. Fix or unset {FIXTURE_ENV_VAR}, or pass \
                 {FIXTURE_CLI_FLAG} PATH."
            ));
        }
        PathSource::DefaultRelative | PathSource::DefaultUnderBase => {
            lines.push(format!(
                "Run from the repository root so {DEFAULT_FIXTURE_PATH} \
                 resolves, or pass {FIXTURE_CLI_FLAG} PATH."
            ));
        }
    }
    lines.push(format!(
        "Expected fixture: {FIXTURE_LABEL} {FIXTURE_SYMBOL} \
         {FIXTURE_INTERVAL} klines (synthetic data, not live market data)."
    ));
    lines.push("CI runs offline from this fixture; no API keys or network needed.".to_string());
    lines.join("\n")
}

/// Existence hint for a finished resolution, present or missing.
pub fn existence_hint(resolution: &FixtureResolution) -> String {
    resolution.existence_hint()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_path_matches_dir_and_file_name() {
        assert_eq!(default_fixture_path(), "parity/btcusdt_15m_fixture.json");
        assert_eq!(
            join_path(DEFAULT_FIXTURE_DIR, DEFAULT_FIXTURE_FILE_NAME),
            DEFAULT_FIXTURE_PATH
        );
        assert_eq!(fixture_path_for(None), DEFAULT_FIXTURE_PATH);
        assert_eq!(fixture_path_for(Some("  ")), DEFAULT_FIXTURE_PATH);
        assert_eq!(
            fixture_path_for(Some("repo")),
            "repo/parity/btcusdt_15m_fixture.json"
        );
        assert!(is_plausible_fixture_path(DEFAULT_FIXTURE_PATH));
    }

    #[test]
    fn normalize_collapses_separators_and_dot_segments() {
        assert_eq!(
            normalize_path("./parity//btcusdt_15m_fixture.json"),
            DEFAULT_FIXTURE_PATH
        );
        assert_eq!(normalize_path("a/b/../c.json"), "a/c.json");
        assert_eq!(normalize_path("../a/./b.json"), "../a/b.json");
        assert_eq!(normalize_path("/../a.json"), "/a.json");
        assert_eq!(normalize_path(""), "");
        assert_eq!(normalize_path("."), ".");
        assert_eq!(normalize_path("a/.."), ".");
        assert_eq!(
            normalize_path("\"parity/btcusdt_15m_fixture.json\""),
            DEFAULT_FIXTURE_PATH
        );
    }

    #[test]
    fn normalize_handles_windows_paths() {
        assert_eq!(
            normalize_path("C:\\repo\\parity\\btcusdt_15m_fixture.json"),
            "C:/repo/parity/btcusdt_15m_fixture.json"
        );
        assert!(is_absolute_path("C:\\repo\\fixture.json"));
        assert!(is_absolute_path("/repo/fixture.json"));
        assert!(!is_absolute_path("C:fixture.json"));
        assert!(!is_absolute_path(DEFAULT_FIXTURE_PATH));
        assert!(has_drive_prefix("d:/fixture.json"));
        assert!(!has_drive_prefix("parity/fixture.json"));
    }

    #[test]
    fn join_path_respects_absolute_and_dot_bases() {
        assert_eq!(join_path(".", DEFAULT_FIXTURE_PATH), DEFAULT_FIXTURE_PATH);
        assert_eq!(join_path("", DEFAULT_FIXTURE_PATH), DEFAULT_FIXTURE_PATH);
        assert_eq!(join_path("repo/", "parity/x.json"), "repo/parity/x.json");
        assert_eq!(join_path("repo", "/abs/x.json"), "/abs/x.json");
        assert_eq!(
            join_path("repo/sub", "../parity/x.json"),
            "repo/parity/x.json"
        );
        assert_eq!(join_path("repo", ""), "repo");
    }

    #[test]
    fn explicit_path_wins_and_never_falls_back() {
        let resolution = resolve_from_existing(
            Some("custom/my_fixture.json"),
            Some("env/fixture.json"),
            &["repo"],
            &[DEFAULT_FIXTURE_PATH, "repo/parity/btcusdt_15m_fixture.json"],
        );
        assert_eq!(resolution.path, "custom/my_fixture.json");
        assert_eq!(resolution.source, PathSource::Explicit);
        assert!(resolution.is_missing());
        assert_eq!(resolution.tried, vec!["custom/my_fixture.json"]);
        let hint = resolution.missing_hint().unwrap_or_default();
        assert!(hint.contains("no default was substituted"));
        assert!(hint.contains(FIXTURE_CLI_FLAG));
    }

    #[test]
    fn environment_wins_over_default_and_empty_values_are_ignored() {
        let from_env = resolve_from_existing(
            Some("   "),
            Some("env/fixture.json"),
            &[],
            &["env/fixture.json", DEFAULT_FIXTURE_PATH],
        );
        assert_eq!(from_env.path, "env/fixture.json");
        assert_eq!(from_env.source, PathSource::Environment);
        assert!(from_env.is_present());
        assert!(from_env.missing_hint().is_none());

        let from_default =
            resolve_from_existing(Some(""), Some("  "), &[], &[DEFAULT_FIXTURE_PATH]);
        assert_eq!(from_default.path, DEFAULT_FIXTURE_PATH);
        assert_eq!(from_default.source, PathSource::DefaultRelative);
        assert!(from_default.is_present());
    }

    #[test]
    fn default_search_tries_bases_in_order() {
        let resolution = resolve_from_existing(
            None,
            None,
            &["first", "second"],
            &["second/parity/btcusdt_15m_fixture.json"],
        );
        assert_eq!(resolution.path, "second/parity/btcusdt_15m_fixture.json");
        assert_eq!(resolution.source, PathSource::DefaultUnderBase);
        assert!(resolution.is_present());
        assert_eq!(resolution.tried_count(), 3);
        assert_eq!(
            resolution.tried.first().map(String::as_str),
            Some(DEFAULT_FIXTURE_PATH)
        );
    }

    #[test]
    fn missing_default_reports_default_and_every_tried_path() {
        let resolution = resolve_from_existing(None, None, &["repo"], &[]);
        assert_eq!(resolution.path, DEFAULT_FIXTURE_PATH);
        assert!(resolution.is_missing());
        assert_eq!(resolution.existence(), FixtureExistence::Missing);
        let hint = existence_hint(&resolution);
        assert!(hint.contains("fixture not found: parity/btcusdt_15m_fixture.json"));
        assert!(hint.contains("Run from the repository root"));
        assert!(hint.contains("synthetic-testnet-shaped BTCUSDT 15m"));
        assert!(hint.contains("no API keys"));
        assert!(hint.contains("Tried: parity/btcusdt_15m_fixture.json, repo/parity/"));
    }

    #[test]
    fn missing_environment_hint_names_the_variable() {
        let hint = missing_fixture_hint("env/gone.json", PathSource::Environment);
        assert!(hint.contains(FIXTURE_ENV_VAR));
        assert!(hint.contains("no default was substituted"));
        assert!(hint.contains("not live market data"));
    }

    #[test]
    fn candidates_deduplicate_duplicate_bases() {
        let candidates = default_candidate_paths(&[".", "repo", "repo", ""]);
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].path, DEFAULT_FIXTURE_PATH);
        assert_eq!(candidates[0].source, PathSource::DefaultRelative);
        assert_eq!(candidates[1].path, "repo/parity/btcusdt_15m_fixture.json");
        assert_eq!(candidates[1].source, PathSource::DefaultUnderBase);
        assert_eq!(candidates[1].existence(), FixtureExistence::Unknown);
        assert!(candidates[1]
            .clone()
            .with_existence(true)
            .is_known_present());
        assert!(candidates[1]
            .clone()
            .with_existence(false)
            .is_known_missing());
    }

    #[test]
    fn validation_flags_implausible_paths() {
        assert_eq!(validate_fixture_path("  "), vec![PathProblem::Empty]);
        assert!(validate_fixture_path("parity/").contains(&PathProblem::EndsWithSeparator));
        assert!(validate_fixture_path("..").contains(&PathProblem::NoFileName));
        let csv_problems = validate_fixture_path("parity/data.csv");
        assert!(csv_problems.contains(&PathProblem::MissingJsonExtension));
        let control_problems = validate_fixture_path("parity/bad\nname.json");
        assert!(control_problems.contains(&PathProblem::ContainsControlCharacter));
        assert!(!looks_like_fixture_path(".json"));
        assert!(looks_like_fixture_path("PARITY/FIXTURE.JSON"));
        assert_eq!(fixture_file_name("parity/x.json"), Some("x.json"));
        assert_eq!(fixture_file_name("parity/"), Some("parity"));
        assert_eq!(fixture_file_name(".."), None);
        assert_eq!(parent_dir(DEFAULT_FIXTURE_PATH), "parity");
        assert_eq!(parent_dir("x.json"), "");
        assert_eq!(parent_dir("/x.json"), "/");
    }

    #[test]
    fn display_sanitizing_and_tilde_expansion_are_safe() {
        assert_eq!(sanitize_for_display("a\u{1b}[31mb\nc", 80), "a?[31mb?c");
        assert_eq!(sanitize_for_display("abcdefghij", 7), "abcd...");
        assert_eq!(sanitize_for_display("abc", 0), "");
        assert_eq!(
            expand_tilde("~/repo/x.json", Some("/home/user")),
            "/home/user/repo/x.json"
        );
        assert_eq!(expand_tilde("~", Some("/home/user")), "/home/user");
        assert_eq!(expand_tilde("~/x.json", None), "~/x.json");
        assert_eq!(strip_surrounding_quotes(" 'a/b.json' "), "a/b.json");
    }

    #[test]
    fn request_builder_resolves_and_reports_status() {
        let request = FixturePathRequest::new()
            .with_base_dirs(&["repo"])
            .with_base_dir("other");
        assert_eq!(request.candidates().len(), 3);
        let resolution = request.resolve_from_existing(&["./parity/btcusdt_15m_fixture.json"]);
        assert!(resolution.is_present());
        let status = resolution.status_line();
        assert!(status.contains("fixture=parity/btcusdt_15m_fixture.json"));
        assert!(status.contains("source=default-relative"));
        assert!(status.contains("exists=true"));
        assert!(status.contains("label=synthetic-testnet-shaped"));
        assert!(status.contains("symbol=BTCUSDT interval=15m"));
        assert!(existence_hint(&resolution).contains("fixture found:"));
        assert!(PathSource::Explicit.is_user_supplied());
        assert!(!PathSource::Explicit.allows_fallback());
        assert!(PathSource::DefaultRelative.allows_fallback());
    }
}
