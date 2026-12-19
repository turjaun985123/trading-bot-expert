//! Alert list model with severity for the Trading Bot Expert GUI.
//!
//! This module is a self-contained, market-agnostic model for presenting
//! operator alerts in the GUI. It stores alerts in insertion order, tracks
//! acknowledgement state, and offers severity-aware queries (counts,
//! filtering, and a display ordering that surfaces the most severe and
//! most recent alerts first). It performs no network access, holds no
//! credentials, and makes no claims about trading outcomes; it is purely
//! a presentation model. Timestamps are supplied by the caller as Unix
//! seconds so the model stays deterministic and testable.

/// Severity of an alert, ordered from least to most severe.
///
/// The derived ordering follows declaration order, so
/// `Info < Warning < Error < Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertSeverity {
    /// Informational notice; no action required.
    Info,
    /// Something deserves attention but is not blocking.
    Warning,
    /// An operation failed or a guard rejected an action.
    Error,
    /// Immediate operator attention is required.
    Critical,
}

impl AlertSeverity {
    /// All severities in ascending order of seriousness.
    pub const ALL: [AlertSeverity; 4] = [
        AlertSeverity::Info,
        AlertSeverity::Warning,
        AlertSeverity::Error,
        AlertSeverity::Critical,
    ];

    /// Short lowercase label suitable for a GUI badge.
    pub fn label(self) -> &'static str {
        match self {
            AlertSeverity::Info => "info",
            AlertSeverity::Warning => "warning",
            AlertSeverity::Error => "error",
            AlertSeverity::Critical => "critical",
        }
    }

    /// Numeric rank where higher means more severe.
    pub fn rank(self) -> u8 {
        match self {
            AlertSeverity::Info => 0,
            AlertSeverity::Warning => 1,
            AlertSeverity::Error => 2,
            AlertSeverity::Critical => 3,
        }
    }

    /// Whether this severity should demand operator acknowledgement.
    pub fn requires_acknowledgement(self) -> bool {
        matches!(self, AlertSeverity::Error | AlertSeverity::Critical)
    }

    /// Parse a severity from its label, case-insensitively.
    ///
    /// Returns `None` for empty or unrecognised input.
    pub fn from_label(text: &str) -> Option<AlertSeverity> {
        let lowered = text.trim().to_ascii_lowercase();
        match lowered.as_str() {
            "info" => Some(AlertSeverity::Info),
            "warning" | "warn" => Some(AlertSeverity::Warning),
            "error" => Some(AlertSeverity::Error),
            "critical" | "crit" => Some(AlertSeverity::Critical),
            _ => None,
        }
    }
}

/// A single alert shown in the GUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// Unique identifier assigned by [`AlertList`], starting at 1.
    pub id: u64,
    /// How severe the alert is.
    pub severity: AlertSeverity,
    /// Short headline; never empty (a placeholder is substituted).
    pub title: String,
    /// Longer detail text; may be empty.
    pub message: String,
    /// Originating component, e.g. `"risk"` or `"feed"`; may be empty.
    pub source: String,
    /// Creation time as Unix seconds, supplied by the caller.
    pub created_unix_secs: i64,
    /// Whether an operator has acknowledged the alert.
    pub acknowledged: bool,
}

impl Alert {
    /// Whether the alert is at least as severe as `minimum`.
    pub fn is_at_least(&self, minimum: AlertSeverity) -> bool {
        self.severity >= minimum
    }

    /// Age in seconds relative to `now_unix_secs`, clamped at zero so a
    /// clock skew into the future never yields a negative age.
    pub fn age_secs(&self, now_unix_secs: i64) -> i64 {
        now_unix_secs.saturating_sub(self.created_unix_secs).max(0)
    }

    /// One-line summary for a compact list row, e.g.
    /// `"[critical] risk: Kill switch engaged"`.
    pub fn summary_line(&self) -> String {
        if self.source.is_empty() {
            format!("[{}] {}", self.severity.label(), self.title)
        } else {
            format!(
                "[{}] {}: {}",
                self.severity.label(),
                self.source,
                self.title
            )
        }
    }
}

/// Counts of alerts grouped by severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeverityCounts {
    /// Number of informational alerts.
    pub info: usize,
    /// Number of warnings.
    pub warning: usize,
    /// Number of errors.
    pub error: usize,
    /// Number of critical alerts.
    pub critical: usize,
}

impl SeverityCounts {
    /// Total across all severities.
    pub fn total(&self) -> usize {
        self.info
            .saturating_add(self.warning)
            .saturating_add(self.error)
            .saturating_add(self.critical)
    }

    /// Count for one severity.
    pub fn get(&self, severity: AlertSeverity) -> usize {
        match severity {
            AlertSeverity::Info => self.info,
            AlertSeverity::Warning => self.warning,
            AlertSeverity::Error => self.error,
            AlertSeverity::Critical => self.critical,
        }
    }

    /// Most severe severity with a non-zero count, if any.
    pub fn highest_present(&self) -> Option<AlertSeverity> {
        AlertSeverity::ALL
            .iter()
            .rev()
            .copied()
            .find(|s| self.get(*s) > 0)
    }
}

/// Default maximum number of retained alerts.
pub const DEFAULT_CAPACITY: usize = 200;

/// An ordered collection of alerts with a bounded capacity.
///
/// When the capacity is reached, the oldest acknowledged alert is evicted
/// first; if none is acknowledged, the oldest alert overall is evicted.
/// Unacknowledged critical alerts are therefore retained as long as any
/// acknowledged alert can be dropped instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertList {
    /// Stored alerts in insertion order (oldest first).
    pub alerts: Vec<Alert>,
    /// Maximum number of alerts retained; at least 1.
    pub capacity: usize,
    /// Identifier that will be assigned to the next pushed alert.
    pub next_id: u64,
}

impl Default for AlertList {
    fn default() -> Self {
        AlertList::new()
    }
}

impl AlertList {
    /// Create an empty list with [`DEFAULT_CAPACITY`].
    pub fn new() -> Self {
        AlertList::with_capacity(DEFAULT_CAPACITY)
    }

    /// Create an empty list with the given capacity (clamped to at
    /// least 1 so pushes always have somewhere to go).
    pub fn with_capacity(capacity: usize) -> Self {
        AlertList {
            alerts: Vec::new(),
            capacity: capacity.max(1),
            next_id: 1,
        }
    }

    /// Number of stored alerts.
    pub fn len(&self) -> usize {
        self.alerts.len()
    }

    /// Whether no alerts are stored.
    pub fn is_empty(&self) -> bool {
        self.alerts.is_empty()
    }

    /// Push a new alert and return its assigned identifier.
    ///
    /// Empty or whitespace-only titles are replaced with `"(untitled)"`.
    /// Title, message, and source are trimmed. Eviction follows the
    /// policy described on [`AlertList`].
    pub fn push(
        &mut self,
        severity: AlertSeverity,
        title: &str,
        message: &str,
        source: &str,
        created_unix_secs: i64,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).unwrap_or(u64::MAX);
        let trimmed_title = title.trim();
        let alert = Alert {
            id,
            severity,
            title: if trimmed_title.is_empty() {
                "(untitled)".to_string()
            } else {
                trimmed_title.to_string()
            },
            message: message.trim().to_string(),
            source: source.trim().to_string(),
            created_unix_secs,
            acknowledged: false,
        };
        self.alerts.push(alert);
        self.evict_overflow();
        id
    }

    /// Evict alerts until the list fits its capacity.
    pub fn evict_overflow(&mut self) {
        while self.alerts.len() > self.capacity {
            let index = self.alerts.iter().position(|a| a.acknowledged).unwrap_or(0);
            self.alerts.remove(index);
        }
    }

    /// Look up an alert by identifier.
    pub fn get(&self, id: u64) -> Option<&Alert> {
        self.alerts.iter().find(|alert| alert.id == id)
    }

    /// Acknowledge one alert. Returns `true` if it existed and was not
    /// already acknowledged.
    pub fn acknowledge(&mut self, id: u64) -> bool {
        match self.alerts.iter_mut().find(|alert| alert.id == id) {
            Some(alert) if !alert.acknowledged => {
                alert.acknowledged = true;
                true
            }
            _ => false,
        }
    }

    /// Acknowledge every alert at or below `max_severity`, leaving more
    /// severe alerts untouched. Returns how many changed state.
    pub fn acknowledge_up_to(&mut self, max_severity: AlertSeverity) -> usize {
        let mut changed = 0_usize;
        for alert in &mut self.alerts {
            if !alert.acknowledged && alert.severity <= max_severity {
                alert.acknowledged = true;
                changed = changed.saturating_add(1);
            }
        }
        changed
    }

    /// Remove one alert by identifier. Returns `true` if it existed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        match self.alerts.iter().position(|alert| alert.id == id) {
            Some(index) => {
                self.alerts.remove(index);
                true
            }
            None => false,
        }
    }

    /// Remove all acknowledged alerts. Returns how many were removed.
    pub fn clear_acknowledged(&mut self) -> usize {
        let before = self.alerts.len();
        self.alerts.retain(|alert| !alert.acknowledged);
        before.saturating_sub(self.alerts.len())
    }

    /// Remove acknowledged alerts created before `cutoff_unix_secs`.
    /// Returns how many were removed.
    pub fn prune_acknowledged_before(&mut self, cutoff_unix_secs: i64) -> usize {
        let before = self.alerts.len();
        self.alerts
            .retain(|alert| !(alert.acknowledged && alert.created_unix_secs < cutoff_unix_secs));
        before.saturating_sub(self.alerts.len())
    }

    /// Remove every alert.
    pub fn clear(&mut self) {
        self.alerts.clear();
    }

    /// Number of unacknowledged alerts.
    pub fn unacknowledged_count(&self) -> usize {
        self.alerts
            .iter()
            .filter(|alert| !alert.acknowledged)
            .count()
    }

    /// Whether any unacknowledged alert is at least `minimum` severe.
    pub fn has_unacknowledged_at_least(&self, minimum: AlertSeverity) -> bool {
        self.alerts
            .iter()
            .any(|alert| !alert.acknowledged && alert.is_at_least(minimum))
    }

    /// Highest severity among unacknowledged alerts, if any. This is
    /// the value a GUI badge or banner should reflect.
    pub fn highest_unacknowledged_severity(&self) -> Option<AlertSeverity> {
        self.alerts
            .iter()
            .filter(|alert| !alert.acknowledged)
            .map(|alert| alert.severity)
            .max()
    }

    /// Counts per severity over all stored alerts.
    pub fn counts(&self) -> SeverityCounts {
        self.counts_where(|_| true)
    }

    /// Counts per severity over unacknowledged alerts only.
    pub fn unacknowledged_counts(&self) -> SeverityCounts {
        self.counts_where(|alert| !alert.acknowledged)
    }

    /// Counts per severity over alerts matching `predicate`.
    pub fn counts_where<F>(&self, predicate: F) -> SeverityCounts
    where
        F: Fn(&Alert) -> bool,
    {
        let mut counts = SeverityCounts::default();
        for alert in &self.alerts {
            if predicate(alert) {
                match alert.severity {
                    AlertSeverity::Info => counts.info = counts.info.saturating_add(1),
                    AlertSeverity::Warning => counts.warning = counts.warning.saturating_add(1),
                    AlertSeverity::Error => counts.error = counts.error.saturating_add(1),
                    AlertSeverity::Critical => counts.critical = counts.critical.saturating_add(1),
                }
            }
        }
        counts
    }

    /// Alerts at least `minimum` severe, in insertion order.
    pub fn filter_at_least(&self, minimum: AlertSeverity) -> Vec<&Alert> {
        self.alerts
            .iter()
            .filter(|a| a.is_at_least(minimum))
            .collect()
    }

    /// Unacknowledged alerts, in insertion order.
    pub fn unacknowledged(&self) -> Vec<&Alert> {
        self.alerts.iter().filter(|a| !a.acknowledged).collect()
    }

    /// Display ordering: unacknowledged before acknowledged, then most
    /// severe first, then most recent first, with identifier as a
    /// stable final tie-breaker (newer first).
    pub fn display_order(&self) -> Vec<&Alert> {
        let mut ordered: Vec<&Alert> = self.alerts.iter().collect();
        ordered.sort_by(|a, b| {
            a.acknowledged
                .cmp(&b.acknowledged)
                .then_with(|| b.severity.cmp(&a.severity))
                .then_with(|| b.created_unix_secs.cmp(&a.created_unix_secs))
                .then_with(|| b.id.cmp(&a.id))
        });
        ordered
    }

    /// The first `limit` alerts in display order, for a compact panel.
    /// A `limit` of zero yields an empty vector.
    pub fn top_for_display(&self, limit: usize) -> Vec<&Alert> {
        self.display_order().into_iter().take(limit).collect()
    }

    /// Case-insensitive substring search over title, message, and
    /// source. An empty or whitespace-only query matches everything.
    pub fn search(&self, query: &str) -> Vec<&Alert> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.alerts.iter().collect();
        }
        self.alerts
            .iter()
            .filter(|alert| {
                alert.title.to_ascii_lowercase().contains(&needle)
                    || alert.message.to_ascii_lowercase().contains(&needle)
                    || alert.source.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_list() -> AlertList {
        let mut list = AlertList::new();
        list.push(AlertSeverity::Info, "Connected", "feed up", "feed", 100);
        list.push(
            AlertSeverity::Critical,
            "Kill switch engaged",
            "manual stop",
            "risk",
            120,
        );
        list.push(
            AlertSeverity::Warning,
            "Latency rising",
            "slow replies",
            "feed",
            110,
        );
        list
    }

    #[test]
    fn severity_ordering_labels_and_parsing() {
        assert!(AlertSeverity::Info < AlertSeverity::Warning);
        assert!(AlertSeverity::Warning < AlertSeverity::Error);
        assert!(AlertSeverity::Error < AlertSeverity::Critical);
        assert_eq!(AlertSeverity::Critical.label(), "critical");
        assert_eq!(AlertSeverity::Critical.rank(), 3);
        assert!(AlertSeverity::Error.requires_acknowledgement());
        assert!(!AlertSeverity::Info.requires_acknowledgement());
        assert_eq!(
            AlertSeverity::from_label(" WARN "),
            Some(AlertSeverity::Warning)
        );
        assert_eq!(AlertSeverity::from_label(""), None);
        assert_eq!(AlertSeverity::from_label("bogus"), None);
    }

    #[test]
    fn push_trims_and_substitutes_empty_title() {
        let mut list = AlertList::new();
        let id = list.push(AlertSeverity::Info, "  ", "  hello  ", " ui ", 42);
        let alert = list.get(id).expect("alert stored");
        assert_eq!(alert.title, "(untitled)");
        assert_eq!(alert.message, "hello");
        assert_eq!(alert.source, "ui");
        assert_eq!(alert.summary_line(), "[info] ui: (untitled)");
        assert_eq!(alert.age_secs(50), 8);
        assert_eq!(alert.age_secs(10), 0);
    }

    #[test]
    fn display_order_surfaces_unacknowledged_critical_first() {
        let mut list = sample_list();
        let ordered = list.display_order();
        assert_eq!(ordered[0].title, "Kill switch engaged");
        assert_eq!(ordered[1].title, "Latency rising");
        assert_eq!(ordered[2].title, "Connected");
        assert_eq!(
            list.highest_unacknowledged_severity(),
            Some(AlertSeverity::Critical)
        );

        let critical_id = ordered[0].id;
        assert!(list.acknowledge(critical_id));
        assert!(!list.acknowledge(critical_id));
        assert!(!list.acknowledge(999));
        assert_eq!(list.display_order()[0].title, "Latency rising");
        assert_eq!(list.unacknowledged_count(), 2);
    }

    #[test]
    fn counts_filter_and_search() {
        let list = sample_list();
        let counts = list.counts();
        assert_eq!(counts.total(), 3);
        assert_eq!(counts.get(AlertSeverity::Warning), 1);
        assert_eq!(counts.highest_present(), Some(AlertSeverity::Critical));
        assert_eq!(list.filter_at_least(AlertSeverity::Warning).len(), 2);
        assert_eq!(list.search("FEED").len(), 2);
        assert_eq!(list.search("kill").len(), 1);
        assert_eq!(list.search("   ").len(), 3);
        assert!(list.has_unacknowledged_at_least(AlertSeverity::Error));
    }

    #[test]
    fn capacity_evicts_acknowledged_before_unacknowledged() {
        let mut list = AlertList::with_capacity(2);
        let first = list.push(AlertSeverity::Critical, "Keep me", "", "risk", 1);
        let second = list.push(AlertSeverity::Info, "Drop me", "", "ui", 2);
        assert!(list.acknowledge(second));
        list.push(AlertSeverity::Warning, "New", "", "ui", 3);
        assert_eq!(list.len(), 2);
        assert!(list.get(first).is_some());
        assert!(list.get(second).is_none());
    }

    #[test]
    fn acknowledge_up_to_and_prune() {
        let mut list = sample_list();
        assert_eq!(list.acknowledge_up_to(AlertSeverity::Warning), 2);
        assert_eq!(list.unacknowledged_counts().critical, 1);
        assert_eq!(list.prune_acknowledged_before(105), 1);
        assert_eq!(list.clear_acknowledged(), 1);
        assert_eq!(list.len(), 1);
        assert!(list.dismiss(list.alerts[0].id));
        assert!(list.is_empty());
        assert_eq!(list.top_for_display(5).len(), 0);
    }
}
