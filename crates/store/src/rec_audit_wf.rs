//! Audit log line format for walk-forward backtest runs.
//!
//! One event per line, `key=value` fields joined by `|`. The format records
//! what was measured (selected parameters, costs, out-of-sample return) and
//! nothing more: no profit or accuracy claim, and a negative return stays
//! negative. Values escape `\`, `|`, `=`, and newlines, so a note can never
//! forge fields or split an event across lines. Parsing is strict.

use std::fmt;

/// Format version written as the first field of every line.
pub const AUDIT_FORMAT_VERSION: u32 = 1;

/// Kind of walk-forward audit event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WfAuditKind {
    RunStarted,
    FoldSelected,
    FoldEvaluated,
    SensitivityPoint,
    RunFinished,
    RunAborted,
}

impl WfAuditKind {
    /// Stable lowercase tag written to the log.
    pub fn as_str(self) -> &'static str {
        match self {
            WfAuditKind::RunStarted => "run_started",
            WfAuditKind::FoldSelected => "fold_selected",
            WfAuditKind::FoldEvaluated => "fold_evaluated",
            WfAuditKind::SensitivityPoint => "sensitivity_point",
            WfAuditKind::RunFinished => "run_finished",
            WfAuditKind::RunAborted => "run_aborted",
        }
    }

    /// Parses a tag produced by [`WfAuditKind::as_str`].
    pub fn parse(tag: &str) -> Option<WfAuditKind> {
        match tag {
            "run_started" => Some(WfAuditKind::RunStarted),
            "fold_selected" => Some(WfAuditKind::FoldSelected),
            "fold_evaluated" => Some(WfAuditKind::FoldEvaluated),
            "sensitivity_point" => Some(WfAuditKind::SensitivityPoint),
            "run_finished" => Some(WfAuditKind::RunFinished),
            "run_aborted" => Some(WfAuditKind::RunAborted),
            _ => None,
        }
    }
}

/// One walk-forward audit event, serialised as a single log line.
#[derive(Debug, Clone, PartialEq)]
pub struct WfAuditLine {
    pub timestamp_ms: i64,
    pub run_id: String,
    pub kind: WfAuditKind,
    pub fold: Option<u32>,
    pub fast: Option<u32>,
    pub slow: Option<u32>,
    pub fee_bps: f64,
    pub slippage_bps: f64,
    pub oos_return_pct: Option<f64>,
    pub trades: Option<u32>,
    pub note: String,
}

/// Why an audit line could not be written or parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WfAuditError {
    BadRunId,
    /// A numeric field was non-finite, negative where forbidden, or the
    BadNumber(&'static str),
    Malformed(&'static str),
}

impl fmt::Display for WfAuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WfAuditError::BadRunId => write!(f, "invalid run id"),
            WfAuditError::BadNumber(field) => write!(f, "invalid number in field {field}"),
            WfAuditError::Malformed(why) => write!(f, "malformed audit line: {why}"),
        }
    }
}

impl std::error::Error for WfAuditError {}
impl WfAuditLine {
    /// Total cost charged per side, fee plus slippage, in basis points.
    pub fn total_cost_bps_per_side(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }

    /// Checks the invariants every written line must satisfy.
    pub fn validate(&self) -> Result<(), WfAuditError> {
        let bad_id = self.run_id.is_empty()
            || self
                .run_id
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || "|=".contains(c));
        if bad_id {
            return Err(WfAuditError::BadRunId);
        }
        for (value, field) in [(self.fee_bps, "fee_bps"), (self.slippage_bps, "slip_bps")] {
            if !value.is_finite() || value < 0.0 {
                return Err(WfAuditError::BadNumber(field));
            }
        }
        if let Some(pct) = self.oos_return_pct {
            // Long-only, unleveraged: a window cannot lose more than 100%.
            if !pct.is_finite() || pct < -100.0 {
                return Err(WfAuditError::BadNumber("oos_pct"));
            }
        }
        match (self.fast, self.slow) {
            (Some(f), Some(sl)) if f == 0 || f >= sl => Err(WfAuditError::BadNumber("fast")),
            (Some(0), _) | (_, Some(0)) => Err(WfAuditError::BadNumber("fast")),
            _ => Ok(()),
        }
    }

    /// Serialises to one log line, without a trailing newline.
    pub fn format_line(&self) -> Result<String, WfAuditError> {
        self.validate()?;
        let opt_u32 = |v: Option<u32>| v.map_or_else(|| "-".to_string(), |n| n.to_string());
        let oos = self
            .oos_return_pct
            .map_or_else(|| "-".into(), |p| format!("{p:.4}"));
        Ok(format!(
            "v={}|ts={}|run={}|kind={}|fold={}|fast={}|slow={}|fee_bps={:.4}|slip_bps={:.4}|oos_pct={}|trades={}|note={}",
            AUDIT_FORMAT_VERSION,
            self.timestamp_ms,
            escape_field(&self.run_id),
            self.kind.as_str(),
            opt_u32(self.fold),
            opt_u32(self.fast),
            opt_u32(self.slow),
            self.fee_bps,
            self.slippage_bps,
            oos,
            opt_u32(self.trades),
            escape_field(&self.note),
        ))
    }

    /// Parses one log line produced by [`WfAuditLine::format_line`].
    pub fn parse_line(line: &str) -> Result<WfAuditLine, WfAuditError> {
        let fields = split_escaped(line.trim_end_matches(['\n', '\r']));
        if fields.len() != 12 {
            return Err(WfAuditError::Malformed("expected 12 fields"));
        }
        let value = |idx: usize, key: &str| -> Result<String, WfAuditError> {
            let field = &fields[idx];
            let (k, v) = field
                .split_once('=')
                .ok_or(WfAuditError::Malformed("field without ="))?;
            if k != key {
                return Err(WfAuditError::Malformed("unexpected field order"));
            }
            unescape_field(v)
        };
        if value(0, "v")? != AUDIT_FORMAT_VERSION.to_string() {
            return Err(WfAuditError::Malformed("unsupported version"));
        }
        let parse_i64 = |s: String| {
            s.parse::<i64>()
                .map_err(|_| WfAuditError::Malformed("bad integer"))
        };
        let parse_opt_u32 = |s: String| -> Result<Option<u32>, WfAuditError> {
            if s == "-" {
                Ok(None)
            } else {
                s.parse::<u32>()
                    .map(Some)
                    .map_err(|_| WfAuditError::Malformed("bad uint"))
            }
        };
        let parse_f64 = |s: String| {
            s.parse::<f64>()
                .map_err(|_| WfAuditError::Malformed("bad float"))
        };
        let oos_raw = value(9, "oos_pct")?;
        let line_out = WfAuditLine {
            timestamp_ms: parse_i64(value(1, "ts")?)?,
            run_id: value(2, "run")?,
            kind: WfAuditKind::parse(&value(3, "kind")?)
                .ok_or(WfAuditError::Malformed("unknown kind"))?,
            fold: parse_opt_u32(value(4, "fold")?)?,
            fast: parse_opt_u32(value(5, "fast")?)?,
            slow: parse_opt_u32(value(6, "slow")?)?,
            fee_bps: parse_f64(value(7, "fee_bps")?)?,
            slippage_bps: parse_f64(value(8, "slip_bps")?)?,
            oos_return_pct: if oos_raw == "-" {
                None
            } else {
                Some(parse_f64(oos_raw)?)
            },
            trades: parse_opt_u32(value(10, "trades")?)?,
            note: value(11, "note")?,
        };
        line_out.validate()?;
        Ok(line_out)
    }
}

/// Escapes the structural characters of the format inside a field value.
pub fn escape_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '\\' | '|' | '=' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

/// Reverses [`escape_field`]; unknown escapes are rejected.
pub fn unescape_field(escaped: &str) -> Result<String, WfAuditError> {
    let mut out = String::with_capacity(escaped.len());
    let mut chars = escaped.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some(c @ ('\\' | '|' | '=')) => out.push(c),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            _ => return Err(WfAuditError::Malformed("bad escape")),
        }
    }
    Ok(out)
}

/// Splits on unescaped `|` only, keeping escape sequences intact.
fn split_escaped(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                current.push(c);
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            '|' => fields.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    fields.push(current);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> WfAuditLine {
        WfAuditLine {
            timestamp_ms: 1_767_000_000_000,
            run_id: "wf-2026-12-19-a".to_string(),
            kind: WfAuditKind::FoldEvaluated,
            fold: Some(3),
            fast: Some(9),
            slow: Some(21),
            fee_bps: 10.0,
            slippage_bps: 5.0,
            oos_return_pct: Some(-2.5),
            trades: Some(12),
            note: "train 30d / test 7d".to_string(),
        }
    }

    #[test]
    fn round_trips_through_text() {
        let line = sample().format_line().expect("valid line");
        let parsed = WfAuditLine::parse_line(&line).expect("parseable line");
        assert_eq!(parsed, sample());
        assert!(!line.contains('\n'));
    }

    #[test]
    fn format_is_stable_and_greppable() {
        let line = sample().format_line().expect("valid line");
        assert!(line.starts_with("v=1|ts=1767000000000|run=wf-2026-12-19-a|"));
        assert!(line.contains("|kind=fold_evaluated|fold=3|fast=9|slow=21|"));
        assert!(line.contains("|fee_bps=10.0000|slip_bps=5.0000|oos_pct=-2.5000|"));
    }

    #[test]
    fn note_cannot_forge_fields_or_lines() {
        let mut event = sample();
        event.note = "x|kind=run_finished\noos_pct=999".to_string();
        let line = event.format_line().expect("valid line");
        assert_eq!(line.matches('|').count(), 11 + 1); // 11 separators + 1 escaped
        let parsed = WfAuditLine::parse_line(&line).expect("parseable line");
        assert_eq!(parsed.note, event.note);
        assert_eq!(parsed.kind, WfAuditKind::FoldEvaluated);
    }

    #[test]
    fn absent_optionals_use_dash_and_round_trip() {
        let mut event = sample();
        event.kind = WfAuditKind::RunStarted;
        event.fold = None;
        event.fast = None;
        event.slow = None;
        event.oos_return_pct = None;
        event.trades = None;
        event.note = String::new();
        let line = event.format_line().expect("valid line");
        assert!(line.contains("|fold=-|fast=-|slow=-|"));
        assert_eq!(WfAuditLine::parse_line(&line).expect("parse"), event);
    }
    #[test]
    fn total_cost_sums_fee_and_slippage() {
        assert!((sample().total_cost_bps_per_side() - 15.0).abs() < 1e-9);
    }

    #[test]
    fn rejects_invalid_events() {
        let mut bad = sample();
        bad.fast = Some(21);
        assert_eq!(bad.format_line(), Err(WfAuditError::BadNumber("fast")));
        let mut bad = sample();
        bad.fee_bps = -1.0;
        assert!(bad.format_line().is_err());
        let mut bad = sample();
        bad.oos_return_pct = Some(f64::NAN);
        assert!(bad.format_line().is_err());
        let mut bad = sample();
        bad.run_id = "has space".to_string();
        assert_eq!(bad.format_line(), Err(WfAuditError::BadRunId));
    }

    #[test]
    fn rejects_malformed_lines() {
        assert!(WfAuditLine::parse_line("").is_err());
        assert!(WfAuditLine::parse_line("v=2|ts=1").is_err());
        let line = sample().format_line().expect("valid line");
        let unknown_kind = line.replace("fold_evaluated", "moon_landing");
        assert!(WfAuditLine::parse_line(&unknown_kind).is_err());
        let bad_escape = format!("{line}\\q");
        assert!(WfAuditLine::parse_line(&bad_escape).is_err());
    }
    #[test]
    fn kind_tags_round_trip() {
        for kind in [
            WfAuditKind::RunStarted,
            WfAuditKind::FoldSelected,
            WfAuditKind::FoldEvaluated,
            WfAuditKind::SensitivityPoint,
            WfAuditKind::RunFinished,
            WfAuditKind::RunAborted,
        ] {
            assert_eq!(WfAuditKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(WfAuditKind::parse("profit_guaranteed"), None);
    }
}
