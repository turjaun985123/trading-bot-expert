//! Storage model and audit log. SQLite persistence lands in a later step;
//! this foundation keeps the audit record shape and an in-memory log.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    pub time_ms: i64,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct AuditLog {
    records: Vec<AuditRecord>,
}

impl AuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, record: AuditRecord) {
        self.records.push(record);
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_counts_records() {
        let mut log = AuditLog::new();
        assert!(log.is_empty());
        log.push(AuditRecord {
            time_ms: 1,
            kind: "signal".to_string(),
            detail: "long".to_string(),
        });
        assert_eq!(log.len(), 1);
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod prop_audit;
pub mod store_audit_query;
pub mod store_candle_key;
pub mod store_export_csv;
pub mod store_import_csv;
pub mod store_index;
pub mod store_migration_plan;
pub mod store_retention;
pub mod store_signal_record;
pub mod store_snapshot;
pub mod store_trade_record;
