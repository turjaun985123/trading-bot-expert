//! Descriptive ranking of strategies by out-of-sample (OOS) return.
//!
//! Ordering by OOS compounded return (after costs) is a reading aid
//! only: it does not establish that any strategy is superior,
//! profitable, or likely to perform similarly on other data. Each entry
//! is annotated with its parameter-grid size, because a result selected
//! from a larger grid had more chances to fit the training data and
//! carries more selection risk. Buy-and-hold uses grid size zero.
//!
//! Pass gate (Step 5): OOS compounded return strictly positive after
//! costs. Ranking position never changes that verdict.

use std::cmp::Ordering;

/// One strategy's walk-forward result, as fed into the ranking.
#[derive(Debug, Clone, PartialEq)]
pub struct StrategyResult {
    /// Display name, e.g. `"MA crossover"` or `"Buy and hold"`.
    pub name: String,
    /// OOS compounded return as a fraction (`0.12` means +12%), after
    /// fees and slippage, compounded across all test folds.
    pub oos_return: f64,
    /// Grid combinations selected from (Step 5: MA 15, RSI 12,
    /// RSI + regime 36). Zero means no grid (buy-and-hold benchmark).
    pub grid_size: usize,
    /// Number of walk-forward test folds behind `oos_return`.
    pub folds: usize,
    /// Number of those folds whose individual OOS return was positive.
    pub positive_folds: usize,
    /// Total closed trades across all test folds.
    pub trades: usize,
}

impl StrategyResult {
    /// Builds a result. Values are stored as given; non-finite returns
    /// are handled by the ranking functions rather than rejected here.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        oos_return: f64,
        grid_size: usize,
        folds: usize,
        positive_folds: usize,
        trades: usize,
    ) -> Self {
        Self {
            name: name.into(),
            oos_return,
            grid_size,
            folds,
            positive_folds,
            trades,
        }
    }

    /// Whether this result passes the gate: OOS return strictly
    /// positive after costs. Non-finite returns never pass.
    #[must_use]
    pub fn passes_gate(&self) -> bool {
        passes_gate(self.oos_return)
    }

    /// Whether this entry is a grid-free benchmark (grid size zero).
    #[must_use]
    pub fn is_benchmark(&self) -> bool {
        self.grid_size == 0
    }
}

/// One row of the ranking: a strategy result plus its ordinal position.
#[derive(Debug, Clone, PartialEq)]
pub struct RankedEntry {
    /// Ordinal position from 1 (highest OOS return in this sample).
    /// Ties break by name; equal returns get consecutive ranks.
    pub rank: usize,
    /// The underlying strategy result.
    pub result: StrategyResult,
    /// Grid-size annotation relative to the total across strategies.
    pub grid: GridAnnotation,
}

impl RankedEntry {
    /// Whether this entry passes the gate; rank does not affect it.
    #[must_use]
    pub fn passes_gate(&self) -> bool {
        self.result.passes_gate()
    }
}

/// Annotation describing how large a strategy's parameter grid is.
#[derive(Debug, Clone, PartialEq)]
pub struct GridAnnotation {
    /// Combinations in this strategy's own grid (0 for a benchmark).
    pub grid_size: usize,
    /// Sum of grid sizes across every ranked strategy.
    pub total_grid_size: usize,
    /// Share of the total grid, percent in `0.0..=100.0`.
    pub share_pct: f64,
    /// Plain-language note on selection risk for this grid size.
    pub note: String,
}

/// The Step 5 pass gate: OOS compounded return strictly positive after
/// costs. Zero, negative, and non-finite returns do not pass.
#[must_use]
pub fn passes_gate(oos_return: f64) -> bool {
    oos_return.is_finite() && oos_return > 0.0
}

/// Total number of parameter combinations across all given strategies.
/// Benchmarks (grid size zero) contribute nothing.
#[must_use]
pub fn total_grid_size(results: &[StrategyResult]) -> usize {
    results.iter().map(|r| r.grid_size).sum()
}

/// Selection-risk note for a grid size. Larger grids give training-fold
/// selection more chances to fit noise, so equal OOS returns from
/// different grid sizes are not equally strong evidence.
#[must_use]
pub fn selection_risk_note(grid_size: usize) -> String {
    match grid_size {
        0 => "benchmark; no parameter grid, no selection".to_string(),
        1 => "single configuration; no grid selection".to_string(),
        2..=15 => "small grid; modest selection risk".to_string(),
        16..=40 => "larger grid; selection risk is material".to_string(),
        _ => "large grid; selection risk is high".to_string(),
    }
}

/// Builds the grid annotation for one strategy given the total grid size
/// across the comparison.
#[must_use]
pub fn annotate_grid(grid_size: usize, total_grid_size: usize) -> GridAnnotation {
    let share_pct = if total_grid_size == 0 {
        0.0
    } else {
        (grid_size as f64 / total_grid_size as f64 * 100.0).clamp(0.0, 100.0)
    };
    GridAnnotation {
        grid_size,
        total_grid_size,
        share_pct,
        note: selection_risk_note(grid_size),
    }
}

/// Ranks strategies by OOS compounded return, highest first.
///
/// Finite returns precede non-finite ones; ties (and non-finite pairs)
/// order by name ascending for determinism. Descriptive only: no claim
/// about future performance, and a high rank with a non-positive
/// return still fails the pass gate.
#[must_use]
pub fn rank_strategies(results: &[StrategyResult]) -> Vec<RankedEntry> {
    let total = total_grid_size(results);
    let mut sorted: Vec<StrategyResult> = results.to_vec();
    sorted.sort_by(|a, b| compare_results(a, b));
    sorted
        .into_iter()
        .enumerate()
        .map(|(index, result)| {
            let grid = annotate_grid(result.grid_size, total);
            RankedEntry {
                rank: index + 1,
                result,
                grid,
            }
        })
        .collect()
}

/// Comparator behind [`rank_strategies`]: finite before non-finite,
/// then return descending, then name ascending.
fn compare_results(a: &StrategyResult, b: &StrategyResult) -> Ordering {
    match (a.oos_return.is_finite(), b.oos_return.is_finite()) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => b
            .oos_return
            .partial_cmp(&a.oos_return)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name)),
        (false, false) => a.name.cmp(&b.name),
    }
}

/// OOS return minus benchmark return, in basis points (1 bp = 0.01%).
/// Descriptive difference only, not evidence of an edge. `None` if
/// either input is non-finite.
#[must_use]
pub fn delta_vs_benchmark_bps(oos_return: f64, benchmark_return: f64) -> Option<f64> {
    if oos_return.is_finite() && benchmark_return.is_finite() {
        Some((oos_return - benchmark_return) * 10_000.0)
    } else {
        None
    }
}

/// How many of the given results pass the positive-OOS gate.
#[must_use]
pub fn count_passing(results: &[StrategyResult]) -> usize {
    results.iter().filter(|r| r.passes_gate()).count()
}

/// Formats a fractional return as a signed percentage, e.g. `+12.34%`
/// or `-5.00%`. Non-finite values render as `n/a`.
#[must_use]
pub fn format_return_pct(oos_return: f64) -> String {
    if oos_return.is_finite() {
        format!("{:+.2}%", oos_return * 100.0)
    } else {
        "n/a".to_string()
    }
}

/// One-line descriptive summary: gate counts and total grid size,
/// stating that ordering alone establishes nothing about superiority.
#[must_use]
pub fn summarize(results: &[StrategyResult]) -> String {
    if results.is_empty() {
        return "No strategies to rank.".to_string();
    }
    let passing = count_passing(results);
    let non_positive = results.len() - passing;
    format!(
        "{} strategies ranked by OOS compounded return after costs: \
         {} positive, {} non-positive; {} parameter combinations across \
         all grids. Ordering is descriptive only and does not establish \
         that any strategy is superior or will perform similarly on \
         other data.",
        results.len(),
        passing,
        non_positive,
        total_grid_size(results)
    )
}

/// Markdown ranking table with grid annotation and gate verdict per
/// row, plus the descriptive-only caveat. `benchmark_return` adds a
/// versus-benchmark column in basis points.
#[must_use]
pub fn render_ranking_table(results: &[StrategyResult], benchmark_return: Option<f64>) -> String {
    let ranked = rank_strategies(results);
    let mut out = String::new();
    if benchmark_return.is_some() {
        out.push_str(
            "| Rank | Strategy | OOS return | vs benchmark | Grid | \
             Positive folds | Trades | Gate |\n",
        );
        out.push_str("| ---: | --- | ---: | ---: | --- | ---: | ---: | --- |\n");
    } else {
        out.push_str(
            "| Rank | Strategy | OOS return | Grid | Positive folds | \
             Trades | Gate |\n",
        );
        out.push_str("| ---: | --- | ---: | --- | ---: | ---: | --- |\n");
    }
    for entry in &ranked {
        let r = &entry.result;
        let grid_cell = if r.is_benchmark() {
            "benchmark (no grid)".to_string()
        } else {
            format!(
                "{} of {} combos ({:.1}%)",
                entry.grid.grid_size, entry.grid.total_grid_size, entry.grid.share_pct
            )
        };
        let gate = if entry.passes_gate() {
            "positive OOS"
        } else {
            "non-positive OOS"
        };
        let name = escape_markdown_cell(&r.name);
        if let Some(bench) = benchmark_return {
            let delta = match delta_vs_benchmark_bps(r.oos_return, bench) {
                Some(bps) => format!("{bps:+.0} bps"),
                None => "n/a".to_string(),
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {}/{} | {} | {} |\n",
                entry.rank,
                name,
                format_return_pct(r.oos_return),
                delta,
                grid_cell,
                r.positive_folds,
                r.folds,
                r.trades,
                gate
            ));
        } else {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {}/{} | {} | {} |\n",
                entry.rank,
                name,
                format_return_pct(r.oos_return),
                grid_cell,
                r.positive_folds,
                r.folds,
                r.trades,
                gate
            ));
        }
    }
    out.push_str(
        "\nRanked by OOS compounded return after costs, highest first. \
         Grid size shows how many parameter combinations each result was \
         selected from; larger grids carry more selection risk. This \
         ordering is descriptive only: it does not establish that any \
         strategy is superior, profitable, or likely to repeat on other \
         data. A strategy passes the gate only with a positive OOS \
         return after costs, whatever its rank.\n",
    );
    out
}

/// Escapes a strategy name for use inside a Markdown table cell.
fn escape_markdown_cell(name: &str) -> String {
    name.replace('|', "\\|").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<StrategyResult> {
        vec![
            StrategyResult::new("MA crossover", -0.04, 15, 47, 20, 130),
            StrategyResult::new("RSI mean-reversion", 0.03, 12, 47, 26, 88),
            StrategyResult::new("RSI + regime filter", 0.05, 36, 47, 28, 61),
            StrategyResult::new("Buy and hold", -0.10, 0, 47, 18, 47),
        ]
    }

    #[test]
    fn ranks_by_oos_return_descending() {
        let ranked = rank_strategies(&sample());
        let names: Vec<&str> = ranked.iter().map(|e| e.result.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "RSI + regime filter",
                "RSI mean-reversion",
                "MA crossover",
                "Buy and hold"
            ]
        );
        let ranks: Vec<usize> = ranked.iter().map(|e| e.rank).collect();
        assert_eq!(ranks, vec![1, 2, 3, 4]);
    }

    #[test]
    fn gate_requires_strictly_positive_oos() {
        assert!(passes_gate(0.0001));
        assert!(!passes_gate(0.0));
        assert!(!passes_gate(-0.02));
        assert!(!passes_gate(f64::NAN));
        assert!(!passes_gate(f64::INFINITY));
        assert_eq!(count_passing(&sample()), 2);
    }

    #[test]
    fn highest_rank_can_still_fail_gate() {
        let results = vec![
            StrategyResult::new("A", -0.01, 15, 47, 10, 5),
            StrategyResult::new("B", -0.20, 12, 47, 4, 5),
        ];
        let ranked = rank_strategies(&results);
        assert_eq!(ranked[0].result.name, "A");
        assert!(!ranked[0].passes_gate());
    }

    #[test]
    fn grid_annotation_reports_share_and_total() {
        let ranked = rank_strategies(&sample());
        assert_eq!(total_grid_size(&sample()), 63);
        let regime = &ranked[0];
        assert_eq!(regime.grid.grid_size, 36);
        assert_eq!(regime.grid.total_grid_size, 63);
        assert!((regime.grid.share_pct - 57.142_857).abs() < 0.001);
        let bench = &ranked[3];
        assert!(bench.result.is_benchmark());
        assert!((bench.grid.share_pct - 0.0).abs() < f64::EPSILON);
        assert!(bench.grid.note.contains("no parameter grid"));
    }

    #[test]
    fn selection_risk_note_grows_with_grid() {
        assert!(selection_risk_note(0).contains("benchmark"));
        assert!(selection_risk_note(1).contains("single"));
        assert!(selection_risk_note(15).contains("modest"));
        assert!(selection_risk_note(36).contains("material"));
        assert!(selection_risk_note(500).contains("high"));
    }

    #[test]
    fn ties_break_by_name_and_non_finite_goes_last() {
        let results = vec![
            StrategyResult::new("Zeta", 0.02, 12, 47, 20, 10),
            StrategyResult::new("Alpha", 0.02, 12, 47, 20, 10),
            StrategyResult::new("Broken", f64::NAN, 12, 47, 0, 0),
        ];
        let ranked = rank_strategies(&results);
        let names: Vec<&str> = ranked.iter().map(|e| e.result.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "Zeta", "Broken"]);
        assert!(!ranked[2].passes_gate());
    }

    #[test]
    fn delta_vs_benchmark_in_bps() {
        let delta = delta_vs_benchmark_bps(0.05, -0.10).expect("finite inputs");
        assert!((delta - 1_500.0).abs() < 0.001);
        assert!(delta_vs_benchmark_bps(f64::NAN, 0.0).is_none());
        assert!(delta_vs_benchmark_bps(0.0, f64::INFINITY).is_none());
    }

    #[test]
    fn table_shows_grid_gate_and_caveat_without_superiority_claim() {
        let table = render_ranking_table(&sample(), Some(-0.10));
        assert!(table.contains("36 of 63 combos"));
        assert!(table.contains("benchmark (no grid)"));
        assert!(table.contains("+5.00%"));
        assert!(table.contains("-4.00%"));
        assert!(table.contains("+1500 bps"));
        assert!(table.contains("positive OOS"));
        assert!(table.contains("non-positive OOS"));
        assert!(table.contains("descriptive only"));
        assert!(table.contains("does not establish"));
    }

    #[test]
    fn summary_counts_and_empty_input() {
        let summary = summarize(&sample());
        assert!(summary.contains("4 strategies"));
        assert!(summary.contains("2 positive, 2 non-positive"));
        assert!(summary.contains("63 parameter combinations"));
        assert_eq!(summarize(&[]), "No strategies to rank.");
        assert!(rank_strategies(&[]).is_empty());
        assert_eq!(format_return_pct(f64::NAN), "n/a");
    }
}
