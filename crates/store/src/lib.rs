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

// Step 3 modules (100-agent wave, BTCUSDT 15m MA crossover).
pub mod prop_candle_file;
pub mod prop_range;
pub mod store_audit_fetch;
pub mod store_candle_append;
pub mod store_candle_binary;
pub mod store_candle_file;
pub mod store_compaction;
pub mod store_file_header;
pub mod store_index_range;
pub mod store_integrity;
pub mod store_path_guard;
pub mod store_range_query;
pub mod store_retention_15m;

// Step 4 modules (100-agent wave, recorded-data walk-forward).
pub mod rec_audit_wf;
pub mod rec_cache_key;
pub mod rec_dataset_path;
pub mod rec_hash_file;
pub mod rec_import_archive;
pub mod rec_manifest_write;
pub mod rec_month_split;
pub mod rec_range_slice;
pub mod rec_retention;
pub mod rec_verify_report;

// Step 5 modules (100-agent wave, RSI reversion + regime filter).
pub mod rec2_audit_compare;
pub mod rec2_cache_compare;
pub mod rec2_dataset_12m;
pub mod rec2_hash12;
pub mod rec2_import_archive5;
pub mod rec2_manifest12;
pub mod rec2_merge_months;
pub mod rec2_month_files;
pub mod rec2_range_slice5;
pub mod rec2_retention5;
