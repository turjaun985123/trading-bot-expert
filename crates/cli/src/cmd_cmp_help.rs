//! Help text for the Step 5 `strategy-compare` and `walk-forward` commands.
//!
//! Step 5 compares strategy families on recorded BTCUSDT 15m data extended
//! to 12 months, using walk-forward folds: parameters are selected on each
//! train window only and scored out-of-sample (OOS) on the next test window.
//! A strategy passes only if its OOS compounded return is positive after
//! costs; negative results are reported as negative. Nothing here is a
//! profit or accuracy claim. Execution stays Binance Spot testnet-only: no
//! orders, no keys, live trading refused. Pure text logic: std only, no I/O.

// Dataset, fold, grid, regime, and cost defaults (Step 5 spec).
pub const DEFAULT_PROGRAM: &str = "trading-bot";
pub const SYMBOL: &str = "BTCUSDT";
pub const TIMEFRAME: &str = "15m";
pub const DATASET_START: &str = "2025-12-01";
pub const DATASET_END: &str = "2026-11-30";
pub const DATASET_CANDLES: usize = 35_040;
pub const TRAIN_DAYS: u32 = 30;
pub const TEST_DAYS: u32 = 7;
pub const STEP_DAYS: u32 = 7;
pub const FOLD_COUNT: usize = 47;
pub const MA_FAST_GRID: [usize; 4] = [5, 9, 12, 21];
pub const MA_SLOW_GRID: [usize; 4] = [21, 30, 50, 100];
pub const RSI_PERIODS: [usize; 2] = [7, 14];
pub const RSI_BUY_LEVELS: [u32; 3] = [25, 30, 35];
pub const RSI_EXIT_LEVELS: [u32; 2] = [50, 60];
pub const RSI_STOP_LOSS_BPS: u32 = 300;
pub const RSI_MAX_HOLD_BARS: usize = 96;
pub const REGIME_EMA_PERIOD: usize = 200;
pub const REGIME_EMA_SLOPE_BARS: usize = 96;
pub const REGIME_ADX_PERIOD: usize = 14;
pub const REGIME_ADX_MAX: u32 = 25;
pub const REGIME_ATR_PERIOD: usize = 14;
pub const REGIME_ATR_CLOSE_MAX: f64 = 0.004;
pub const DEFAULT_FEE_BPS: u32 = 10;
pub const DEFAULT_SLIPPAGE_BPS: u32 = 5;
pub const SENSITIVITY_BPS: [u32; 5] = [0, 5, 10, 15, 20];
// Notices shown in every Step 5 help page.
pub const SAFETY_NOTICE: &str = "Binance Spot TESTNET only. No API keys. \
    No orders are placed. Live trading is refused.";
pub const PASS_GATE: &str = "Pass gate: a strategy passes only if its \
    out-of-sample compounded return is positive after costs. Negative \
    results are reported as negative.";
pub const HONESTY_NOTICE: &str = "These commands measure strategies on \
    recorded past data. That is not a profit or accuracy claim, and past \
    out-of-sample results do not predict future returns.";

/// One of the Step 5 commands covered by this help module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpCommand {
    /// Compare all strategy families under one walk-forward protocol.
    StrategyCompare,
    /// Walk-forward evaluation with train-only parameter selection.
    WalkForward,
}

impl CmpCommand {
    /// Every Step 5 command, in index display order.
    pub const ALL: [Self; 2] = [Self::StrategyCompare, Self::WalkForward];

    /// Canonical command name as typed on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::StrategyCompare => "strategy-compare",
            Self::WalkForward => "walk-forward",
        }
    }

    /// Short one-line summary shown in the command index.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::StrategyCompare => "MA vs RSI vs RSI+regime vs buy-and-hold, walk-forward OOS",
            Self::WalkForward => "Train 30d / test 7d folds, params from train only",
        }
    }

    /// Accepted aliases for this command, excluding the canonical name.
    #[must_use]
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::StrategyCompare => &["compare", "cmp", "strategy_compare"],
            Self::WalkForward => &["wf", "walkforward"],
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

/// A strategy family compared in Step 5, plus the benchmark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpStrategy {
    /// Moving-average crossover over the fast/slow grid.
    MaCrossover,
    /// RSI mean-reversion without a regime filter.
    RsiMeanReversion,
    /// RSI mean-reversion gated by one regime filter at a time.
    RsiRegime,
    /// Buy-and-hold benchmark, scored per fold like the strategies.
    BuyAndHold,
}

impl CmpStrategy {
    /// Every compared family, in report display order.
    pub const ALL: [Self; 4] = [
        Self::MaCrossover,
        Self::RsiMeanReversion,
        Self::RsiRegime,
        Self::BuyAndHold,
    ];

    /// Short label used in tables and help text.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::MaCrossover => "ma-crossover",
            Self::RsiMeanReversion => "rsi",
            Self::RsiRegime => "rsi+regime",
            Self::BuyAndHold => "buy-and-hold",
        }
    }

    /// One-line description of the family's rule.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::MaCrossover => "Long while fast MA is above slow MA (fast < slow)",
            Self::RsiMeanReversion => "Buy RSI cross below level; exit on RSI, stop, or time",
            Self::RsiRegime => "RSI rule plus EMA-slope, ADX-ranging, or ATR gate",
            Self::BuyAndHold => "Hold through each test fold; benchmark, not a strategy",
        }
    }

    /// Number of parameter combinations searched on each train window.
    /// Buy-and-hold has no parameters, so it counts as one.
    #[must_use]
    pub fn combo_count(self) -> usize {
        match self {
            Self::MaCrossover => ma_pair_count(),
            Self::RsiMeanReversion => rsi_combo_count(),
            Self::RsiRegime => rsi_regime_combo_count(),
            Self::BuyAndHold => 1,
        }
    }
}

/// MA grid pairs with fast < slow: 4 x 4 minus the 21/21 pair = 15.
#[must_use]
pub fn ma_pair_count() -> usize {
    MA_FAST_GRID
        .iter()
        .flat_map(|fast| MA_SLOW_GRID.iter().map(move |slow| (*fast, *slow)))
        .filter(|(fast, slow)| fast < slow)
        .count()
}

/// RSI combinations: period x buy x exit = 2 x 3 x 2 = 12 (stop/hold fixed).
#[must_use]
pub fn rsi_combo_count() -> usize {
    RSI_PERIODS.len() * RSI_BUY_LEVELS.len() * RSI_EXIT_LEVELS.len()
}

/// RSI+regime combinations: the 12 RSI combos x 3 regime filters = 36.
#[must_use]
pub fn rsi_regime_combo_count() -> usize {
    rsi_combo_count() * 3
}

/// Normalise a program name, falling back to [`DEFAULT_PROGRAM`] if empty.
#[must_use]
pub fn program_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_PROGRAM
    } else {
        trimmed
    }
}

/// One-line summary of the shared Step 5 protocol and defaults.
#[must_use]
pub fn defaults_line() -> String {
    format!(
        "Defaults: {SYMBOL} {TIMEFRAME}, {DATASET_START}..{DATASET_END} \
         ({DATASET_CANDLES} candles), train {TRAIN_DAYS}d / test {TEST_DAYS}d / \
         step {STEP_DAYS}d ({FOLD_COUNT} folds), fees {DEFAULT_FEE_BPS}bps + \
         slippage {DEFAULT_SLIPPAGE_BPS}bps per side, long-only."
    )
}

/// One-line summary of the cost-sensitivity levels.
#[must_use]
pub fn sensitivity_line() -> String {
    format!(
        "Cost sensitivity re-scores OOS at total cost per side in \
         {SENSITIVITY_BPS:?} bps; the default model is {}bps/side.",
        DEFAULT_FEE_BPS + DEFAULT_SLIPPAGE_BPS
    )
}

/// Render the Step 5 command index help.
#[must_use]
pub fn index_help(program: &str) -> String {
    let program = program_name(program);
    let mut out = format!("Usage: {program} <command> [options]\n\n{SAFETY_NOTICE}\n");
    out.push_str("\nStep 5 commands (strategy depth):\n");
    for cmd in CmpCommand::ALL {
        out.push_str(&format!("  {:<18} {}\n", cmd.name(), cmd.summary()));
    }
    out.push_str("\nCompared families:\n");
    for strategy in CmpStrategy::ALL {
        out.push_str(&format!(
            "  {:<14} {} ({} combos)\n",
            strategy.label(),
            strategy.summary(),
            strategy.combo_count()
        ));
    }
    out.push_str(&format!(
        "\n{}\n{}\n\n{PASS_GATE}\n\n{HONESTY_NOTICE}\n\n\
         Run '{program} <command> --help' for options.\n",
        defaults_line(),
        sensitivity_line()
    ));
    out
}

/// Render help for one Step 5 command.
#[must_use]
pub fn command_help(program: &str, cmd: CmpCommand) -> String {
    match cmd {
        CmpCommand::StrategyCompare => strategy_compare_help(program),
        CmpCommand::WalkForward => walk_forward_help(program),
    }
}

/// Help for `strategy-compare`: families, grids, and the pass gate.
#[must_use]
pub fn strategy_compare_help(program: &str) -> String {
    let program = program_name(program);
    format!(
        "Usage: {program} strategy-compare [--data <path>] [--fee-bps <n>] \
         [--slippage-bps <n>] [--sensitivity]\n\n\
         Compare strategy families on recorded {SYMBOL} {TIMEFRAME} candles, \
         {DATASET_START}..{DATASET_END} ({DATASET_CANDLES} candles, Binance \
         public archive, checksum-verified), under one walk-forward protocol \
         so no family gets an easier test than another.\n\nFamilies:\n  \
         - ma-crossover ({} pairs): fast {MA_FAST_GRID:?} x slow \
         {MA_SLOW_GRID:?}, fast < slow.\n  \
         - rsi ({} combos): Wilder RSI period {RSI_PERIODS:?}, buy on a cross \
         below {RSI_BUY_LEVELS:?}, exit at RSI >= {RSI_EXIT_LEVELS:?}, a \
         {RSI_STOP_LOSS_BPS}bps stop-loss, or {RSI_MAX_HOLD_BARS} bars max hold.\n  \
         - rsi+regime ({} combos): the same RSI grid x one regime filter: \
         EMA{REGIME_EMA_PERIOD} slope up over {REGIME_EMA_SLOPE_BARS} bars, \
         ADX{REGIME_ADX_PERIOD} < {REGIME_ADX_MAX} (ranging), or \
         ATR{REGIME_ATR_PERIOD}/close <= {REGIME_ATR_CLOSE_MAX} (volatility gate).\n  \
         - buy-and-hold: benchmark per fold, no parameters.\n\nProtocol:\n  \
         - Folds: train {TRAIN_DAYS}d, test {TEST_DAYS}d, step {STEP_DAYS}d, \
         {FOLD_COUNT} folds; parameters selected on train only.\n  \
         - Long-only. Signals use closed bars only; fills at next bar's open.\n  \
         - Costs default to fees {DEFAULT_FEE_BPS}bps + slippage \
         {DEFAULT_SLIPPAGE_BPS}bps per side. {}\n\nOptions:\n  \
         --data <path>        Recorded CSV to compare on\n  \
         --fee-bps <n>        Fee per side in bps (default {DEFAULT_FEE_BPS})\n  \
         --slippage-bps <n>   Slippage per side in bps (default {DEFAULT_SLIPPAGE_BPS})\n  \
         --sensitivity        Also re-score at {SENSITIVITY_BPS:?} bps/side\n\n\
         {PASS_GATE} Beating buy-and-hold while still losing money is not a \
         pass. One pair, one timeframe, one 12-month span: a pass here does \
         not establish the strategy works elsewhere or later.\n\n\
         {HONESTY_NOTICE}\n\n{SAFETY_NOTICE}\n",
        ma_pair_count(),
        rsi_combo_count(),
        rsi_regime_combo_count(),
        sensitivity_line()
    )
}

/// Help for `walk-forward`: fold mechanics and honest limits.
#[must_use]
pub fn walk_forward_help(program: &str) -> String {
    let program = program_name(program);
    format!(
        "Usage: {program} walk-forward [--data <path>] [--train-days <n>] \
         [--test-days <n>] [--step-days <n>] [--fee-bps <n>] [--slippage-bps <n>]\n\n\
         Walk-forward evaluation on recorded {SYMBOL} {TIMEFRAME} candles \
         ({DATASET_START}..{DATASET_END}, {DATASET_CANDLES} candles).\n\nMethod:\n  \
         - Folds roll forward: train {TRAIN_DAYS}d, test {TEST_DAYS}d, step \
         {STEP_DAYS}d, {FOLD_COUNT} folds over the 12-month dataset.\n  \
         - Each family's parameter grid is searched on the train window only; \
         the winner is scored once on the next, unseen test window (OOS).\n  \
         - Test windows never influence parameter choice, so OOS compounding \
         across folds is the headline number, not the train score.\n  \
         - No look-ahead: signals use closed bars only, fill at next bar's \
         open. Long-only.\n  \
         - Costs default to fees {DEFAULT_FEE_BPS}bps + slippage \
         {DEFAULT_SLIPPAGE_BPS}bps per side. {}\n\nOptions:\n  \
         --data <path>        Recorded CSV to evaluate on\n  \
         --train-days <n>     Train window in days (default {TRAIN_DAYS})\n  \
         --test-days <n>      Test window in days (default {TEST_DAYS})\n  \
         --step-days <n>      Fold step in days (default {STEP_DAYS})\n  \
         --fee-bps <n>        Fee per side in bps (default {DEFAULT_FEE_BPS})\n  \
         --slippage-bps <n>   Slippage per side in bps (default {DEFAULT_SLIPPAGE_BPS})\n\n\
         {PASS_GATE} Larger grids search more combinations on train, so they \
         can overfit the train window harder; the OOS score is what counts, \
         and a negative OOS score is reported as negative.\n\n\
         {HONESTY_NOTICE}\n\n{SAFETY_NOTICE}\n",
        sensitivity_line()
    )
}

/// Help for an unknown command; never guesses, caller picks the exit code.
#[must_use]
pub fn unknown_command_help(program: &str, raw: &str) -> String {
    let program = program_name(program);
    let shown = raw.trim();
    let shown = if shown.is_empty() { "<empty>" } else { shown };
    let names: Vec<&str> = CmpCommand::ALL.iter().map(|cmd| cmd.name()).collect();
    format!(
        "Unknown command: {shown}\nAvailable Step 5 commands: {}.\n\
         Run '{program} --help' for the full index.\n",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_accepts_names_aliases_and_case() {
        let cmp = Some(CmpCommand::StrategyCompare);
        assert_eq!(CmpCommand::from_name("strategy-compare"), cmp);
        assert_eq!(CmpCommand::from_name(" CMP "), cmp);
        assert_eq!(
            CmpCommand::from_name("walk-forward"),
            Some(CmpCommand::WalkForward)
        );
        assert_eq!(CmpCommand::from_name("wf"), Some(CmpCommand::WalkForward));
        assert_eq!(CmpCommand::from_name(""), None);
        assert_eq!(CmpCommand::from_name("   "), None);
        assert_eq!(CmpCommand::from_name("live"), None);
        assert_eq!(CmpCommand::from_name("buy"), None);
    }

    #[test]
    fn grid_combo_counts_match_step5_spec() {
        assert_eq!(ma_pair_count(), 15);
        assert_eq!(rsi_combo_count(), 12);
        assert_eq!(rsi_regime_combo_count(), 36);
        let counts: Vec<usize> = CmpStrategy::ALL.iter().map(|s| s.combo_count()).collect();
        assert_eq!(counts, vec![15, 12, 36, 1]);
    }

    #[test]
    fn defaults_match_step5_spec() {
        assert_eq!((TRAIN_DAYS, TEST_DAYS, STEP_DAYS), (30, 7, 7));
        assert_eq!((FOLD_COUNT, DATASET_CANDLES), (47, 35_040));
        assert_eq!(
            (MA_FAST_GRID, MA_SLOW_GRID),
            ([5, 9, 12, 21], [21, 30, 50, 100])
        );
        assert_eq!((RSI_PERIODS, RSI_BUY_LEVELS), ([7, 14], [25, 30, 35]));
        assert_eq!(RSI_EXIT_LEVELS, [50, 60]);
        assert_eq!(DEFAULT_FEE_BPS + DEFAULT_SLIPPAGE_BPS, 15);
        assert_eq!(SENSITIVITY_BPS, [0, 5, 10, 15, 20]);
        assert!((REGIME_ATR_CLOSE_MAX - 0.004).abs() < f64::EPSILON);
        assert!(defaults_line().contains("BTCUSDT 15m"));
        assert!(defaults_line().contains("2025-12-01..2026-11-30"));
        assert!(sensitivity_line().contains("15bps/side"));
    }

    #[test]
    fn index_lists_commands_families_and_notices() {
        let help = index_help("trading-bot");
        for cmd in CmpCommand::ALL {
            assert!(help.contains(cmd.name()), "missing {}", cmd.name());
            assert!(help.contains(cmd.summary()));
        }
        for strategy in CmpStrategy::ALL {
            assert!(
                help.contains(strategy.label()),
                "missing {}",
                strategy.label()
            );
        }
        assert!(help.contains("TESTNET only"));
        assert!(help.contains("positive after costs"));
        assert!(help.contains("not a profit or accuracy claim"));
        assert!(help.contains("Usage: trading-bot <command>"));
    }

    #[test]
    fn strategy_compare_help_states_grids_and_gate() {
        let help = strategy_compare_help("");
        for needle in [
            "Usage: trading-bot strategy-compare",
            "ma-crossover (15 pairs)",
            "rsi (12 combos)",
            "rsi+regime (36 combos)",
            "buy-and-hold",
            "Wilder RSI",
            "300bps stop-loss",
            "96 bars max hold",
            "EMA200 slope up over 96 bars",
            "ADX14 < 25",
            "ATR14/close <= 0.004",
            "checksum-verified",
            "closed bars only",
            "next bar's open",
            "Long-only",
            "Negative results are reported as negative",
            "not a pass",
        ] {
            assert!(help.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn walk_forward_help_states_folds_and_limits() {
        let help = walk_forward_help("bot");
        for needle in [
            "Usage: bot walk-forward",
            "train 30d",
            "test 7d",
            "step 7d",
            "47 folds",
            "train window only",
            "No look-ahead",
            "overfit",
            "reported as negative",
            "35040 candles",
        ] {
            assert!(help.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn program_name_unknown_and_dispatch() {
        assert_eq!(program_name(""), DEFAULT_PROGRAM);
        assert_eq!(program_name(" my-bot "), "my-bot");
        let help = unknown_command_help("", "  moon  ");
        assert!(help.contains("Unknown command: moon"));
        assert!(help.contains("strategy-compare, walk-forward"));
        assert!(unknown_command_help("bot", "").contains("<empty>"));
        assert!(command_help("bot", CmpCommand::StrategyCompare).contains("strategy-compare"));
        assert!(command_help("bot", CmpCommand::WalkForward).contains("walk-forward"));
    }
}
