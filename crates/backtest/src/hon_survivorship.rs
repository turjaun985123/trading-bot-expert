//! Dataset survivorship and scope-limit checklist model.
//!
//! A backtest on one surviving symbol over one period can look cleaner than
//! the opportunity set a trader actually faced: delisted or illiquid pairs
//! are absent and regimes outside the window are untested. This module
//! models those limits as a checklist a report must disclose. It makes no
//! profitability claim: acknowledging a limit does not remove it.

/// Category of a dataset scope limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitCategory {
    /// Assets that died, were delisted, or never listed are missing.
    Survivorship,
    /// Only one trading symbol was tested.
    SingleSymbol,
    /// Only one historical window was tested.
    SinglePeriod,
    /// Only one exchange or data source was used.
    SingleVenue,
    /// Market regimes outside the window are unrepresented.
    RegimeCoverage,
    /// Where the data came from and whether it can be re-verified.
    DataProvenance,
}

impl LimitCategory {
    /// Stable machine-readable label for reports.
    pub fn as_str(self) -> &'static str {
        match self {
            LimitCategory::Survivorship => "survivorship",
            LimitCategory::SingleSymbol => "single-symbol",
            LimitCategory::SinglePeriod => "single-period",
            LimitCategory::SingleVenue => "single-venue",
            LimitCategory::RegimeCoverage => "regime-coverage",
            LimitCategory::DataProvenance => "data-provenance",
        }
    }
}

/// How much a limit can distort conclusions drawn from the backtest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Low,
    Medium,
    High,
}

impl Severity {
    /// Stable machine-readable label for reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
        }
    }
}

/// Disclosure state of one checklist item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitStatus {
    /// Not yet examined or not disclosed to the reader.
    Unaddressed,
    /// Disclosed in the report; the limit still applies in full.
    Acknowledged,
    /// Partly reduced by a concrete step, described in the note.
    Mitigated,
    /// Examined and genuinely does not apply, with a reason in the note.
    NotApplicable,
}

impl LimitStatus {
    /// Stable machine-readable label for reports.
    pub fn as_str(self) -> &'static str {
        match self {
            LimitStatus::Unaddressed => "unaddressed",
            LimitStatus::Acknowledged => "acknowledged",
            LimitStatus::Mitigated => "mitigated",
            LimitStatus::NotApplicable => "not-applicable",
        }
    }

    /// True when the reader has been told about this limit.
    pub fn is_disclosed(self) -> bool {
        !matches!(self, LimitStatus::Unaddressed)
    }
}

/// One dataset limit that a backtest report must reckon with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitItem {
    /// Short unique identifier, e.g. `"single-symbol"`.
    pub id: String,
    /// Which family of limit this is.
    pub category: LimitCategory,
    /// How much it can distort conclusions.
    pub severity: Severity,
    /// Disclosure state.
    pub status: LimitStatus,
    /// Plain-language statement of the limit itself.
    pub description: String,
    /// Mitigation / not-applicable reason; required for those statuses.
    pub note: String,
}

impl LimitItem {
    /// Creates an item with an empty note.
    pub fn new(
        id: impl Into<String>,
        category: LimitCategory,
        severity: Severity,
        status: LimitStatus,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            category,
            severity,
            status,
            description: description.into(),
            note: String::new(),
        }
    }

    /// Sets the mitigation / not-applicable note, builder style.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// A high-severity limit nobody has disclosed blocks reporting.
    pub fn is_blocking(&self) -> bool {
        self.severity == Severity::High && !self.status.is_disclosed()
    }

    /// Mitigated and not-applicable items must explain themselves.
    pub fn requires_note(&self) -> bool {
        matches!(
            self.status,
            LimitStatus::Mitigated | LimitStatus::NotApplicable
        )
    }
}

/// A problem found by [`SurvivorshipChecklist::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChecklistIssue {
    EmptyChecklist,
    DuplicateId(String),
    EmptyDescription(String),
    MissingNote(String),
}

/// An ordered checklist of dataset limits for one backtest report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SurvivorshipChecklist {
    items: Vec<LimitItem>,
}

impl SurvivorshipChecklist {
    /// Creates an empty checklist.
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Adds an item, rejecting a duplicate id.
    ///
    /// # Errors
    /// Returns [`ChecklistIssue::DuplicateId`] if the id already exists.
    pub fn add(&mut self, item: LimitItem) -> Result<(), ChecklistIssue> {
        if self.items.iter().any(|existing| existing.id == item.id) {
            return Err(ChecklistIssue::DuplicateId(item.id));
        }
        self.items.push(item);
        Ok(())
    }

    /// All items, in insertion order.
    pub fn items(&self) -> &[LimitItem] {
        &self.items
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True when no items have been added.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// How many items are in the given disclosure state.
    pub fn count_by_status(&self, status: LimitStatus) -> usize {
        self.items
            .iter()
            .filter(|item| item.status == status)
            .count()
    }

    /// High-severity items that are still undisclosed.
    pub fn blocking_items(&self) -> Vec<&LimitItem> {
        self.items
            .iter()
            .filter(|item| item.is_blocking())
            .collect()
    }

    /// Fraction of items disclosed, in `[0.0, 1.0]`; empty returns `0.0`.
    pub fn disclosure_ratio(&self) -> f64 {
        if self.items.is_empty() {
            return 0.0;
        }
        let disclosed = self
            .items
            .iter()
            .filter(|i| i.status.is_disclosed())
            .count();
        disclosed as f64 / self.items.len() as f64
    }

    /// True when every item has been disclosed (limits still apply).
    pub fn is_disclosure_complete(&self) -> bool {
        !self.items.is_empty() && self.count_by_status(LimitStatus::Unaddressed) == 0
    }

    /// True when reportable: non-empty, no undisclosed high-severity limit.
    pub fn can_report(&self) -> bool {
        !self.items.is_empty() && self.blocking_items().is_empty()
    }

    /// Structural problems: emptiness, duplicate ids, blank descriptions,
    /// and mitigated / not-applicable items without a note.
    pub fn validate(&self) -> Vec<ChecklistIssue> {
        let mut issues = Vec::new();
        if self.items.is_empty() {
            issues.push(ChecklistIssue::EmptyChecklist);
        }
        for (index, item) in self.items.iter().enumerate() {
            if self.items[..index].iter().any(|prior| prior.id == item.id) {
                issues.push(ChecklistIssue::DuplicateId(item.id.clone()));
            }
            if item.description.trim().is_empty() {
                issues.push(ChecklistIssue::EmptyDescription(item.id.clone()));
            }
            if item.requires_note() && item.note.trim().is_empty() {
                issues.push(ChecklistIssue::MissingNote(item.id.clone()));
            }
        }
        issues
    }

    /// Renders the checklist as Markdown for inclusion in a report.
    pub fn render_markdown(&self) -> String {
        let mut out = String::from(
            "## Dataset limits (survivorship and scope)\n\n\
             These limits bound every conclusion in this report. \
             Acknowledging a limit does not remove it.\n\n",
        );
        for item in &self.items {
            out.push_str(&format!(
                "- [{} / {} / {}] {}",
                item.category.as_str(),
                item.severity.as_str(),
                item.status.as_str(),
                item.description
            ));
            if !item.note.trim().is_empty() {
                out.push_str(&format!(" Note: {}", item.note));
            }
            out.push('\n');
        }
        out
    }

    /// Standing checklist for the Step 5 dataset: BTCUSDT 15m,
    /// 2025-12-01..2026-11-30 (35,040 candles), Binance public archive.
    /// All acknowledged except provenance (checksum-mitigated).
    pub fn default_btcusdt_12m() -> Self {
        use LimitCategory as Cat;
        use Severity as Sev;
        fn ack(id: &str, cat: Cat, sev: Sev, desc: &str) -> LimitItem {
            LimitItem::new(id, cat, sev, LimitStatus::Acknowledged, desc)
        }
        fn noted(
            id: &str,
            cat: Cat,
            sev: Sev,
            status: LimitStatus,
            desc: &str,
            note: &str,
        ) -> LimitItem {
            LimitItem::new(id, cat, sev, status, desc).with_note(note)
        }
        let items = vec![
            ack(
                "single-symbol",
                Cat::SingleSymbol,
                Sev::High,
                "Only BTCUSDT was tested; nothing here speaks to other symbols.",
            ),
            ack(
                "survivor-symbol",
                Cat::Survivorship,
                Sev::High,
                "BTCUSDT survived the whole window; delisted or dead pairs, \
                 which a live trader could have held, are absent by construction.",
            ),
            ack(
                "no-delisting-events",
                Cat::Survivorship,
                Sev::High,
                "No delisting, halt, or forced-exit event occurs in this data, \
                 so behaviour around one is untested.",
            ),
            ack(
                "single-period",
                Cat::SinglePeriod,
                Sev::High,
                "One 12-month window (2025-12-01..2026-11-30); other years, \
                 including earlier bull and bear cycles, are untested.",
            ),
            ack(
                "regime-coverage",
                Cat::RegimeCoverage,
                Sev::Medium,
                "Only the regimes present in this window appear; a strategy \
                 tuned to them may fail in a regime the window never showed.",
            ),
            ack(
                "single-venue",
                Cat::SingleVenue,
                Sev::Medium,
                "Binance archive data only; other venues differ in liquidity, \
                 outages, fees, and prints.",
            ),
            ack(
                "most-liquid-pair",
                Cat::Survivorship,
                Sev::Medium,
                "BTCUSDT is among the most liquid pairs; fills and slippage \
                 on thinner pairs would likely be worse.",
            ),
            ack(
                "single-timeframe",
                Cat::SinglePeriod,
                Sev::Medium,
                "15-minute bars only; results need not transfer to other timeframes.",
            ),
            ack(
                "quote-asset-risk",
                Cat::SingleSymbol,
                Sev::Low,
                "Returns are denominated in USDT; stablecoin depeg risk is \
                 not modelled.",
            ),
            noted(
                "archive-provenance",
                Cat::DataProvenance,
                Sev::Medium,
                LimitStatus::Mitigated,
                "Archive files could in principle be revised after the fact.",
                "Files were checksum-verified against the archive manifest \
                 at download time.",
            ),
            noted(
                "corporate-actions",
                Cat::Survivorship,
                Sev::Low,
                LimitStatus::NotApplicable,
                "Splits and dividends do not apply to spot BTCUSDT.",
                "Spot crypto has no corporate actions; forks and airdrops \
                 are out of scope and unmodelled.",
            ),
        ];
        // Ids above are distinct literals, so `add` cannot fail here.
        let mut checklist = Self::new();
        for item in items {
            let _ = checklist.add(item);
        }
        checklist
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, severity: Severity, status: LimitStatus) -> LimitItem {
        LimitItem::new(
            id,
            LimitCategory::Survivorship,
            severity,
            status,
            "a stated limit",
        )
    }

    #[test]
    fn default_checklist_is_complete_and_reportable() {
        let checklist = SurvivorshipChecklist::default_btcusdt_12m();
        assert!(checklist.len() >= 10);
        assert!(checklist.is_disclosure_complete());
        assert!(checklist.can_report());
        assert!(checklist.blocking_items().is_empty());
        assert!(checklist.validate().is_empty());
        assert!((checklist.disclosure_ratio() - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn duplicate_id_is_rejected() {
        let mut checklist = SurvivorshipChecklist::new();
        assert!(checklist
            .add(item("a", Severity::Low, LimitStatus::Acknowledged))
            .is_ok());
        let err = checklist.add(item("a", Severity::High, LimitStatus::Acknowledged));
        assert_eq!(err, Err(ChecklistIssue::DuplicateId("a".to_string())));
        assert_eq!(checklist.len(), 1);
    }

    #[test]
    fn undisclosed_high_severity_blocks_reporting() {
        let mut checklist = SurvivorshipChecklist::new();
        checklist
            .add(item("dead-pairs", Severity::High, LimitStatus::Unaddressed))
            .unwrap();
        checklist
            .add(item("venue", Severity::Medium, LimitStatus::Unaddressed))
            .unwrap();
        assert!(!checklist.can_report());
        assert_eq!(checklist.blocking_items().len(), 1);
        assert_eq!(checklist.blocking_items()[0].id, "dead-pairs");
        assert!(!checklist.is_disclosure_complete());
    }

    #[test]
    fn disclosure_ratio_counts_only_disclosed_items() {
        let mut checklist = SurvivorshipChecklist::new();
        checklist
            .add(item("a", Severity::Low, LimitStatus::Acknowledged))
            .unwrap();
        checklist
            .add(item("b", Severity::Low, LimitStatus::Unaddressed))
            .unwrap();
        let na = item("c", Severity::Low, LimitStatus::NotApplicable).with_note("reason");
        checklist.add(na).unwrap();
        checklist
            .add(item("d", Severity::Low, LimitStatus::Unaddressed))
            .unwrap();
        assert!((checklist.disclosure_ratio() - 0.5).abs() < f64::EPSILON);
        assert_eq!(checklist.count_by_status(LimitStatus::Unaddressed), 2);
        assert_eq!(checklist.count_by_status(LimitStatus::Acknowledged), 1);
    }

    #[test]
    fn empty_checklist_discloses_nothing() {
        let checklist = SurvivorshipChecklist::new();
        assert!(checklist.is_empty());
        assert!(!checklist.can_report());
        assert!(!checklist.is_disclosure_complete());
        assert!((checklist.disclosure_ratio() - 0.0).abs() < f64::EPSILON);
        assert_eq!(checklist.validate(), vec![ChecklistIssue::EmptyChecklist]);
    }

    #[test]
    fn mitigated_without_note_and_blank_description_are_flagged() {
        let mut checklist = SurvivorshipChecklist::new();
        checklist
            .add(item("prov", Severity::Medium, LimitStatus::Mitigated))
            .unwrap();
        let mut blank = item("blank", Severity::Low, LimitStatus::Acknowledged);
        blank.description = "   ".to_string();
        checklist.add(blank).unwrap();
        let issues = checklist.validate();
        assert!(issues.contains(&ChecklistIssue::MissingNote("prov".to_string())));
        assert!(issues.contains(&ChecklistIssue::EmptyDescription("blank".to_string())));
    }

    #[test]
    fn acknowledged_limits_stay_in_the_rendered_report() {
        // Acknowledgement is disclosure, not removal.
        let rendered = SurvivorshipChecklist::default_btcusdt_12m().render_markdown();
        assert!(rendered.contains("Acknowledging a limit does not remove it"));
        assert!(rendered.contains("Only BTCUSDT was tested"));
        assert!(rendered.contains("delisted or dead pairs"));
        assert!(rendered.contains("checksum-verified"));
        assert!(!rendered.to_lowercase().contains("profitable"));
    }
}
