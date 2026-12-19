//! Walk-forward engine over recorded candles (Step 4).
//!
//! Rolling train/test splits: MA fast/slow parameters are selected on the
//! train window only and evaluated out-of-sample on the following test
//! window. Long-only, signal on a closed bar, fill at the next bar open,
//! cost (fees + slippage) charged per side. No look-ahead: the moving
//! averages at bar `i` use closes up to and including `i`, and fills happen
//! at bar `i + 1` open. Results are measured on the named recorded period
//! only and are not a profit or accuracy claim.

/// One recorded 15m candle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecCandle {
    /// Candle open time, milliseconds since epoch (UTC).
    pub open_time_ms: i64,
    /// Open price.
    pub open: f64,
    /// High price.
    pub high: f64,
    /// Low price.
    pub low: f64,
    /// Close price.
    pub close: f64,
    /// Base-asset volume.
    pub volume: f64,
}

/// Metrics for one evaluated range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunMetrics {
    /// Compounded net return as a fraction (0.01 = 1%).
    pub ret: f64,
    /// Closed trades (including a force-close at range end).
    pub trades: usize,
    /// Trades with positive net return.
    pub wins: usize,
    /// Win rate as a fraction; 0 when there are no trades.
    pub win_rate: f64,
    /// Mean trade return as a fraction; 0 when there are no trades.
    pub expectancy: f64,
    /// Gross win sum over gross loss sum; `f64::INFINITY` if no losses.
    pub profit_factor: f64,
    /// Worst peak-to-trough drawdown as a negative fraction.
    pub max_drawdown: f64,
    /// Annualised Sharpe of per-bar equity returns. Assumption: 15m bars,
    /// 96 bars/day, 365 days/year, zero risk-free rate.
    pub sharpe: f64,
}

/// One walk-forward fold: parameters chosen on train, scored on test.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldResult {
    /// Zero-based fold index.
    pub fold: usize,
    /// Train window start candle index.
    pub train_start: usize,
    /// Test window start candle index.
    pub test_start: usize,
    /// Chosen fast MA period (train-selected).
    pub fast: usize,
    /// Chosen slow MA period (train-selected).
    pub slow: usize,
    /// In-sample (train) net return of the chosen parameters.
    pub train_return: f64,
    /// Out-of-sample (test) metrics of the chosen parameters.
    pub oos: RunMetrics,
}

/// MA parameter grid: fast in [5, 9, 12, 21], slow in [21, 30, 50, 100],
/// fast < slow.
pub fn param_grid() -> Vec<(usize, usize)> {
    let mut grid = Vec::new();
    for fast in [5_usize, 9, 12, 21] {
        for slow in [21_usize, 30, 50, 100] {
            if fast < slow {
                grid.push((fast, slow));
            }
        }
    }
    grid
}

/// Parse the recorded CSV format
/// `open_time_ms,open,high,low,close,volume` with a header line.
pub fn parse_recorded_csv(text: &str) -> Result<Vec<RecCandle>, String> {
    let mut candles = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("open_time_ms") {
            continue;
        }
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() != 6 {
            return Err(format!(
                "line {}: expected 6 fields, got {}",
                line_no + 1,
                fields.len()
            ));
        }
        let parse_f = |idx: usize| -> Result<f64, String> {
            fields[idx]
                .parse::<f64>()
                .map_err(|_| format!("line {}: bad number {:?}", line_no + 1, fields[idx]))
        };
        candles.push(RecCandle {
            open_time_ms: fields[0]
                .parse::<i64>()
                .map_err(|_| format!("line {}: bad open_time_ms", line_no + 1))?,
            open: parse_f(1)?,
            high: parse_f(2)?,
            low: parse_f(3)?,
            close: parse_f(4)?,
            volume: parse_f(5)?,
        });
    }
    if candles.is_empty() {
        return Err("no candles parsed".to_string());
    }
    Ok(candles)
}

/// Count spacing gaps: consecutive open times not exactly `interval_ms`
/// apart. Returns the number of gaps.
pub fn count_gaps(candles: &[RecCandle], interval_ms: i64) -> usize {
    candles
        .windows(2)
        .filter(|pair| pair[1].open_time_ms - pair[0].open_time_ms != interval_ms)
        .count()
}

fn prefix_sums(candles: &[RecCandle]) -> Vec<f64> {
    let mut prefix = Vec::with_capacity(candles.len() + 1);
    prefix.push(0.0);
    for candle in candles {
        let next = prefix[prefix.len() - 1] + candle.close;
        prefix.push(next);
    }
    prefix
}

fn sma(prefix: &[f64], end_inclusive: usize, period: usize) -> Option<f64> {
    if period == 0 || end_inclusive + 1 < period {
        return None;
    }
    let start = end_inclusive + 1 - period;
    Some((prefix[end_inclusive + 1] - prefix[start]) / period as f64)
}

/// Evaluate one MA-crossover parameter pair over `candles[start..end]`.
/// Moving averages may use closes before `start` as warmup history; trades
/// only open and close inside the range. `cost_bps_per_side` is the total
/// fees + slippage charged on each side of a trade.
pub fn run_range(
    candles: &[RecCandle],
    start: usize,
    end: usize,
    fast: usize,
    slow: usize,
    cost_bps_per_side: f64,
) -> RunMetrics {
    let prefix = prefix_sums(candles);
    run_range_with_prefix(candles, &prefix, start, end, fast, slow, cost_bps_per_side)
}

fn run_range_with_prefix(
    candles: &[RecCandle],
    prefix: &[f64],
    start: usize,
    end: usize,
    fast: usize,
    slow: usize,
    cost_bps_per_side: f64,
) -> RunMetrics {
    let end = end.min(candles.len());
    let cost = cost_bps_per_side / 10_000.0;
    let mut equity = 1.0_f64;
    let mut entry: Option<f64> = None;
    let mut trade_returns: Vec<f64> = Vec::new();
    let mut bar_returns: Vec<f64> = Vec::new();
    let mut peak = 1.0_f64;
    let mut max_drawdown = 0.0_f64;
    let mut prev_mark = 1.0_f64;

    for i in start..end {
        if i > 0 {
            let (f0, s0, f1, s1) = (
                sma(prefix, i - 1, fast),
                sma(prefix, i - 1, slow),
                sma(prefix, i, fast),
                sma(prefix, i, slow),
            );
            if let (Some(f0), Some(s0), Some(f1), Some(s1)) = (f0, s0, f1, s1) {
                if entry.is_none() && f0 <= s0 && f1 > s1 && i + 1 < end {
                    entry = Some(candles[i + 1].open * (1.0 + cost));
                } else if let Some(entry_price) = entry {
                    if f0 >= s0 && f1 < s1 && i + 1 < end {
                        let exit_price = candles[i + 1].open * (1.0 - cost);
                        let ret = exit_price / entry_price - 1.0;
                        equity *= 1.0 + ret;
                        trade_returns.push(ret);
                        entry = None;
                    }
                }
            }
        }
        let mark = match entry {
            Some(entry_price) => equity * (candles[i].close * (1.0 - cost)) / entry_price,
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
    if let Some(entry_price) = entry {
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

/// Rolling walk-forward: train `train_bars`, test `test_bars`, advance by
/// `step_bars`. Parameters are selected by train return only.
pub fn walk_forward(
    candles: &[RecCandle],
    train_bars: usize,
    test_bars: usize,
    step_bars: usize,
    cost_bps_per_side: f64,
) -> Vec<FoldResult> {
    let prefix = prefix_sums(candles);
    let grid = param_grid();
    let mut folds = Vec::new();
    let mut start = 0_usize;
    while start + train_bars + test_bars <= candles.len() {
        let test_start = start + train_bars;
        let mut best: Option<(f64, usize, usize)> = None;
        for (fast, slow) in &grid {
            let train = run_range_with_prefix(
                candles,
                &prefix,
                start,
                test_start,
                *fast,
                *slow,
                cost_bps_per_side,
            );
            let better = match best {
                None => true,
                Some((best_ret, _, _)) => train.ret > best_ret,
            };
            if better {
                best = Some((train.ret, *fast, *slow));
            }
        }
        if let Some((train_return, fast, slow)) = best {
            let oos = run_range_with_prefix(
                candles,
                &prefix,
                test_start,
                test_start + test_bars,
                fast,
                slow,
                cost_bps_per_side,
            );
            folds.push(FoldResult {
                fold: folds.len(),
                train_start: start,
                test_start,
                fast,
                slow,
                train_return,
                oos,
            });
        }
        if step_bars == 0 {
            break;
        }
        start += step_bars;
    }
    folds
}

/// Compounded out-of-sample return across folds.
pub fn oos_compounded(folds: &[FoldResult]) -> f64 {
    folds
        .iter()
        .fold(1.0, |acc, fold| acc * (1.0 + fold.oos.ret))
        - 1.0
}

/// Sensitivity: compounded OOS return for each total cost per side in
/// `costs_bps` (re-running the whole walk-forward at each cost level, so
/// parameter selection also sees that cost level on train).
pub fn sensitivity(
    candles: &[RecCandle],
    train_bars: usize,
    test_bars: usize,
    step_bars: usize,
    costs_bps: &[f64],
) -> Vec<(f64, f64)> {
    costs_bps
        .iter()
        .map(|cost| {
            let folds = walk_forward(candles, train_bars, test_bars, step_bars, *cost);
            (*cost, oos_compounded(&folds))
        })
        .collect()
}

/// SHA-256 hex digest (standalone, zero dependencies) for dataset verify.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0_u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDED: &str = include_str!("../../../data/btcusdt_15m_recorded.csv");
    const BARS_PER_DAY: usize = 96;

    #[test]
    fn sha256_known_answer() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn recorded_dataset_shape_and_hash() {
        let candles = parse_recorded_csv(RECORDED).expect("recorded csv parses");
        assert_eq!(candles.len(), 35_040);
        assert_eq!(count_gaps(&candles, 900_000), 0);
        assert_eq!(
            sha256_hex(RECORDED.as_bytes()),
            "c9a96984ce4b62734d082091c1778f9b5292aef49c9f6c383292210d2c0a6251"
        );
    }

    #[test]
    fn grid_is_fast_below_slow() {
        let grid = param_grid();
        assert_eq!(grid.len(), 15);
        assert!(grid.iter().all(|(fast, slow)| fast < slow));
    }

    #[test]
    fn walk_forward_recorded_oos_measured() {
        // Step 4 measured period: Sep-Nov 2026, the last 8,736 candles
        // of the 12-month Step 5 dataset (tail rows unchanged).
        let all = parse_recorded_csv(RECORDED).expect("recorded csv parses");
        let candles = &all[all.len() - 8736..];
        let folds = walk_forward(
            candles,
            30 * BARS_PER_DAY,
            7 * BARS_PER_DAY,
            7 * BARS_PER_DAY,
            15.0,
        );
        assert_eq!(folds.len(), 8);
        // Measured 2026-12-19 on Sep-Nov 2026 recorded data: about -18%.
        let oos = oos_compounded(&folds);
        assert!(oos < -0.10 && oos > -0.30, "oos={oos}");
        let trades: usize = folds.iter().map(|fold| fold.oos.trades).sum();
        assert!(trades > 0);
    }

    #[test]
    fn sensitivity_higher_cost_not_better_by_much() {
        let all = parse_recorded_csv(RECORDED).expect("recorded csv parses");
        let candles = &all[all.len() - 8736..];
        let rows = sensitivity(
            candles,
            30 * BARS_PER_DAY,
            7 * BARS_PER_DAY,
            7 * BARS_PER_DAY,
            &[0.0, 20.0],
        );
        assert_eq!(rows.len(), 2);
        assert!(rows[1].1 <= rows[0].1 + 0.05);
    }

    #[test]
    fn parse_rejects_bad_rows() {
        assert!(parse_recorded_csv("open_time_ms,open\n1,2\n").is_err());
        assert!(parse_recorded_csv("").is_err());
    }
}
