//! Strategy comparison table view model and sorting: one row per
//! approach (MA crossover, RSI mean-reversion, RSI + regime filter,
//! buy-and-hold benchmark), measured out-of-sample (OOS) by
//! walk-forward — train-only parameter selection, long-only,
//! closed-bar signal, next-open fill, after fees/slippage. Passing
//! requires compounded OOS > 0 after costs; no profitability claimed.

use std::cmp::Ordering;

/// Honesty footnote shown under the comparison table.
pub const CMP_TABLE_FOOTNOTE: &str = "Out-of-sample walk-forward only: parameters are \
    selected on each train window, measured on the next, after fees/slippage. Passing \
    requires compounded OOS > 0 after costs; buy-and-hold is a benchmark. Past \
    simulated results do not predict future returns.";

/// Which compared approach a row describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpStrategyKind {
    MaCrossover,
    RsiMeanReversion,
    RsiRegime,
    BuyAndHold,
}

impl CmpStrategyKind {
    /// Short display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::MaCrossover => "MA crossover",
            Self::RsiMeanReversion => "RSI mean-reversion",
            Self::RsiRegime => "RSI + regime",
            Self::BuyAndHold => "Buy-and-hold",
        }
    }

    /// Whether this row is the benchmark rather than a strategy.
    pub fn is_benchmark(self) -> bool {
        matches!(self, Self::BuyAndHold)
    }
}

/// Semantic tone of a cell, mapped to colours by the GUI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpTone {
    Positive,
    Negative,
    Neutral,
    Warning,
}

/// Pass-gate verdict, in sort-rank order: positive OOS after costs
/// passes, zero/negative fails, unmeasured unknown, benchmark exempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpVerdict {
    Pass,
    Fail,
    Unknown,
    Benchmark,
}

impl CmpVerdict {
    /// Short display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Unknown => "UNKNOWN",
            Self::Benchmark => "BENCHMARK",
        }
    }
}

/// Raw measured result for one approach (`_pct` = percent units,
/// non-finite = `n/a`); returns compound over the OOS windows.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpStrategyInput {
    pub kind: CmpStrategyKind,
    pub name: String,
    pub params_label: String,
    pub folds: usize,
    pub positive_folds: usize,
    pub oos_compounded_pct: f64,
    pub buy_hold_pct: f64,
    pub max_drawdown_pct: Option<f64>,
    pub trades: u64,
    pub cost_bps_per_side: f64,
}

impl CmpStrategyInput {
    /// Pass-gate verdict for this row (see [`CmpVerdict`]).
    pub fn verdict(&self) -> CmpVerdict {
        if self.kind.is_benchmark() {
            CmpVerdict::Benchmark
        } else if self.folds == 0 || !self.oos_compounded_pct.is_finite() {
            CmpVerdict::Unknown
        } else if self.oos_compounded_pct > 0.0 {
            CmpVerdict::Pass
        } else {
            CmpVerdict::Fail
        }
    }
}

/// One display-ready row; numerics retained beside labels for sorting.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpRow {
    pub kind: CmpStrategyKind,
    pub name: String,
    pub params_label: String,
    pub verdict: CmpVerdict,
    pub oos_pct: f64,
    pub oos_label: String,
    pub excess_pct: Option<f64>,
    pub excess_label: String,
    pub drawdown_pct: Option<f64>,
    pub drawdown_label: String,
    pub folds_label: String,
    pub trades: u64,
    pub cost_label: String,
}

/// Column the table is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpSortKey {
    Name,
    Verdict,
    OosReturn,
    Excess,
    Drawdown,
    Trades,
}

impl CmpSortKey {
    /// Column header label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Strategy",
            Self::Verdict => "Verdict",
            Self::OosReturn => "OOS return",
            Self::Excess => "Excess vs B&H",
            Self::Drawdown => "Max DD",
            Self::Trades => "Trades",
        }
    }

    /// First-selection direction: name/verdict/drawdown ascending.
    pub fn default_ascending(self) -> bool {
        matches!(self, Self::Name | Self::Verdict | Self::Drawdown)
    }
}

/// Active sort column/direction (best OOS first: `new(OosReturn)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CmpSortState {
    pub key: CmpSortKey,
    pub ascending: bool,
}

impl CmpSortState {
    /// Sort state for `key` in its default direction.
    pub fn new(key: CmpSortKey) -> Self {
        Self {
            key,
            ascending: key.default_ascending(),
        }
    }

    /// Header-click behaviour: the active column flips direction,
    /// another column is selected at its default direction.
    pub fn toggle(&mut self, key: CmpSortKey) {
        if self.key == key {
            self.ascending = !self.ascending;
        } else {
            *self = Self::new(key);
        }
    }

    /// Header label for `key`, with an arrow when it is active.
    pub fn header_label(&self, key: CmpSortKey) -> String {
        if self.key != key {
            return key.label().to_string();
        }
        let arrow = if self.ascending { "↑" } else { "↓" };
        format!("{} {arrow}", key.label())
    }
}

/// A fully formatted comparison table ready for rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpTable {
    pub rows: Vec<CmpRow>,
    pub sort: CmpSortState,
    pub footnote: String,
}

impl CmpTable {
    /// Strategies (benchmark excluded) passing the gate.
    pub fn passing_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.verdict == CmpVerdict::Pass)
            .count()
    }

    /// Re-sorts rows in place and records the new sort state.
    pub fn resort(&mut self, sort: CmpSortState) {
        self.sort = sort;
        sort_cmp_rows(&mut self.rows, sort);
    }
}

/// Formats percent units signed (`+4.20%`); `n/a` if non-finite.
pub fn format_cmp_pct(pct: f64) -> String {
    if !pct.is_finite() {
        return "n/a".to_string();
    }
    let body = format!("{:.2}", pct.abs());
    if body.bytes().all(|b| b == b'0' || b == b'.') {
        "0.00%".to_string()
    } else if pct < 0.0 {
        format!("-{body}%")
    } else {
        format!("+{body}%")
    }
}

/// Tone for a signed percent value; flat/non-finite is neutral.
pub fn cmp_tone_for_pct(pct: f64) -> CmpTone {
    if !pct.is_finite() || pct.abs() <= f64::EPSILON {
        CmpTone::Neutral
    } else if pct > 0.0 {
        CmpTone::Positive
    } else {
        CmpTone::Negative
    }
}

fn clean_label(raw: &str, fallback: &str) -> String {
    match raw.trim() {
        "" => fallback.to_string(),
        trimmed => trimmed.to_string(),
    }
}

fn row_from_input(input: &CmpStrategyInput) -> CmpRow {
    let excess = if input.oos_compounded_pct.is_finite() && input.buy_hold_pct.is_finite() {
        Some(input.oos_compounded_pct - input.buy_hold_pct)
    } else {
        None
    };
    let excess_label = match excess {
        Some(value) => format!("{} pp", format_cmp_pct(value).trim_end_matches('%')),
        None => "n/a".to_string(),
    };
    let drawdown = input.max_drawdown_pct.filter(|dd| dd.is_finite());
    let drawdown_label = match drawdown {
        Some(dd) => format_cmp_pct(-dd.abs()),
        None => "n/a".to_string(),
    };
    let cost_label = if input.cost_bps_per_side.is_finite() && input.cost_bps_per_side >= 0.0 {
        format!("{:.1} bps/side", input.cost_bps_per_side)
    } else {
        "n/a".to_string()
    };
    CmpRow {
        kind: input.kind,
        name: clean_label(&input.name, input.kind.label()),
        params_label: clean_label(&input.params_label, "—"),
        verdict: input.verdict(),
        oos_pct: input.oos_compounded_pct,
        oos_label: format_cmp_pct(input.oos_compounded_pct),
        excess_pct: excess,
        excess_label,
        drawdown_pct: drawdown.map(f64::abs),
        drawdown_label,
        folds_label: format!("{}/{}", input.positive_folds.min(input.folds), input.folds),
        trades: input.trades,
        cost_label,
    }
}

fn directed(ordering: Ordering, ascending: bool) -> Ordering {
    if ascending {
        ordering
    } else {
        ordering.reverse()
    }
}

/// Compares optional numbers; missing/non-finite always last.
fn cmp_optional(a: Option<f64>, b: Option<f64>, ascending: bool) -> Ordering {
    let finite = |value: Option<f64>| value.filter(|v| v.is_finite());
    match (finite(a), finite(b)) {
        (Some(x), Some(y)) => directed(x.total_cmp(&y), ascending),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_rows(a: &CmpRow, b: &CmpRow, sort: CmpSortState) -> Ordering {
    let asc = sort.ascending;
    let primary = match sort.key {
        CmpSortKey::Name => directed(a.name.to_lowercase().cmp(&b.name.to_lowercase()), asc),
        CmpSortKey::Verdict => directed((a.verdict as u8).cmp(&(b.verdict as u8)), asc),
        CmpSortKey::OosReturn => cmp_optional(Some(a.oos_pct), Some(b.oos_pct), asc),
        CmpSortKey::Excess => cmp_optional(a.excess_pct, b.excess_pct, asc),
        CmpSortKey::Drawdown => cmp_optional(a.drawdown_pct, b.drawdown_pct, asc),
        CmpSortKey::Trades => directed(a.trades.cmp(&b.trades), asc),
    };
    // Deterministic tie-break so equal rows never shuffle.
    primary
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| (a.kind as u8).cmp(&(b.kind as u8)))
}

/// Sorts rows in place: stable, missing last, deterministic ties.
pub fn sort_cmp_rows(rows: &mut [CmpRow], sort: CmpSortState) {
    rows.sort_by(|a, b| cmp_rows(a, b, sort));
}

/// Builds the comparison table from measured inputs, sorted by `sort`.
pub fn build_cmp_table(inputs: &[CmpStrategyInput], sort: CmpSortState) -> CmpTable {
    let mut rows: Vec<CmpRow> = inputs.iter().map(row_from_input).collect();
    sort_cmp_rows(&mut rows, sort);
    CmpTable {
        rows,
        sort,
        footnote: CMP_TABLE_FOOTNOTE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: CmpStrategyKind, name: &str, oos: f64, trades: u64) -> CmpStrategyInput {
        CmpStrategyInput {
            kind,
            name: name.to_string(),
            params_label: "params".to_string(),
            folds: 47,
            positive_folds: 20,
            oos_compounded_pct: oos,
            buy_hold_pct: -10.0,
            max_drawdown_pct: Some(12.5),
            trades,
            cost_bps_per_side: 15.0,
        }
    }

    fn sample() -> Vec<CmpStrategyInput> {
        vec![
            input(CmpStrategyKind::MaCrossover, "MA crossover", -18.0, 90),
            input(CmpStrategyKind::RsiMeanReversion, "RSI", -4.0, 140),
            input(CmpStrategyKind::RsiRegime, "RSI + regime", 2.5, 60),
            input(CmpStrategyKind::BuyAndHold, "Buy-and-hold", -10.0, 1),
        ]
    }

    fn names(table: &CmpTable) -> Vec<&str> {
        table.rows.iter().map(|row| row.name.as_str()).collect()
    }

    #[test]
    fn default_sort_oos_descending_with_verdicts() {
        let table = build_cmp_table(&sample(), CmpSortState::new(CmpSortKey::OosReturn));
        assert_eq!(
            names(&table),
            ["RSI + regime", "RSI", "Buy-and-hold", "MA crossover"]
        );
        assert_eq!(table.rows[0].verdict, CmpVerdict::Pass);
        assert_eq!(table.rows[0].oos_label, "+2.50%");
        assert_eq!(table.rows[0].excess_label, "+12.50 pp");
        assert_eq!(table.rows[1].verdict, CmpVerdict::Fail);
        assert_eq!(table.rows[2].verdict, CmpVerdict::Benchmark);
        assert_eq!(table.passing_count(), 1);
    }

    #[test]
    fn gate_strictly_positive_benchmark_exempt() {
        use CmpStrategyKind::*;
        use CmpVerdict::*;
        assert_eq!(input(RsiMeanReversion, "RSI", 0.0, 0).verdict(), Fail);
        let mut no_folds = input(MaCrossover, "MA", 5.0, 0);
        no_folds.folds = 0;
        assert_eq!(no_folds.verdict(), Unknown);
        assert_eq!(input(RsiRegime, "RSI+", f64::NAN, 0).verdict(), Unknown);
        assert_eq!(input(BuyAndHold, "B&H", 50.0, 1).verdict(), Benchmark);
    }

    #[test]
    fn header_toggle_and_resort_by_columns() {
        let mut sort = CmpSortState::new(CmpSortKey::OosReturn);
        assert_eq!(sort.header_label(CmpSortKey::OosReturn), "OOS return ↓");
        assert_eq!(sort.header_label(CmpSortKey::Name), "Strategy");
        sort.toggle(CmpSortKey::OosReturn);
        assert!(sort.ascending);
        sort.toggle(CmpSortKey::Name);
        assert_eq!(sort, CmpSortState::new(CmpSortKey::Name));
        assert!(CmpSortKey::Drawdown.default_ascending());
        let mut table = build_cmp_table(&sample(), CmpSortState::new(CmpSortKey::OosReturn));
        table.resort(CmpSortState::new(CmpSortKey::Name));
        assert_eq!(
            names(&table),
            ["Buy-and-hold", "MA crossover", "RSI", "RSI + regime"]
        );
        table.resort(CmpSortState::new(CmpSortKey::Trades));
        assert_eq!(table.rows[0].name, "RSI");
        table.resort(CmpSortState::new(CmpSortKey::Verdict));
        assert_eq!(table.rows[0].verdict, CmpVerdict::Pass);
        assert_eq!(table.rows[3].verdict, CmpVerdict::Benchmark);
    }

    #[test]
    fn missing_values_sink_last_both_directions() {
        let mut inputs = sample();
        inputs.push(input(CmpStrategyKind::RsiRegime, "Unmeasured", f64::NAN, 0));
        for ascending in [true, false] {
            let sort = CmpSortState {
                key: CmpSortKey::OosReturn,
                ascending,
            };
            let table = build_cmp_table(&inputs, sort);
            let last = table.rows.last().expect("row");
            assert_eq!(last.name, "Unmeasured");
            assert_eq!(last.oos_label, "n/a");
            assert_eq!(last.verdict, CmpVerdict::Unknown);
        }
    }

    #[test]
    fn ties_break_deterministically_by_name() {
        let inputs = vec![
            input(CmpStrategyKind::RsiRegime, "zeta", -5.0, 10),
            input(CmpStrategyKind::MaCrossover, "Alpha", -5.0, 10),
        ];
        let table = build_cmp_table(&inputs, CmpSortState::new(CmpSortKey::OosReturn));
        assert_eq!(names(&table), ["Alpha", "zeta"]);
        let mut rows = table.rows.clone();
        sort_cmp_rows(&mut rows, CmpSortState::new(CmpSortKey::OosReturn));
        assert_eq!(rows, table.rows);
    }

    #[test]
    fn formatting_labels_and_empty_table() {
        assert_eq!(format_cmp_pct(-0.001), "0.00%");
        assert_eq!(format_cmp_pct(f64::INFINITY), "n/a");
        assert_eq!(cmp_tone_for_pct(-1.0), CmpTone::Negative);
        let mut odd = input(CmpStrategyKind::MaCrossover, "  ", -1.0, 3);
        odd.positive_folds = 99;
        odd.max_drawdown_pct = None;
        let table = build_cmp_table(&[odd], CmpSortState::new(CmpSortKey::OosReturn));
        assert_eq!(table.rows[0].name, "MA crossover");
        assert_eq!(table.rows[0].folds_label, "47/47");
        assert_eq!(table.rows[0].drawdown_label, "n/a");
        let empty = build_cmp_table(&[], CmpSortState::new(CmpSortKey::OosReturn));
        assert_eq!(empty.passing_count(), 0);
    }
}
