//! Schema version and migration step model for the local store.
//!
//! This module is a pure, standalone model: it describes schema versions,
//! individual migration steps between adjacent versions, a registry of known
//! steps, and a validated plan for moving a store from one version to
//! another. It performs no I/O and executes no migrations; a caller in the
//! store layer is responsible for applying a plan against a real database
//! and recording the resulting version.
//!
//! Rules enforced here:
//! - Versions are positive, monotonically increasing integers.
//! - A step moves exactly one version up (`n -> n + 1`); downgrades reuse
//!   the same step in reverse and are only allowed when it is reversible.
//! - A plan is a contiguous chain with no gaps, duplicates, or reordering.
//! - Step names are non-empty and each step carries a content checksum so
//!   a step that was edited after being applied can be detected.

use std::collections::BTreeMap;
use std::fmt;

/// The lowest schema version a store may report.
pub const MIN_SCHEMA_VERSION: u32 = 1;

/// A schema version of the local store.
///
/// Versions start at [`MIN_SCHEMA_VERSION`] and increase by one per
/// migration step. Version `0` is reserved to mean "uninitialised" and is
/// rejected by [`SchemaVersion::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaVersion {
    /// The raw version number, always at least [`MIN_SCHEMA_VERSION`].
    pub value: u32,
}

impl SchemaVersion {
    /// Creates a version, rejecting `0`.
    pub fn new(value: u32) -> Result<Self, MigrationError> {
        if value < MIN_SCHEMA_VERSION {
            return Err(MigrationError::InvalidVersion { value });
        }
        Ok(Self { value })
    }

    /// The first schema version.
    pub fn initial() -> Self {
        Self {
            value: MIN_SCHEMA_VERSION,
        }
    }

    /// Parses a version from text such as `"3"` or `"v3"`.
    pub fn parse(text: &str) -> Result<Self, MigrationError> {
        let trimmed = text.trim();
        let digits = trimmed.strip_prefix('v').unwrap_or(trimmed);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(MigrationError::UnparsableVersion {
                text: text.to_owned(),
            });
        }
        let parsed: Result<u32, _> = digits.parse();
        let value = match parsed {
            Ok(value) => value,
            Err(_) => {
                return Err(MigrationError::UnparsableVersion {
                    text: text.to_owned(),
                });
            }
        };
        Self::new(value)
    }

    /// The next version, or `None` on overflow.
    pub fn next(self) -> Option<Self> {
        self.value.checked_add(1).map(|value| Self { value })
    }

    /// The previous version, or `None` at the initial version.
    pub fn previous(self) -> Option<Self> {
        if self.value <= MIN_SCHEMA_VERSION {
            return None;
        }
        self.value.checked_sub(1).map(|value| Self { value })
    }

    /// Signed distance to `other` (`other - self`), saturating at the
    /// extremes of `i64` instead of overflowing.
    pub fn distance_to(self, other: Self) -> i64 {
        i64::from(other.value).saturating_sub(i64::from(self.value))
    }

    /// Whether this is the initial schema version.
    pub fn is_initial(self) -> bool {
        self.value == MIN_SCHEMA_VERSION
    }
}

impl Default for SchemaVersion {
    fn default() -> Self {
        Self::initial()
    }
}

impl fmt::Display for SchemaVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "v{}", self.value)
    }
}

/// Direction a migration plan moves a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MigrationDirection {
    /// Towards a newer schema version.
    Up,
    /// Towards an older schema version.
    Down,
    /// Already at the target version; nothing to do.
    None,
}

impl MigrationDirection {
    /// Derives the direction from a current and a target version.
    pub fn between(current: SchemaVersion, target: SchemaVersion) -> Self {
        match target.cmp(&current) {
            std::cmp::Ordering::Greater => Self::Up,
            std::cmp::Ordering::Less => Self::Down,
            std::cmp::Ordering::Equal => Self::None,
        }
    }

    /// Stable lowercase label, suitable for logs and CLI output.
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::None => "none",
        }
    }
}

impl fmt::Display for MigrationDirection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Whether a migration step can be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reversibility {
    /// The step defines a downgrade path back to its source version.
    Reversible,
    /// The step cannot be undone (for example it drops data).
    Irreversible,
}

impl Reversibility {
    /// Whether a downgrade across this step is permitted.
    pub fn allows_downgrade(self) -> bool {
        matches!(self, Self::Reversible)
    }

    /// Stable lowercase label, suitable for logs and CLI output.
    pub fn label(self) -> &'static str {
        match self {
            Self::Reversible => "reversible",
            Self::Irreversible => "irreversible",
        }
    }
}

impl fmt::Display for Reversibility {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Errors produced while validating versions, steps, registries, and plans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationError {
    /// A version below [`MIN_SCHEMA_VERSION`] was supplied.
    InvalidVersion {
        /// The rejected version number.
        value: u32,
    },
    /// Version text could not be parsed.
    UnparsableVersion {
        /// The rejected text.
        text: String,
    },
    /// A step name was empty or only whitespace.
    EmptyStepName,
    /// A step did not move exactly one version up.
    NonAdjacentStep {
        /// Source version of the offending step.
        from: SchemaVersion,
        /// Target version of the offending step.
        to: SchemaVersion,
    },
    /// Two steps claim the same source version.
    DuplicateStep {
        /// The duplicated source version.
        from: SchemaVersion,
    },
    /// A required step is missing from the registry or plan.
    MissingStep {
        /// Source version of the missing step.
        from: SchemaVersion,
    },
    /// A downgrade was requested across an irreversible step.
    IrreversibleStep {
        /// Source version of the irreversible step.
        from: SchemaVersion,
        /// Name of the irreversible step.
        name: String,
    },
    /// Steps in a plan do not form a contiguous chain.
    BrokenChain {
        /// Version the chain expected next.
        expected: SchemaVersion,
        /// Version actually found.
        found: SchemaVersion,
    },
    /// A step checksum does not match its contents.
    ChecksumMismatch {
        /// Name of the step whose checksum failed.
        name: String,
        /// Checksum recorded on the step.
        recorded: u64,
        /// Checksum recomputed from the step contents.
        computed: u64,
    },
    /// The target version is beyond every known step.
    UnknownTarget {
        /// The unreachable target version.
        target: SchemaVersion,
    },
}

impl fmt::Display for MigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVersion { value } => {
                write!(formatter, "invalid schema version {value}")
            }
            Self::UnparsableVersion { text } => {
                write!(formatter, "cannot parse schema version from {text:?}")
            }
            Self::EmptyStepName => formatter.write_str("migration step name is empty"),
            Self::NonAdjacentStep { from, to } => {
                write!(formatter, "migration step {from} -> {to} is not adjacent")
            }
            Self::DuplicateStep { from } => {
                write!(formatter, "duplicate migration step from {from}")
            }
            Self::MissingStep { from } => {
                write!(formatter, "missing migration step from {from}")
            }
            Self::IrreversibleStep { from, name } => {
                write!(
                    formatter,
                    "migration step {name:?} from {from} is irreversible"
                )
            }
            Self::BrokenChain { expected, found } => {
                write!(
                    formatter,
                    "migration chain broken: expected {expected}, found {found}"
                )
            }
            Self::ChecksumMismatch {
                name,
                recorded,
                computed,
            } => write!(
                formatter,
                "checksum mismatch for step {name:?}: recorded {recorded:#x}, \
                 computed {computed:#x}"
            ),
            Self::UnknownTarget { target } => {
                write!(formatter, "no migration path to {target}")
            }
        }
    }
}

impl std::error::Error for MigrationError {}

/// One migration step: the upgrade from `from` to the adjacent `to`.
///
/// The `checksum` is derived from the step identity (versions, name, and
/// description) with [`MigrationStep::compute_checksum`]; storing it with
/// the applied-migrations record lets a later run detect that a step was
/// edited after it had already been applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStep {
    /// Version the store is at before this step runs.
    pub from: SchemaVersion,
    /// Version the store reaches after this step runs (`from + 1`).
    pub to: SchemaVersion,
    /// Short stable identifier, for example `"add_candles_table"`.
    pub name: String,
    /// Human-readable explanation of what the step changes.
    pub description: String,
    /// Whether the step can be undone.
    pub reversibility: Reversibility,
    /// Checksum of the step identity, see [`MigrationStep::compute_checksum`].
    pub checksum: u64,
}

impl MigrationStep {
    /// Creates and validates a step, computing its checksum.
    pub fn new(
        from: SchemaVersion,
        name: impl Into<String>,
        description: impl Into<String>,
        reversibility: Reversibility,
    ) -> Result<Self, MigrationError> {
        let to = match from.next() {
            Some(next) => next,
            None => {
                return Err(MigrationError::InvalidVersion { value: from.value });
            }
        };
        let mut step = Self {
            from,
            to,
            name: name.into(),
            description: description.into(),
            reversibility,
            checksum: 0,
        };
        step.validate_shape()?;
        step.checksum = step.compute_checksum();
        Ok(step)
    }

    /// FNV-1a checksum over the step identity fields.
    ///
    /// This is an integrity check against accidental edits, not a
    /// cryptographic signature.
    pub fn compute_checksum(&self) -> u64 {
        const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = OFFSET_BASIS;
        let mut absorb = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(PRIME);
            }
        };
        absorb(&self.from.value.to_le_bytes());
        absorb(&self.to.value.to_le_bytes());
        absorb(self.name.as_bytes());
        absorb(&[0]);
        absorb(self.description.as_bytes());
        absorb(&[0]);
        absorb(self.reversibility.label().as_bytes());
        hash
    }

    /// Validates the step shape: adjacent versions and a non-empty name.
    pub fn validate_shape(&self) -> Result<(), MigrationError> {
        if self.name.trim().is_empty() {
            return Err(MigrationError::EmptyStepName);
        }
        if self.from.next() != Some(self.to) {
            return Err(MigrationError::NonAdjacentStep {
                from: self.from,
                to: self.to,
            });
        }
        Ok(())
    }

    /// Validates the shape and that the recorded checksum still matches.
    pub fn validate(&self) -> Result<(), MigrationError> {
        self.validate_shape()?;
        let computed = self.compute_checksum();
        if computed != self.checksum {
            return Err(MigrationError::ChecksumMismatch {
                name: self.name.clone(),
                recorded: self.checksum,
                computed,
            });
        }
        Ok(())
    }

    /// Whether this step can be run in reverse for a downgrade.
    pub fn allows_downgrade(&self) -> bool {
        self.reversibility.allows_downgrade()
    }

    /// One-line summary, for example `"v1 -> v2 add_candles_table"`.
    pub fn summary(&self) -> String {
        format!("{} -> {} {}", self.from, self.to, self.name)
    }
}

impl fmt::Display for MigrationStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.summary())
    }
}

/// The set of migration steps known to this build of the application.
///
/// Steps are keyed by their source version, so a registry can hold at most
/// one step per version. Registration order does not matter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationRegistry {
    /// Steps keyed by source version, kept in version order.
    pub steps: BTreeMap<SchemaVersion, MigrationStep>,
}

impl MigrationRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a registry from steps, rejecting duplicates and bad shapes.
    pub fn from_steps(steps: Vec<MigrationStep>) -> Result<Self, MigrationError> {
        let mut registry = Self::new();
        for step in steps {
            registry.register(step)?;
        }
        Ok(registry)
    }

    /// Registers one step, rejecting duplicates and invalid steps.
    pub fn register(&mut self, step: MigrationStep) -> Result<(), MigrationError> {
        step.validate()?;
        if self.steps.contains_key(&step.from) {
            return Err(MigrationError::DuplicateStep { from: step.from });
        }
        self.steps.insert(step.from, step);
        Ok(())
    }

    /// Number of registered steps.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Whether no steps are registered.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The step starting at `from`, if registered.
    pub fn step_from(&self, from: SchemaVersion) -> Option<&MigrationStep> {
        self.steps.get(&from)
    }

    /// All registered steps in version order.
    pub fn steps_in_order(&self) -> Vec<&MigrationStep> {
        self.steps.values().collect()
    }

    /// The newest version reachable with the registered steps, assuming a
    /// contiguous chain from the initial version. Returns the initial
    /// version for an empty registry.
    pub fn latest_version(&self) -> SchemaVersion {
        let mut version = SchemaVersion::initial();
        while let Some(step) = self.steps.get(&version) {
            version = step.to;
        }
        version
    }

    /// Source versions missing between the initial version and the highest
    /// registered step. An empty result means the chain is contiguous.
    pub fn gaps(&self) -> Vec<SchemaVersion> {
        let mut gaps = Vec::new();
        if let Some(highest) = self.steps.keys().next_back() {
            let mut version = SchemaVersion::initial();
            while version <= *highest {
                if !self.steps.contains_key(&version) {
                    gaps.push(version);
                }
                match version.next() {
                    Some(next) => version = next,
                    None => break,
                }
            }
        }
        gaps
    }

    /// Whether the registered steps form a contiguous chain with no gaps.
    pub fn is_contiguous(&self) -> bool {
        self.gaps().is_empty()
    }

    /// Builds a validated plan moving a store from `current` to `target`.
    ///
    /// Upgrades need a registered step for every version crossed.
    /// Downgrades additionally need every crossed step to be reversible.
    /// A plan where `current == target` is valid and contains no steps.
    pub fn plan(
        &self,
        current: SchemaVersion,
        target: SchemaVersion,
    ) -> Result<MigrationPlan, MigrationError> {
        let direction = MigrationDirection::between(current, target);
        let mut steps = Vec::new();
        match direction {
            MigrationDirection::None => {}
            MigrationDirection::Up => {
                if target > self.latest_version() {
                    return Err(MigrationError::UnknownTarget { target });
                }
                let mut version = current;
                while version < target {
                    let step = self
                        .steps
                        .get(&version)
                        .ok_or(MigrationError::MissingStep { from: version })?;
                    steps.push(step.clone());
                    version = step.to;
                }
            }
            MigrationDirection::Down => {
                let mut version = current;
                while version > target {
                    let from = match version.previous() {
                        Some(previous) => previous,
                        None => {
                            return Err(MigrationError::MissingStep { from: version });
                        }
                    };
                    let step = self
                        .steps
                        .get(&from)
                        .ok_or(MigrationError::MissingStep { from })?;
                    if !step.allows_downgrade() {
                        return Err(MigrationError::IrreversibleStep {
                            from: step.from,
                            name: step.name.clone(),
                        });
                    }
                    steps.push(step.clone());
                    version = from;
                }
            }
        }
        MigrationPlan::new(current, target, steps)
    }
}

/// A validated, ordered sequence of steps moving a store between versions.
///
/// For upgrades the steps run in ascending version order; for downgrades
/// they run in descending order, each step applied in reverse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationPlan {
    /// Version the store starts at.
    pub current: SchemaVersion,
    /// Version the store ends at once every step has run.
    pub target: SchemaVersion,
    /// Steps in the order they must be applied.
    pub steps: Vec<MigrationStep>,
}

impl MigrationPlan {
    /// Creates a plan, validating that the steps form a contiguous chain
    /// from `current` to `target` in the correct direction.
    pub fn new(
        current: SchemaVersion,
        target: SchemaVersion,
        steps: Vec<MigrationStep>,
    ) -> Result<Self, MigrationError> {
        let plan = Self {
            current,
            target,
            steps,
        };
        plan.validate()?;
        Ok(plan)
    }

    /// A plan that does nothing because the store is already at `version`.
    pub fn up_to_date(version: SchemaVersion) -> Self {
        Self {
            current: version,
            target: version,
            steps: Vec::new(),
        }
    }

    /// Direction this plan moves the store.
    pub fn direction(&self) -> MigrationDirection {
        MigrationDirection::between(self.current, self.target)
    }

    /// Number of steps in the plan.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Whether the plan has no steps (store already at the target).
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The first step to apply, if any.
    pub fn next_step(&self) -> Option<&MigrationStep> {
        self.steps.first()
    }

    /// Whether any step in the plan cannot be undone.
    pub fn contains_irreversible(&self) -> bool {
        self.steps.iter().any(|step| !step.allows_downgrade())
    }

    /// Validates chain contiguity, direction, and every step checksum.
    pub fn validate(&self) -> Result<(), MigrationError> {
        let expected_len = self.current.distance_to(self.target).unsigned_abs();
        if u64::try_from(self.steps.len()).unwrap_or(u64::MAX) != expected_len {
            let found = self
                .steps
                .last()
                .map(|step| match self.direction() {
                    MigrationDirection::Down => step.from,
                    _ => step.to,
                })
                .unwrap_or(self.current);
            return Err(MigrationError::BrokenChain {
                expected: self.target,
                found,
            });
        }
        let mut version = self.current;
        for step in &self.steps {
            step.validate()?;
            match self.direction() {
                MigrationDirection::Up => {
                    if step.from != version {
                        return Err(MigrationError::BrokenChain {
                            expected: version,
                            found: step.from,
                        });
                    }
                    version = step.to;
                }
                MigrationDirection::Down => {
                    if step.to != version {
                        return Err(MigrationError::BrokenChain {
                            expected: version,
                            found: step.to,
                        });
                    }
                    if !step.allows_downgrade() {
                        return Err(MigrationError::IrreversibleStep {
                            from: step.from,
                            name: step.name.clone(),
                        });
                    }
                    version = step.from;
                }
                MigrationDirection::None => {
                    return Err(MigrationError::BrokenChain {
                        expected: self.target,
                        found: step.from,
                    });
                }
            }
        }
        if version != self.target {
            return Err(MigrationError::BrokenChain {
                expected: self.target,
                found: version,
            });
        }
        Ok(())
    }

    /// Versions the store passes through, starting at `current` and ending
    /// at `target`, if the plan is applied step by step.
    pub fn version_trace(&self) -> Vec<SchemaVersion> {
        let mut trace = Vec::with_capacity(self.steps.len().saturating_add(1));
        trace.push(self.current);
        for step in &self.steps {
            match self.direction() {
                MigrationDirection::Down => trace.push(step.from),
                _ => trace.push(step.to),
            }
        }
        trace
    }

    /// Fraction of the plan completed once the store reaches `version`,
    /// clamped to `0.0..=1.0`. An empty plan reports `1.0`.
    pub fn progress_at(&self, version: SchemaVersion) -> f64 {
        if self.steps.is_empty() {
            return 1.0;
        }
        let total = self.current.distance_to(self.target).unsigned_abs() as f64;
        let done = self.current.distance_to(version).unsigned_abs() as f64;
        if total <= 0.0 {
            return 1.0;
        }
        (done / total).clamp(0.0, 1.0)
    }

    /// Steps still to apply once the store has reached `version`.
    ///
    /// Returns an empty list when `version` is at or past the target in
    /// the plan direction.
    pub fn remaining_from(&self, version: SchemaVersion) -> Vec<&MigrationStep> {
        self.steps
            .iter()
            .filter(|step| match self.direction() {
                MigrationDirection::Up => step.from >= version,
                MigrationDirection::Down => step.to <= version,
                MigrationDirection::None => false,
            })
            .collect()
    }

    /// Human-readable multi-line description of the plan, one step per
    /// line, suitable for a `--dry-run` style report.
    pub fn describe(&self) -> String {
        if self.is_empty() {
            return format!("store already at {}; no migration needed", self.current);
        }
        let mut lines = vec![format!(
            "migrate {} {} -> {} ({} step(s))",
            self.direction(),
            self.current,
            self.target,
            self.steps.len()
        )];
        for step in &self.steps {
            let arrow = match self.direction() {
                MigrationDirection::Down => format!("{} -> {}", step.to, step.from),
                _ => format!("{} -> {}", step.from, step.to),
            };
            lines.push(format!("  {arrow} {} [{}]", step.name, step.reversibility));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(value: u32) -> SchemaVersion {
        SchemaVersion::new(value).expect("test version must be valid")
    }

    fn step(from: u32, name: &str, reversibility: Reversibility) -> MigrationStep {
        MigrationStep::new(version(from), name, "test step", reversibility)
            .expect("test step must be valid")
    }

    fn sample_registry() -> MigrationRegistry {
        MigrationRegistry::from_steps(vec![
            step(1, "add_candles", Reversibility::Reversible),
            step(2, "add_trades", Reversibility::Reversible),
            step(3, "drop_legacy_cache", Reversibility::Irreversible),
        ])
        .expect("sample registry must build")
    }

    #[test]
    fn version_parsing_and_neighbours() {
        assert_eq!(SchemaVersion::parse("v3"), Ok(version(3)));
        assert_eq!(SchemaVersion::parse(" 2 "), Ok(version(2)));
        assert!(SchemaVersion::parse("").is_err());
        assert!(SchemaVersion::parse("v").is_err());
        assert!(SchemaVersion::parse("1.5").is_err());
        assert!(SchemaVersion::new(0).is_err());
        assert_eq!(version(1).previous(), None);
        assert_eq!(version(2).previous(), Some(version(1)));
        assert_eq!(version(2).next(), Some(version(3)));
        assert_eq!(version(2).distance_to(version(5)), 3);
        assert_eq!(version(5).distance_to(version(2)), -3);
        assert_eq!(format!("{}", version(4)), "v4");
    }

    #[test]
    fn step_validation_and_checksum() {
        assert!(MigrationStep::new(version(1), "  ", "x", Reversibility::Reversible).is_err());
        let good = step(1, "add_candles", Reversibility::Reversible);
        assert_eq!(good.to, version(2));
        assert!(good.validate().is_ok());

        let mut edited = good.clone();
        edited.description = "changed after applying".to_owned();
        assert!(matches!(
            edited.validate(),
            Err(MigrationError::ChecksumMismatch { .. })
        ));

        let mut skewed = good;
        skewed.to = version(4);
        skewed.checksum = skewed.compute_checksum();
        assert!(matches!(
            skewed.validate(),
            Err(MigrationError::NonAdjacentStep { .. })
        ));
    }

    #[test]
    fn registry_rejects_duplicates_and_reports_gaps() {
        let mut registry = MigrationRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(registry.latest_version(), version(1));
        registry
            .register(step(1, "one", Reversibility::Reversible))
            .expect("first step registers");
        assert!(matches!(
            registry.register(step(1, "again", Reversibility::Reversible)),
            Err(MigrationError::DuplicateStep { .. })
        ));
        registry
            .register(step(3, "three", Reversibility::Reversible))
            .expect("third step registers");
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.gaps(), vec![version(2)]);
        assert!(!registry.is_contiguous());
        assert_eq!(registry.latest_version(), version(2));
    }

    #[test]
    fn upgrade_plan_is_contiguous_and_ordered() {
        let registry = sample_registry();
        assert!(registry.is_contiguous());
        assert_eq!(registry.latest_version(), version(4));

        let plan = registry
            .plan(version(1), version(4))
            .expect("upgrade plan builds");
        assert_eq!(plan.direction(), MigrationDirection::Up);
        assert_eq!(plan.len(), 3);
        assert!(plan.contains_irreversible());
        assert_eq!(
            plan.version_trace(),
            vec![version(1), version(2), version(3), version(4)]
        );
        assert_eq!(
            plan.next_step().map(|step| step.name.as_str()),
            Some("add_candles")
        );
        assert_eq!(plan.remaining_from(version(3)).len(), 1);
        assert!((plan.progress_at(version(1)) - 0.0).abs() < f64::EPSILON);
        assert!((plan.progress_at(version(4)) - 1.0).abs() < f64::EPSILON);
        assert!(plan.describe().contains("add_trades"));

        assert!(matches!(
            registry.plan(version(1), version(9)),
            Err(MigrationError::UnknownTarget { .. })
        ));
    }

    #[test]
    fn downgrade_plan_respects_reversibility() {
        let registry = sample_registry();
        let plan = registry
            .plan(version(3), version(1))
            .expect("reversible downgrade builds");
        assert_eq!(plan.direction(), MigrationDirection::Down);
        assert_eq!(
            plan.version_trace(),
            vec![version(3), version(2), version(1)]
        );
        assert_eq!(plan.remaining_from(version(2)).len(), 1);

        assert!(matches!(
            registry.plan(version(4), version(1)),
            Err(MigrationError::IrreversibleStep { .. })
        ));
    }

    #[test]
    fn empty_plan_and_broken_chain() {
        let registry = sample_registry();
        let plan = registry
            .plan(version(2), version(2))
            .expect("no-op plan builds");
        assert!(plan.is_empty());
        assert_eq!(plan.direction(), MigrationDirection::None);
        assert_eq!(plan.version_trace(), vec![version(2)]);
        assert!((plan.progress_at(version(2)) - 1.0).abs() < f64::EPSILON);
        assert!(plan.describe().contains("no migration needed"));

        let broken = MigrationPlan::new(
            version(1),
            version(3),
            vec![step(2, "skips_one", Reversibility::Reversible)],
        );
        assert!(broken.is_err());
    }
}
