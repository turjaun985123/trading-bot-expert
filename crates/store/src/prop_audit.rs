//! Audit ordering invariants for an append-only audit log.
//!
//! An audit trail is only trustworthy if its ordering cannot be quietly
//! rewritten. This module models entries as a hash chain: every entry
//! carries a strictly increasing sequence number, a non-decreasing
//! timestamp, and a hash that folds in the previous entry's hash. Any
//! reordering, deletion, duplication, or in-place edit breaks at least
//! one invariant, and [`check_ordering`] reports every break it finds
//! instead of stopping at the first one.
//!
//! The module is fully self-contained (std only) so it can be reused by
//! any store backend. Hashing uses FNV-1a, which is a tamper-evidence
//! checksum for ordering checks, not a cryptographic signature.

/// Hash value assigned to the (virtual) entry before the first one.
pub const GENESIS_HASH: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a 64-bit prime.
pub const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One immutable audit record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Strictly increasing position in the log, starting anywhere.
    pub seq: u64,
    /// Milliseconds since the Unix epoch; must never go backwards.
    pub timestamp_ms: u64,
    /// Who performed the action, e.g. `"risk-engine"`.
    pub actor: String,
    /// What happened, e.g. `"order.rejected"`.
    pub action: String,
    /// Hash of the previous entry, or [`GENESIS_HASH`] for the first.
    pub prev_hash: u64,
    /// Hash of this entry, computed by [`compute_hash`].
    pub hash: u64,
}

/// A single broken ordering invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    /// Two adjacent entries share the same sequence number.
    DuplicateSeq {
        /// Index of the second entry with the duplicated sequence.
        index: usize,
        /// The duplicated sequence number.
        seq: u64,
    },
    /// A sequence number went backwards relative to its predecessor.
    SeqWentBackwards {
        /// Index of the offending entry.
        index: usize,
        /// Sequence number of the previous entry.
        previous: u64,
        /// Sequence number of the offending entry.
        current: u64,
    },
    /// Sequence numbers jumped, implying missing entries.
    SeqGap {
        /// Index of the entry after the gap.
        index: usize,
        /// First missing sequence number.
        expected: u64,
        /// Sequence number actually found.
        found: u64,
    },
    /// A timestamp is earlier than its predecessor's timestamp.
    TimestampWentBackwards {
        /// Index of the offending entry.
        index: usize,
        /// Timestamp of the previous entry.
        previous_ms: u64,
        /// Timestamp of the offending entry.
        current_ms: u64,
    },
    /// An entry does not point at its predecessor's hash.
    BrokenChainLink {
        /// Index of the offending entry.
        index: usize,
        /// Hash the entry claims to follow.
        claimed_prev: u64,
        /// Hash of the actual previous entry (or genesis for index 0).
        actual_prev: u64,
    },
    /// An entry's stored hash does not match its contents.
    HashMismatch {
        /// Index of the offending entry.
        index: usize,
        /// Hash stored on the entry.
        stored: u64,
        /// Hash recomputed from the entry's fields.
        recomputed: u64,
    },
}

/// Outcome of checking every ordering invariant over a slice of entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderingReport {
    /// Number of entries that were checked.
    pub checked: usize,
    /// Every violation found, in entry order.
    pub violations: Vec<Violation>,
}

impl OrderingReport {
    /// Returns `true` when no invariant was broken.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Why appending to an [`AuditLog`] failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendError {
    /// The next sequence number would overflow `u64`.
    SeqOverflow,
    /// The supplied timestamp is earlier than the last entry's.
    TimestampWentBackwards {
        /// Timestamp of the current last entry.
        last_ms: u64,
        /// Timestamp that was rejected.
        attempted_ms: u64,
    },
}

/// Computes the FNV-1a hash of an entry's fields, chained to `prev_hash`.
///
/// The hash covers every field except the stored hash itself, so editing
/// the actor, action, sequence, or timestamp after the fact is detected.
pub fn compute_hash(seq: u64, timestamp_ms: u64, actor: &str, action: &str, prev_hash: u64) -> u64 {
    let mut hash = GENESIS_HASH;
    for value in [seq, timestamp_ms, prev_hash] {
        for byte in value.to_le_bytes() {
            hash = fold_byte(hash, byte);
        }
    }
    for byte in actor.bytes().chain(action.bytes()) {
        hash = fold_byte(hash, byte);
    }
    hash
}

/// Folds one byte into an FNV-1a hash state.
pub fn fold_byte(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
}

/// Builds a correctly chained entry from its raw fields.
pub fn make_entry(
    seq: u64,
    timestamp_ms: u64,
    actor: &str,
    action: &str,
    prev_hash: u64,
) -> AuditEntry {
    AuditEntry {
        seq,
        timestamp_ms,
        actor: actor.to_string(),
        action: action.to_string(),
        prev_hash,
        hash: compute_hash(seq, timestamp_ms, actor, action, prev_hash),
    }
}

/// Checks all ordering invariants over `entries` and reports every break.
///
/// Invariants, for each adjacent pair and each entry itself:
/// sequence numbers increase by exactly one, timestamps never decrease,
/// `prev_hash` points at the predecessor (genesis for the first entry),
/// and each stored hash matches its recomputed value. Empty and
/// single-entry slices are handled without panicking.
pub fn check_ordering(entries: &[AuditEntry]) -> OrderingReport {
    let mut violations = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let recomputed = compute_hash(
            entry.seq,
            entry.timestamp_ms,
            &entry.actor,
            &entry.action,
            entry.prev_hash,
        );
        if recomputed != entry.hash {
            violations.push(Violation::HashMismatch {
                index,
                stored: entry.hash,
                recomputed,
            });
        }
        let actual_prev = if index == 0 {
            GENESIS_HASH
        } else {
            entries[index - 1].hash
        };
        if entry.prev_hash != actual_prev {
            violations.push(Violation::BrokenChainLink {
                index,
                claimed_prev: entry.prev_hash,
                actual_prev,
            });
        }
        if index == 0 {
            continue;
        }
        let previous = &entries[index - 1];
        if entry.seq == previous.seq {
            violations.push(Violation::DuplicateSeq {
                index,
                seq: entry.seq,
            });
        } else if entry.seq < previous.seq {
            violations.push(Violation::SeqWentBackwards {
                index,
                previous: previous.seq,
                current: entry.seq,
            });
        } else if let Some(expected) = previous.seq.checked_add(1) {
            if entry.seq != expected {
                violations.push(Violation::SeqGap {
                    index,
                    expected,
                    found: entry.seq,
                });
            }
        }
        if entry.timestamp_ms < previous.timestamp_ms {
            violations.push(Violation::TimestampWentBackwards {
                index,
                previous_ms: previous.timestamp_ms,
                current_ms: entry.timestamp_ms,
            });
        }
    }
    OrderingReport {
        checked: entries.len(),
        violations,
    }
}

/// Returns `true` when sequence numbers strictly increase by one each step.
pub fn seq_is_contiguous(entries: &[AuditEntry]) -> bool {
    entries
        .windows(2)
        .all(|pair| pair[0].seq.checked_add(1) == Some(pair[1].seq))
}

/// Returns `true` when timestamps never go backwards.
pub fn timestamps_are_monotonic(entries: &[AuditEntry]) -> bool {
    entries
        .windows(2)
        .all(|pair| pair[1].timestamp_ms >= pair[0].timestamp_ms)
}

/// Lists the missing sequence numbers implied by gaps in `entries`.
///
/// The result is capped at `limit` entries so a corrupt log claiming a
/// huge jump cannot force an unbounded allocation.
pub fn missing_seqs(entries: &[AuditEntry], limit: usize) -> Vec<u64> {
    let mut missing = Vec::new();
    for pair in entries.windows(2) {
        let mut candidate = pair[0].seq;
        while missing.len() < limit {
            match candidate.checked_add(1) {
                Some(next) if next < pair[1].seq => {
                    missing.push(next);
                    candidate = next;
                }
                _ => break,
            }
        }
        if missing.len() >= limit {
            break;
        }
    }
    missing
}

/// An append-only audit log that maintains the ordering invariants by
/// construction: callers supply only timestamp, actor, and action.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditLog {
    /// Entries in append order.
    pub entries: Vec<AuditEntry>,
}

impl AuditLog {
    /// Creates an empty log whose first entry will have sequence `0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of entries currently in the log.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the log holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Hash the next appended entry will chain to.
    pub fn head_hash(&self) -> u64 {
        self.entries.last().map_or(GENESIS_HASH, |entry| entry.hash)
    }

    /// Appends an entry, assigning its sequence number and chain link.
    ///
    /// Fails without mutating the log when the timestamp would move
    /// backwards or the sequence space is exhausted.
    pub fn append(
        &mut self,
        timestamp_ms: u64,
        actor: &str,
        action: &str,
    ) -> Result<&AuditEntry, AppendError> {
        let (seq, prev_hash) = match self.entries.last() {
            None => (0, GENESIS_HASH),
            Some(last) => {
                if timestamp_ms < last.timestamp_ms {
                    return Err(AppendError::TimestampWentBackwards {
                        last_ms: last.timestamp_ms,
                        attempted_ms: timestamp_ms,
                    });
                }
                let seq = last.seq.checked_add(1).ok_or(AppendError::SeqOverflow)?;
                (seq, last.hash)
            }
        };
        self.entries
            .push(make_entry(seq, timestamp_ms, actor, action, prev_hash));
        match self.entries.last() {
            Some(entry) => Ok(entry),
            None => Err(AppendError::SeqOverflow),
        }
    }

    /// Re-checks every invariant over the log's current entries.
    pub fn verify(&self) -> OrderingReport {
        check_ordering(&self.entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_log() -> AuditLog {
        let mut log = AuditLog::new();
        assert!(log.append(1_000, "risk-engine", "order.checked").is_ok());
        assert!(log.append(1_000, "risk-engine", "order.approved").is_ok());
        assert!(log.append(2_500, "store", "order.persisted").is_ok());
        log
    }

    #[test]
    fn appended_log_satisfies_all_invariants() {
        let log = sample_log();
        assert_eq!(log.len(), 3);
        assert!(!log.is_empty());
        let report = log.verify();
        assert_eq!(report.checked, 3);
        assert!(report.is_clean(), "violations: {:?}", report.violations);
        assert!(seq_is_contiguous(&log.entries));
        assert!(timestamps_are_monotonic(&log.entries));
        assert_eq!(log.entries[0].prev_hash, GENESIS_HASH);
        assert_eq!(log.entries[1].prev_hash, log.entries[0].hash);
        assert_eq!(log.head_hash(), log.entries[2].hash);
    }

    #[test]
    fn empty_and_single_entry_logs_are_clean() {
        let empty = AuditLog::new();
        assert!(empty.is_empty());
        assert_eq!(empty.head_hash(), GENESIS_HASH);
        assert!(empty.verify().is_clean());
        assert!(check_ordering(&[]).is_clean());
        assert!(seq_is_contiguous(&[]));
        assert!(timestamps_are_monotonic(&[]));
        assert!(missing_seqs(&[], 10).is_empty());

        let single = vec![make_entry(41, 7, "a", "b", GENESIS_HASH)];
        assert!(check_ordering(&single).is_clean());
    }

    #[test]
    fn tampering_and_reordering_are_detected() {
        let mut entries = sample_log().entries;
        entries[1].action = "order.rejected".to_string();
        let report = check_ordering(&entries);
        assert!(!report.is_clean());
        let has_mismatch = report
            .violations
            .iter()
            .any(|violation| matches!(violation, Violation::HashMismatch { index: 1, .. }));
        assert!(has_mismatch);

        let mut swapped = sample_log().entries;
        swapped.swap(1, 2);
        let report = check_ordering(&swapped);
        let has_order_break = report.violations.iter().any(|violation| {
            matches!(
                violation,
                Violation::SeqWentBackwards { .. } | Violation::BrokenChainLink { .. }
            )
        });
        assert!(has_order_break);
    }

    #[test]
    fn gaps_duplicates_and_backwards_time_are_reported() {
        let first = make_entry(0, 100, "a", "start", GENESIS_HASH);
        let third = make_entry(3, 90, "a", "later", first.hash);
        let duplicate = make_entry(3, 95, "a", "again", third.hash);
        let entries = vec![first, third, duplicate];
        let report = check_ordering(&entries);
        assert!(report.violations.contains(&Violation::SeqGap {
            index: 1,
            expected: 1,
            found: 3,
        }));
        let backwards = Violation::TimestampWentBackwards {
            index: 1,
            previous_ms: 100,
            current_ms: 90,
        };
        assert!(report.violations.contains(&backwards));
        assert!(report
            .violations
            .contains(&Violation::DuplicateSeq { index: 2, seq: 3 }));
        assert_eq!(missing_seqs(&entries, 10), vec![1, 2]);
        assert_eq!(missing_seqs(&entries, 1), vec![1]);
        assert!(!seq_is_contiguous(&entries));
        assert!(!timestamps_are_monotonic(&entries));
    }

    #[test]
    fn append_rejects_backwards_timestamp_without_mutating() {
        let mut log = sample_log();
        let before = log.clone();
        let result = log.append(2_499, "store", "order.persisted");
        assert_eq!(
            result.err(),
            Some(AppendError::TimestampWentBackwards {
                last_ms: 2_500,
                attempted_ms: 2_499,
            })
        );
        assert_eq!(log, before);
        assert!(log.append(2_500, "store", "order.persisted").is_ok());
        assert!(log.verify().is_clean());
    }
}
