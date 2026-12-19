//! Help text for the Step 4 walk-forward and dataset commands.
//!
//! Step 4 adds recorded-data backtest depth: walk-forward evaluation
//! over real recorded BTCUSDT 15m candles, plus dataset inspection.
//! Parameters are selected on each train window only and scored on
//! the following out-of-sample (OOS) test window, so reported numbers
//! are measurements over past data, never a profit/accuracy claim.
//! Safety: Binance Spot TESTNET only for any execution path, no API
//! keys, no orders from these commands, live trading refused. The
//! recorded dataset is from the public `data.binance.vision` archive.
//! Pure text logic: std only, no I/O, no panics on malformed input.

/// Default program name shown in usage lines when none is supplied.
pub const DEFAULT_PROGRAM: &str = "trading-bot";
/// Default trading pair for the recorded dataset and walk-forward.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
/// Default candle timeframe for the recorded dataset.
pub const DEFAULT_TIMEFRAME: &str = "15m";
/// Default recorded-dataset path, relative to the repo root.
pub const DEFAULT_DATASET_PATH: &str = "data/btcusdt_15m_recorded.csv";
/// Public archive the recorded dataset was taken from.
pub const DATASET_SOURCE: &str = "data.binance.vision";
/// Coverage of the recorded dataset, as integrated by the coordinator.
pub const DATASET_COVERAGE: &str = "Sep-Nov 2026";
/// Number of recorded 15m candles in the integrated dataset.
pub const DATASET_CANDLES: usize = 8_736;
/// Walk-forward train window length, in days.
pub const TRAIN_DAYS: u32 = 30;
/// Walk-forward out-of-sample test window length, in days.
pub const TEST_DAYS: u32 = 7;
/// Walk-forward step between successive folds, in days.
pub const STEP_DAYS: u32 = 7;
/// Fast moving-average periods in the parameter grid.
pub const FAST_GRID: [usize; 4] = [5, 9, 12, 21];
/// Slow moving-average periods in the parameter grid.
pub const SLOW_GRID: [usize; 4] = [21, 30, 50, 100];
/// Default fee charged per side, in basis points.
pub const DEFAULT_FEE_BPS: u32 = 10;
/// Default slippage charged per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS: u32 = 5;
/// Total-cost-per-side levels, in bps, for sensitivity runs.
pub const SENSITIVITY_BPS: [u32; 5] = [0, 5, 10, 15, 20];
/// Safety notice shown at the top of the command index.
pub const SAFETY_NOTICE: &str = "Binance Spot TESTNET only. No API keys. \
    No orders are placed. Live trading is refused.";
/// Honesty notice: measured past results only, with their limits.
pub const HONESTY_NOTICE: &str = "Walk-forward output is a measurement over \
    recorded past data. It is not a profit or accuracy claim, and past \
    out-of-sample results do not predict future returns.";

/// One of the Step 4 walk-forward / dataset commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WfCommand {
    /// Run the walk-forward evaluation over the recorded dataset.
    WalkForward,
    /// Show recorded-dataset provenance, coverage, and integrity.
    Dataset,
    /// Re-score the walk-forward across total-cost sensitivity levels.
    Sensitivity,
}

impl WfCommand {
    /// Every Step 4 command, in index display order.
    pub const ALL: [Self; 3] = [Self::WalkForward, Self::Dataset, Self::Sensitivity];

    /// Canonical command name as typed on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::WalkForward => "walk-forward",
            Self::Dataset => "dataset",
            Self::Sensitivity => "sensitivity",
        }
    }

    /// Short one-line summary shown in the command index.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::WalkForward => "Train/test MA grid walk-forward on recorded data",
            Self::Dataset => "Show recorded dataset source, coverage, and checks",
            Self::Sensitivity => "Walk-forward OOS score across cost levels (bps/side)",
        }
    }

    /// Accepted aliases for this command, excluding the canonical name.
    #[must_use]
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::WalkForward => &["wf", "walkforward"],
            Self::Dataset => &["data", "dataset-info"],
            Self::Sensitivity => &["sens", "cost-sensitivity"],
        }
    }

    /// Look up by canonical name or alias; trims and ignores ASCII case.
    /// Returns `None` for empty or unknown input instead of guessing.
    #[must_use]
    pub fn from_name(raw: &str) -> Option<Self> {
        let needle = raw.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return None;
        }
        Self::ALL
            .into_iter()
            .find(|cmd| cmd.name() == needle || cmd.aliases().iter().any(|a| *a == needle))
    }
}

/// Normalise a program name for usage lines, falling back to
/// [`DEFAULT_PROGRAM`] when empty so usage lines are never blank.
#[must_use]
pub fn program_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_PROGRAM
    } else {
        trimmed
    }
}

/// One-line summary of the default walk-forward configuration.
#[must_use]
pub fn defaults_line() -> String {
    format!(
        "Defaults: {DEFAULT_SYMBOL} {DEFAULT_TIMEFRAME}, train {TRAIN_DAYS}d / \
         test {TEST_DAYS}d / step {STEP_DAYS}d, fast {FAST_GRID:?}, slow \
         {SLOW_GRID:?} (fast < slow), fees {DEFAULT_FEE_BPS}bps + slippage \
         {DEFAULT_SLIPPAGE_BPS}bps per side, long-only."
    )
}

/// Render the Step 4 command index help.
#[must_use]
pub fn index_help(program: &str) -> String {
    let program = program_name(program);
    let mut out = format!("Usage: {program} <command> [options]\n\n{SAFETY_NOTICE}\n");
    out.push_str("\nStep 4 commands (recorded-data backtest depth):\n");
    for cmd in WfCommand::ALL {
        out.push_str(&format!("  {:<14} {}\n", cmd.name(), cmd.summary()));
    }
    out.push_str(&format!(
        "\n{}\n\n{HONESTY_NOTICE}\n\nRun '{program} <command> --help' for options.\n",
        defaults_line()
    ));
    out
}

/// Render help for one command.
#[must_use]
pub fn command_help(program: &str, cmd: WfCommand) -> String {
    match cmd {
        WfCommand::WalkForward => walk_forward_help(program),
        WfCommand::Dataset => dataset_help(program),
        WfCommand::Sensitivity => sensitivity_help(program),
    }
}

/// Help for `walk-forward`: method, defaults, and honest limits.
#[must_use]
pub fn walk_forward_help(program: &str) -> String {
    let program = program_name(program);
    format!(
        "Usage: {program} walk-forward [--data <path>] [--train-days <n>] \
         [--test-days <n>] [--step-days <n>] [--fee-bps <n>] [--slippage-bps <n>]\n\n\
         Walk-forward evaluation on recorded {DEFAULT_SYMBOL} {DEFAULT_TIMEFRAME} \
         candles ({DATASET_COVERAGE}, {DATASET_CANDLES} candles, source \
         {DATASET_SOURCE}).\n\nMethod:\n  \
         - Folds roll forward: train {TRAIN_DAYS}d, test {TEST_DAYS}d, step {STEP_DAYS}d.\n  \
         - MA grid fast {FAST_GRID:?} x slow {SLOW_GRID:?}, fast < slow; the pair \
         is selected on the train window only.\n  \
         - The selected pair is scored once on the next, unseen test window (OOS).\n  \
         - No look-ahead: signals use closed bars only, fill at next bar's open. \
         Long-only.\n  \
         - Costs default to fees {DEFAULT_FEE_BPS}bps + slippage \
         {DEFAULT_SLIPPAGE_BPS}bps per side.\n\nOptions:\n  \
         --data <path>        Recorded CSV (default {DEFAULT_DATASET_PATH})\n  \
         --train-days <n>     Train window in days (default {TRAIN_DAYS})\n  \
         --test-days <n>      Test window in days (default {TEST_DAYS})\n  \
         --step-days <n>      Fold step in days (default {STEP_DAYS})\n  \
         --fee-bps <n>        Fee per side in bps (default {DEFAULT_FEE_BPS})\n  \
         --slippage-bps <n>   Slippage per side in bps (default {DEFAULT_SLIPPAGE_BPS})\n\n\
         {HONESTY_NOTICE} Coordinator check on this dataset: 8 folds, OOS \
         compounded about -18% at 15bps/side versus buy-and-hold about -24% over \
         the same span. That is a measured loss, reported as-is; it is not \
         evidence the strategy will profit.\n\n{SAFETY_NOTICE}\n"
    )
}

/// Help for `dataset`: provenance and integrity, no trading.
#[must_use]
pub fn dataset_help(program: &str) -> String {
    let program = program_name(program);
    format!(
        "Usage: {program} dataset [--data <path>]\n\n\
         Show provenance and integrity for the recorded candle dataset used by \
         walk-forward and sensitivity.\n\nDefault dataset: {DEFAULT_DATASET_PATH}\n  \
         - Symbol / timeframe: {DEFAULT_SYMBOL} {DEFAULT_TIMEFRAME}\n  \
         - Coverage: {DATASET_COVERAGE} ({DATASET_CANDLES} candles)\n  \
         - Source: public archive {DATASET_SOURCE} (no account, no keys)\n  \
         - Checks: candle count, time ordering, gaps, and a checksum so a \
         changed file is visible before any backtest trusts it.\n\nOptions:\n  \
         --data <path>   Recorded CSV to inspect (default {DEFAULT_DATASET_PATH})\n\n\
         This command only reads a local file. It places no orders and makes no \
         claim beyond the recorded span: three months of one pair on one \
         timeframe cannot establish that a strategy works elsewhere.\n\n\
         {SAFETY_NOTICE}\n"
    )
}

/// Help for `sensitivity`: OOS score across total-cost levels.
#[must_use]
pub fn sensitivity_help(program: &str) -> String {
    let program = program_name(program);
    format!(
        "Usage: {program} sensitivity [--data <path>]\n\n\
         Re-score the walk-forward OOS result at each total-cost-per-side level \
         in {SENSITIVITY_BPS:?} bps, holding train-selected parameters and folds \
         fixed. The default cost model ({DEFAULT_FEE_BPS}bps fees + \
         {DEFAULT_SLIPPAGE_BPS}bps slippage) is the 15bps/side level.\n\nOptions:\n  \
         --data <path>   Recorded CSV (default {DEFAULT_DATASET_PATH})\n\n\
         Reading the table: if the OOS result only survives at 0bps, it does not \
         survive real trading costs. Higher levels are stress checks, not \
         forecasts of actual fees or fills.\n\n{HONESTY_NOTICE}\n\n{SAFETY_NOTICE}\n"
    )
}

/// Help for an unknown command name, listing what is available.
/// Never guesses a correction; the caller decides the exit code.
#[must_use]
pub fn unknown_command_help(program: &str, raw: &str) -> String {
    let program = program_name(program);
    let shown = raw.trim();
    let shown = if shown.is_empty() { "<empty>" } else { shown };
    let names: Vec<&str> = WfCommand::ALL.iter().map(|cmd| cmd.name()).collect();
    format!(
        "Unknown command: {shown}\nAvailable Step 4 commands: {}.\n\
         Run '{program} --help' for the full index.\n",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_accepts_names_aliases_and_case() {
        assert_eq!(
            WfCommand::from_name("walk-forward"),
            Some(WfCommand::WalkForward)
        );
        assert_eq!(WfCommand::from_name(" WF "), Some(WfCommand::WalkForward));
        assert_eq!(WfCommand::from_name("Data"), Some(WfCommand::Dataset));
        assert_eq!(
            WfCommand::from_name("cost-sensitivity"),
            Some(WfCommand::Sensitivity)
        );
    }

    #[test]
    fn lookup_rejects_empty_and_unknown() {
        assert_eq!(WfCommand::from_name(""), None);
        assert_eq!(WfCommand::from_name("   "), None);
        assert_eq!(WfCommand::from_name("live"), None);
        assert_eq!(WfCommand::from_name("buy"), None);
    }

    #[test]
    fn index_lists_every_command_and_notices() {
        let help = index_help("trading-bot");
        for cmd in WfCommand::ALL {
            assert!(help.contains(cmd.name()), "missing {}", cmd.name());
            assert!(help.contains(cmd.summary()));
        }
        assert!(help.contains("TESTNET only"));
        assert!(help.contains("not a profit or accuracy claim"));
        assert!(help.contains("Usage: trading-bot <command>"));
    }

    #[test]
    fn walk_forward_help_states_method_and_measured_loss() {
        let help = walk_forward_help("");
        for needle in [
            "Usage: trading-bot walk-forward",
            "train 30d",
            "test 7d",
            "fast < slow",
            "No look-ahead",
            "next bar's open",
            "Long-only",
            "-18%",
            "-24%",
            DEFAULT_DATASET_PATH,
        ] {
            assert!(help.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn dataset_help_states_provenance_and_limits() {
        let help = dataset_help("bot");
        assert!(help.contains("Usage: bot dataset"));
        assert!(help.contains(DATASET_SOURCE));
        assert!(help.contains("8736 candles"));
        assert!(help.contains("Sep-Nov 2026"));
        assert!(help.contains("no keys"));
        assert!(help.contains("places no orders"));
    }

    #[test]
    fn sensitivity_help_lists_all_cost_levels() {
        let help = sensitivity_help("bot");
        for bps in SENSITIVITY_BPS {
            assert!(help.contains(&bps.to_string()), "missing {bps}bps");
        }
        assert!(help.contains("15bps/side"));
        assert!(help.contains("not forecasts"));
    }

    #[test]
    fn defaults_match_step4_spec() {
        assert_eq!((TRAIN_DAYS, TEST_DAYS, STEP_DAYS), (30, 7, 7));
        assert_eq!(FAST_GRID, [5, 9, 12, 21]);
        assert_eq!(SLOW_GRID, [21, 30, 50, 100]);
        assert_eq!(DEFAULT_FEE_BPS + DEFAULT_SLIPPAGE_BPS, 15);
        assert!(SENSITIVITY_BPS.contains(&15));
        assert!(defaults_line().contains("BTCUSDT 15m"));
        assert!(defaults_line().contains("long-only"));
    }

    #[test]
    fn program_name_unknown_and_dispatch() {
        assert_eq!(program_name(""), DEFAULT_PROGRAM);
        assert_eq!(program_name(" my-bot "), "my-bot");
        let help = unknown_command_help("", "  moon  ");
        assert!(help.contains("Unknown command: moon"));
        assert!(help.contains("walk-forward, dataset, sensitivity"));
        assert!(unknown_command_help("bot", "").contains("<empty>"));
        assert!(command_help("bot", WfCommand::WalkForward).contains("walk-forward"));
        assert!(command_help("bot", WfCommand::Dataset).contains("dataset"));
        assert!(command_help("bot", WfCommand::Sensitivity).contains("sensitivity"));
    }
}
