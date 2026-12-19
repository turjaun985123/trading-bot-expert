//! Step 5 strategy comparison engine: MA crossover vs RSI mean-reversion
//! vs RSI + regime filter vs buy-and-hold, through the same walk-forward
//! honesty gate as Step 4.
//!
//! Recorded BTCUSDT 15m data, 12 months (2025-12-01 to 2026-11-30,
//! 35,040 candles). Rolling train 30d / test 7d / step 7d (47 folds).
//! Parameters are selected on the train window only and evaluated
//! out-of-sample on the following test window. Long-only spot, signal on
//! a closed bar, fill at the next bar open, fees + slippage charged per
//! side. A strategy passes the gate only if its compounded
//! out-of-sample return is positive after costs. Negative results are
//! reported as negative; nothing here is a profit or accuracy claim.
//! Execution stays Binance Spot testnet-only: no orders, no keys.

use crate::wf_engine::{RecCandle, RunMetrics};

/// Regime filter kinds for the RSI + regime family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegimeKind {
    /// EMA200 slope up over the last 96 bars (one day).
    EmaSlope,
    /// ADX14 below 25 (ranging market, reversion-friendly).
    AdxRange,
    /// ATR14 / close at or below 0.004 (volatility gate).
    AtrGate,
}

impl RegimeKind {
    /// Short label used in reports.
    pub fn label(self) -> &'static str {
        match self {
            RegimeKind::EmaSlope => "ema-slope",
            RegimeKind::AdxRange => "adx-range",
            RegimeKind::AtrGate => "atr-gate",
        }
    }
}

/// One concrete parameter set from one strategy family grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StratParams {
    /// MA crossover: fast/slow SMA periods in bars.
    Ma {
        /// Fast SMA period.
        fast: usize,
        /// Slow SMA period.
        slow: usize,
    },
    /// RSI mean-reversion, optionally regime-gated.
    Rsi {
        /// Wilder RSI period.
        period: usize,
        /// Buy when RSI crosses below this level.
        buy: f64,
        /// Exit when RSI reaches this level.
        sell: f64,
        /// Stop-loss in bps below entry price.
        stop_bps: f64,
        /// Maximum holding time in bars.
        max_hold: usize,
        /// Optional regime filter; `None` is plain RSI reversion.
        regime: Option<RegimeKind>,
    },
    /// Buy-and-hold benchmark (no parameters).
    BuyHold,
}

impl StratParams {
    /// Human-readable parameter label for reports.
    pub fn label(&self) -> String {
        match self {
            StratParams::Ma { fast, slow } => format!("MA {fast}/{slow}"),
            StratParams::Rsi {
                period,
                buy,
                sell,
                regime,
                ..
            } => match regime {
                Some(kind) => format!(
                    "RSI p{period} buy{buy:.0} sell{sell:.0} {}",
                    kind.label()
                ),
                None => format!("RSI p{period} buy{buy:.0} sell{sell:.0}"),
            },
            StratParams::BuyHold => "buy-and-hold".to_string(),
        }
    }
}

/// Strategy families compared in Step 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// MA crossover baseline (15 pairs).
    Ma,
    /// RSI mean-reversion (12 combos).
    Rsi,
    /// RSI + regime filter (36 combos).
    RsiRegime,
    /// Buy-and-hold benchmark (1).
    BuyHold,
}

impl Family {
    /// Short family label used in reports and CLI selection.
    pub fn label(self) -> &'static str {
        match self {
            Family::Ma => "ma",
            Family::Rsi => "rsi",
            Family::RsiRegime => "rsi-regime",
            Family::BuyHold => "buy-hold",
        }
    }

    /// Parameter grid for this family, in deterministic selection order.
    pub fn grid(self) -> Vec<StratParams> {
        match self {
            Family::Ma => {
                let mut grid = Vec::new();
                for fast in [5_usize, 9, 12, 21] {
                    for slow in [21_usize, 30, 50, 100] {
                        if fast < slow {
                            grid.push(StratParams::Ma { fast, slow });
                        }
                    }
                }
                grid
            }
            Family::Rsi => rsi_grid(None),
            Family::RsiRegime => {
                let mut grid = Vec::new();
                for kind in [
                    RegimeKind::EmaSlope,
                    RegimeKind::AdxRange,
                    RegimeKind::AtrGate,
                ] {
                    grid.extend(rsi_grid(Some(kind)));
                }
                grid
            }
            Family::BuyHold => vec![StratParams::BuyHold],
        }
    }
}

fn rsi_grid(regime: Option<RegimeKind>) -> Vec<StratParams> {
    let mut grid = Vec::new();
    for period in [7_usize, 14] {
        for buy in [25.0_f64, 30.0, 35.0] {
            for sell in [50.0_f64, 60.0] {
                grid.push(StratParams::Rsi {
                    period,
                    buy,
                    sell,
                    stop_bps: 300.0,
                    max_hold: 96,
                    regime,
                });
            }
        }
    }
    grid
}

/// Precomputed indicator series over the full candle set. Indicators at
/// bar `i` use only data up to and including bar `i` (no look-ahead);
/// warmup history before a fold range is allowed, trades are not.
pub struct Indicators {
    sma: Vec<(usize, Vec<Option<f64>>)>,
    rsi: Vec<(usize, Vec<Option<f64>>)>,
    ema200: Vec<f64>,
    atr14: Vec<Option<f64>>,
    adx14: Vec<Option<f64>>,
}

impl Indicators {
    /// Compute all series Step 5 needs from recorded candles.
    pub fn compute(candles: &[RecCandle]) -> Self {
        let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
        let sma = [5_usize, 9, 12, 21, 30, 50, 100]
            .iter()
            .map(|&p| (p, sma_series(&closes, p)))
            .collect();
        let rsi = [7_usize, 14]
            .iter()
            .map(|&p| (p, rsi_series(&closes, p)))
            .collect();
        let (atr14, adx14) = atr_adx_series(candles, 14);
        Indicators {
            sma,
            rsi,
            ema200: ema_series(&closes, 200),
            atr14,
            adx14,
        }
    }

    fn sma_at(&self, period: usize, i: usize) -> Option<f64> {
        self.sma
            .iter()
            .find(|(p, _)| *p == period)
            .and_then(|(_, series)| series.get(i).copied().flatten())
    }

    fn rsi_at(&self, period: usize, i: usize) -> Option<f64> {
        self.rsi
            .iter()
            .find(|(p, _)| *p == period)
            .and_then(|(_, series)| series.get(i).copied().flatten())
    }

    fn regime_ok(&self, kind: RegimeKind, candles: &[RecCandle], i: usize) -> bool {
        match kind {
            RegimeKind::EmaSlope => {
                i >= 199 + 96 && self.ema200[i] > self.ema200[i - 96]
            }
            RegimeKind::AdxRange => matches!(self.adx14.get(i), Some(Some(adx)) if *adx < 25.0),
            RegimeKind::AtrGate => {
                matches!(self.atr14.get(i), Some(Some(atr)) if *atr / candles[i].close <= 0.004)
            }
        }
    }
}

fn sma_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; closes.len()];
    if period == 0 {
        return out;
    }
    let mut sum = 0.0_f64;
    for (i, close) in closes.iter().enumerate() {
        sum += close;
        if i >= period {
            sum -= closes[i - period];
        }
        if i + 1 >= period {
            out[i] = Some(sum / period as f64);
        }
    }
    out
}

/// Wilder RSI: seeded with the simple average of the first `period`
/// gains/losses, then Wilder smoothing. `None` before index `period`.
fn rsi_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; closes.len()];
    if period == 0 || closes.len() <= period {
        return out;
    }
    let mut gain_sum = 0.0_f64;
    let mut loss_sum = 0.0_f64;
    for i in 1..=period {
        let diff = closes[i] - closes[i - 1];
        gain_sum += diff.max(0.0);
        loss_sum += (-diff).max(0.0);
    }
    let mut avg_gain = gain_sum / period as f64;
    let mut avg_loss = loss_sum / period as f64;
    out[period] = Some(rsi_value(avg_gain, avg_loss));
    for i in (period + 1)..closes.len() {
        let diff = closes[i] - closes[i - 1];
        avg_gain = (avg_gain * (period - 1) as f64 + diff.max(0.0)) / period as f64;
        avg_loss = (avg_loss * (period - 1) as f64 + (-diff).max(0.0)) / period as f64;
        out[i] = Some(rsi_value(avg_gain, avg_loss));
    }
    out
}

fn rsi_value(avg_gain: f64, avg_loss: f64) -> f64 {
    if avg_loss == 0.0 {
        100.0
    } else {
        100.0 - 100.0 / (1.0 + avg_gain / avg_loss)
    }
}

fn ema_series(closes: &[f64], period: usize) -> Vec<f64> {
    let mut out = vec![0.0; closes.len()];
    if closes.is_empty() || period == 0 {
        return out;
    }
    let k = 2.0 / (period as f64 + 1.0);
    out[0] = closes[0];
    for i in 1..closes.len() {
        out[i] = closes[i] * k + out[i - 1] * (1.0 - k);
    }
    out
}

/// Wilder ATR and ADX. Seeded at index `period` with sums over bars
/// `1..=period`, then Wilder smoothing; ADX is the Wilder-smoothed DX,
/// seeded as the simple average of the first `period` DX values.
fn atr_adx_series(
    candles: &[RecCandle],
    period: usize,
) -> (Vec<Option<f64>>, Vec<Option<f64>>) {
    let n = candles.len();
    let mut atr = vec![None; n];
    let mut adx = vec![None; n];
    if period == 0 || n <= period {
        return (atr, adx);
    }
    let mut tr = vec![0.0_f64; n];
    let mut plus_dm = vec![0.0_f64; n];
    let mut minus_dm = vec![0.0_f64; n];
    for i in 1..n {
        let high = candles[i].high;
        let low = candles[i].low;
        let prev_close = candles[i - 1].close;
        tr[i] = (high - low)
            .max((high - prev_close).abs())
            .max((low - prev_close).abs());
        let up = high - candles[i - 1].high;
        let down = candles[i - 1].low - low;
        plus_dm[i] = if up > down && up > 0.0 { up } else { 0.0 };
        minus_dm[i] = if down > up && down > 0.0 { down } else { 0.0 };
    }
    let p = period as f64;
    let mut sum_tr: f64 = tr[1..=period].iter().sum();
    let mut sum_plus: f64 = plus_dm[1..=period].iter().sum();
    let mut sum_minus: f64 = minus_dm[1..=period].iter().sum();
    let mut dx_values: Vec<f64> = Vec::new();
    for i in period..n {
        if i > period {
            sum_tr = sum_tr - sum_tr / p + tr[i];
            sum_plus = sum_plus - sum_plus / p + plus_dm[i];
            sum_minus = sum_minus - sum_minus / p + minus_dm[i];
        }
        atr[i] = Some(sum_tr / p);
        let plus_di = if sum_tr > 0.0 {
            100.0 * sum_plus / sum_tr
        } else {
            0.0
        };
        let minus_di = if sum_tr > 0.0 {
            100.0 * sum_minus / sum_tr
        } else {
            0.0
        };
        let dx = if plus_di + minus_di > 0.0 {
            100.0 * (plus_di - minus_di).abs() / (plus_di + minus_di)
        } else {
            0.0
        };
        dx_values.push(dx);
        if dx_values.len() == period {
            adx[i] = Some(dx_values.iter().sum::<f64>() / p);
        } else if dx_values.len() > period {
            if let Some(prev) = adx[i - 1] {
                adx[i] = Some((prev * (p - 1.0) + dx) / p);
            }
        }
    }
    (atr, adx)
}

/// Evaluate one parameter set over `candles[start..end]`. Signal on a
/// closed bar, fill at the next bar open, cost charged per side, open
/// position force-closed at the range end close.
pub fn run_strategy_range(
    candles: &[RecCandle],
    ind: &Indicators,
    start: usize,
    end: usize,
    params: StratParams,
    cost_bps_per_side: f64,
) -> RunMetrics {
    let end = end.min(candles.len());
    let cost = cost_bps_per_side / 10_000.0;
    let mut equity = 1.0_f64;
    let mut entry: Option<(f64, usize)> = None;
    let mut trade_returns: Vec<f64> = Vec::new();
    let mut bar_returns: Vec<f64> = Vec::new();
    let mut peak = 1.0_f64;
    let mut max_drawdown = 0.0_f64;
    let mut prev_mark = 1.0_f64;

    for i in start..end {
        match entry {
            None => {
                if i + 1 < end && entry_signal(candles, ind, i, params, start) {
                    entry = Some((candles[i + 1].open * (1.0 + cost), i + 1));
                }
            }
            Some((entry_price, entry_bar)) => {
                if i + 1 < end && exit_signal(candles, ind, i, params, entry_price, entry_bar) {
                    let exit_price = candles[i + 1].open * (1.0 - cost);
                    let ret = exit_price / entry_price - 1.0;
                    equity *= 1.0 + ret;
                    trade_returns.push(ret);
                    entry = None;
                }
            }
        }
        let mark = match entry {
            Some((entry_price, _)) => equity * (candles[i].close * (1.0 - cost)) / entry_price,
            None => equity,
        };
        if prev_mark > 0.0 {
            bar_returns.push(mark / prev_mark - 1.0);
        }
        prev_mark = mark;
        if mark > peak {
            peak = mark;
        }
        let drawdown = mark / peak - 1.0;
        if drawdown < max_drawdown {
            max_drawdown = drawdown;
        }
    }
    if let Some((entry_price, _)) = entry {
        if end > start {
            let exit_price = candles[end - 1].close * (1.0 - cost);
            let ret = exit_price / entry_price - 1.0;
            equity *= 1.0 + ret;
            trade_returns.push(ret);
        }
    }

    let trades = trade_returns.len();
    let wins = trade_returns.iter().filter(|ret| **ret > 0.0).count();
    let gross_win: f64 = trade_returns.iter().filter(|ret| **ret > 0.0).sum();
    let gross_loss: f64 = trade_returns.iter().filter(|ret| **ret <= 0.0).sum();
    let profit_factor = if gross_loss == 0.0 {
        if gross_win > 0.0 {
            f64::INFINITY
        } else {
            0.0
        }
    } else {
        gross_win / gross_loss.abs()
    };
    RunMetrics {
        ret: equity - 1.0,
        trades,
        wins,
        win_rate: if trades > 0 {
            wins as f64 / trades as f64
        } else {
            0.0
        },
        expectancy: if trades > 0 {
            trade_returns.iter().sum::<f64>() / trades as f64
        } else {
            0.0
        },
        profit_factor,
        max_drawdown,
        sharpe: sharpe_annualised(&bar_returns),
    }
}

fn entry_signal(
    candles: &[RecCandle],
    ind: &Indicators,
    i: usize,
    params: StratParams,
    range_start: usize,
) -> bool {
    match params {
        StratParams::Ma { fast, slow } => {
            if i == 0 {
                return false;
            }
            match (
                ind.sma_at(fast, i - 1),
                ind.sma_at(slow, i - 1),
                ind.sma_at(fast, i),
                ind.sma_at(slow, i),
            ) {
                (Some(f0), Some(s0), Some(f1), Some(s1)) => f0 <= s0 && f1 > s1,
                _ => false,
            }
        }
        StratParams::Rsi {
            period,
            buy,
            regime,
            ..
        } => {
            if i == 0 {
                return false;
            }
            let crossed = match (ind.rsi_at(period, i - 1), ind.rsi_at(period, i)) {
                (Some(prev), Some(cur)) => prev >= buy && cur < buy,
                _ => false,
            };
            crossed
                && match regime {
                    None => true,
                    Some(kind) => ind.regime_ok(kind, candles, i),
                }
        }
        StratParams::BuyHold => i == range_start,
    }
}

fn exit_signal(
    candles: &[RecCandle],
    ind: &Indicators,
    i: usize,
    params: StratParams,
    entry_price: f64,
    entry_bar: usize,
) -> bool {
    match params {
        StratParams::Ma { fast, slow } => {
            if i == 0 {
                return false;
            }
            match (
                ind.sma_at(fast, i - 1),
                ind.sma_at(slow, i - 1),
                ind.sma_at(fast, i),
                ind.sma_at(slow, i),
            ) {
                (Some(f0), Some(s0), Some(f1), Some(s1)) => f0 >= s0 && f1 < s1,
                _ => false,
            }
        }
        StratParams::Rsi {
            period,
            sell,
            stop_bps,
            max_hold,
            ..
        } => {
            let rsi_exit = matches!(ind.rsi_at(period, i), Some(rsi) if rsi >= sell);
            let stop_exit = candles[i].close <= entry_price * (1.0 - stop_bps / 10_000.0);
            let hold_exit = i.saturating_sub(entry_bar) >= max_hold;
            rsi_exit || stop_exit || hold_exit
        }
        StratParams::BuyHold => false,
    }
}

fn sharpe_annualised(bar_returns: &[f64]) -> f64 {
    if bar_returns.len() < 2 {
        return 0.0;
    }
    let n = bar_returns.len() as f64;
    let mean = bar_returns.iter().sum::<f64>() / n;
    let variance = bar_returns
        .iter()
        .map(|ret| (ret - mean) * (ret - mean))
        .sum::<f64>()
        / (n - 1.0);
    let std_dev = variance.sqrt();
    if std_dev == 0.0 {
        return 0.0;
    }
    // 15m bars: 96 per day, 365 days per year, zero risk-free rate.
    mean / std_dev * (96.0_f64 * 365.0).sqrt()
}

/// One walk-forward fold for one family.
#[derive(Debug, Clone, PartialEq)]
pub struct StratFold {
    /// Zero-based fold index.
    pub fold: usize,
    /// Train window start candle index.
    pub train_start: usize,
    /// Test window start candle index.
    pub test_start: usize,
    /// Parameters chosen on train only.
    pub chosen: StratParams,
    /// In-sample (train) net return of the chosen parameters.
    pub train_return: f64,
    /// Out-of-sample (test) metrics of the chosen parameters.
    pub oos: RunMetrics,
    /// Buy-and-hold return over the same test window, after costs.
    pub benchmark_return: f64,
}

/// Walk-forward summary for one family.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilySummary {
    /// Family evaluated.
    pub family: Family,
    /// Grid size (combinations tried per fold).
    pub grid_size: usize,
    /// Per-fold results.
    pub folds: Vec<StratFold>,
    /// Compounded out-of-sample return across folds.
    pub oos_compounded: f64,
    /// Compounded buy-and-hold return across the same test windows.
    pub benchmark_compounded: f64,
    /// Total out-of-sample trades.
    pub trades: usize,
    /// Total out-of-sample winning trades.
    pub wins: usize,
    /// Folds with positive out-of-sample return.
    pub positive_folds: usize,
    /// Mean in-sample minus out-of-sample return gap per fold.
    pub mean_is_oos_gap: f64,
    /// Distinct chosen parameter sets across folds.
    pub distinct_params: usize,
    /// Pass gate: OOS compounded positive after costs.
    pub passed: bool,
}

/// Rolling walk-forward for one family: train `train_bars`, test
/// `test_bars`, advance by `step_bars`; parameters selected by train
/// return only, deterministic tie-break by grid order.
pub fn walk_forward_family(
    candles: &[RecCandle],
    ind: &Indicators,
    family: Family,
    train_bars: usize,
    test_bars: usize,
    step_bars: usize,
    cost_bps_per_side: f64,
) -> FamilySummary {
    let grid = family.grid();
    let mut folds = Vec::new();
    let mut start = 0_usize;
    while start + train_bars + test_bars <= candles.len() {
        let test_start = start + train_bars;
        let mut best: Option<(f64, StratParams)> = None;
        for params in &grid {
            let train = run_strategy_range(
                candles,
                ind,
                start,
                test_start,
                *params,
                cost_bps_per_side,
            );
            let better = match best {
                None => true,
                Some((best_ret, _)) => train.ret > best_ret,
            };
            if better {
                best = Some((train.ret, *params));
            }
        }
        if let Some((train_return, chosen)) = best {
            let oos = run_strategy_range(
                candles,
                ind,
                test_start,
                test_start + test_bars,
                chosen,
                cost_bps_per_side,
            );
            let benchmark = run_strategy_range(
                candles,
                ind,
                test_start,
                test_start + test_bars,
                StratParams::BuyHold,
                cost_bps_per_side,
            );
            folds.push(StratFold {
                fold: folds.len(),
                train_start: start,
                test_start,
                chosen,
                train_return,
                oos,
                benchmark_return: benchmark.ret,
            });
        }
        if step_bars == 0 {
            break;
        }
        start += step_bars;
    }

    let oos_compounded = folds.iter().fold(1.0, |acc, f| acc * (1.0 + f.oos.ret)) - 1.0;
    let benchmark_compounded = folds
        .iter()
        .fold(1.0, |acc, f| acc * (1.0 + f.benchmark_return))
        - 1.0;
    let trades: usize = folds.iter().map(|f| f.oos.trades).sum();
    let wins: usize = folds.iter().map(|f| f.oos.wins).sum();
    let positive_folds = folds.iter().filter(|f| f.oos.ret > 0.0).count();
    let mean_is_oos_gap = if folds.is_empty() {
        0.0
    } else {
        folds
            .iter()
            .map(|f| f.train_return - f.oos.ret)
            .sum::<f64>()
            / folds.len() as f64
    };
    let mut labels: Vec<String> = folds.iter().map(|f| f.chosen.label()).collect();
    labels.sort();
    labels.dedup();
    FamilySummary {
        family,
        grid_size: grid.len(),
        distinct_params: labels.len(),
        passed: oos_compounded > 0.0,
        folds,
        oos_compounded,
        benchmark_compounded,
        trades,
        wins,
        positive_folds,
        mean_is_oos_gap,
    }
}

/// Cost sensitivity for one family: compounded OOS at each total cost
/// per side, re-running the whole walk-forward (selection sees the
/// same cost level on train).
pub fn family_sensitivity(
    candles: &[RecCandle],
    ind: &Indicators,
    family: Family,
    train_bars: usize,
    test_bars: usize,
    step_bars: usize,
    costs_bps: &[f64],
) -> Vec<(f64, f64)> {
    costs_bps
        .iter()
        .map(|cost| {
            let summary =
                walk_forward_family(candles, ind, family, train_bars, test_bars, step_bars, *cost);
            (*cost, summary.oos_compounded)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wf_engine::{count_gaps, parse_recorded_csv, sha256_hex};

    const RECORDED: &str = include_str!("../../../data/btcusdt_15m_recorded.csv");
    const BARS_PER_DAY: usize = 96;

    fn load() -> (Vec<RecCandle>, Indicators) {
        let candles = parse_recorded_csv(RECORDED).expect("recorded csv parses");
        let ind = Indicators::compute(&candles);
        (candles, ind)
    }

    #[test]
    fn dataset_is_twelve_months_no_gaps() {
        let (candles, _) = load();
        assert_eq!(candles.len(), 35_040);
        assert_eq!(count_gaps(&candles, 900_000), 0);
        assert_eq!(
            sha256_hex(RECORDED.as_bytes()),
            "c9a96984ce4b62734d082091c1778f9b5292aef49c9f6c383292210d2c0a6251"
        );
    }

    #[test]
    fn grid_sizes_are_fixed() {
        assert_eq!(Family::Ma.grid().len(), 15);
        assert_eq!(Family::Rsi.grid().len(), 12);
        assert_eq!(Family::RsiRegime.grid().len(), 36);
        assert_eq!(Family::BuyHold.grid().len(), 1);
    }

    #[test]
    fn rsi_stays_in_bounds() {
        let (candles, ind) = load();
        for period in [7_usize, 14] {
            for i in 0..candles.len() {
                if let Some(rsi) = ind.rsi_at(period, i) {
                    assert!((0.0..=100.0).contains(&rsi), "rsi={rsi} at {i}");
                }
            }
        }
    }

    #[test]
    fn walk_forward_forty_seven_folds_each_family() {
        let (candles, ind) = load();
        for family in [Family::Ma, Family::Rsi, Family::RsiRegime, Family::BuyHold] {
            let summary = walk_forward_family(
                &candles,
                &ind,
                family,
                30 * BARS_PER_DAY,
                7 * BARS_PER_DAY,
                7 * BARS_PER_DAY,
                15.0,
            );
            assert_eq!(summary.folds.len(), 47, "family {}", family.label());
            assert_eq!(summary.passed, summary.oos_compounded > 0.0);
        }
    }

    #[test]
    fn measured_oos_ranges_step5() {
        // Coordinator reference check on the 12-month recorded dataset
        // (2025-12-01..2026-11-30), 47 folds, 15 bps/side:
        // MA about -53.9%, RSI about -53.3%, RSI+regime about -21.7%,
        // buy-and-hold about -41.5%. All families FAIL the pass gate
        // (OOS positive after costs). Bands are sanity ranges; exact
        // figures live in docs/RESULTS_STEP5.md and CLI output.
        let (candles, ind) = load();
        let run = |family: Family| {
            walk_forward_family(
                &candles,
                &ind,
                family,
                30 * BARS_PER_DAY,
                7 * BARS_PER_DAY,
                7 * BARS_PER_DAY,
                15.0,
            )
        };
        let ma = run(Family::Ma);
        assert!(ma.oos_compounded > -0.58 && ma.oos_compounded < -0.50, "ma={}", ma.oos_compounded);
        assert!(!ma.passed);
        let rsi = run(Family::Rsi);
        assert!(rsi.oos_compounded > -0.58 && rsi.oos_compounded < -0.49, "rsi={}", rsi.oos_compounded);
        assert!(!rsi.passed);
        let regime = run(Family::RsiRegime);
        assert!(
            regime.oos_compounded > -0.26 && regime.oos_compounded < -0.18,
            "regime={}",
            regime.oos_compounded
        );
        assert!(!regime.passed);
        // Regime filter loses materially less than plain RSI and than
        // buy-and-hold on this period, but still fails the gate.
        assert!(regime.oos_compounded > rsi.oos_compounded);
        assert!(regime.oos_compounded > regime.benchmark_compounded);
        assert!(
            regime.benchmark_compounded > -0.45 && regime.benchmark_compounded < -0.38,
            "bh={}",
            regime.benchmark_compounded
        );
    }
}
