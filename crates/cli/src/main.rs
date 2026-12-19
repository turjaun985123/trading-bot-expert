//! Trading Bot Expert CLI (Step 3).
//!
//! Commands: `fetch` (Binance Spot testnet public klines via curl, no
//! keys), `replay` (deterministic MA-crossover replay over a fixture or
//! fetched file), `backtest-summary` (fees + slippage, no look-ahead),
//! `status`, `kill`, `live` (refused). No orders are placed in Step 3.

use std::collections::BTreeMap;
use std::process::ExitCode;

const TESTNET_KLINES_URL: &str = "https://testnet.binance.vision/api/v3/klines";
const DEFAULT_FIXTURE: &str = "parity/btcusdt_15m_fixture.json";
const INTERVAL_MS: i64 = 15 * 60 * 1000;

#[derive(Debug, Clone)]
struct CandleRow {
    open_time_ms: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("help");
    let rest = &args[args.len().min(1)..];
    let result = match command {
        "fetch" => cmd_fetch(rest),
        "replay" => cmd_replay(rest),
        "backtest-summary" | "backtest" => cmd_backtest(rest),
        "walk-forward" => cmd_walk_forward(rest),
        "strategy-compare" => cmd_strategy_compare(rest),
        "dataset-verify" => cmd_dataset_verify(rest),
        "status" => {
            println!("status=testnet-only");
            println!("symbol=BTCUSDT interval=15m strategy=ma-crossover-9-21");
            println!("orders=disabled live=refused");
            Ok(())
        }
        "kill" => {
            println!("kill_switch=armed no session running");
            Ok(())
        }
        "paper" => Err("paper trading lands in its named step".to_string()),
        "live" => {
            eprintln!("live trading is disabled: testnet/paper only until explicit owner approval");
            return ExitCode::from(2);
        }
        _ => {
            println!(
                "usage: trading-bot <fetch|replay|backtest-summary|walk-forward|strategy-compare|dataset-verify|status|kill|live> [options]"
            );
            println!("  fetch [--limit N] [--out PATH]   Binance testnet BTCUSDT 15m klines");
            println!("  replay [--fixture PATH] [--fast N] [--slow N]");
            println!("  backtest-summary [--fixture PATH] [--fee-bps N] [--slippage-bps N]");
            println!("  walk-forward [--data PATH] [--train-days N] [--test-days N] [--step-days N] [--fee-bps N] [--slippage-bps N] [--csv]");
            println!("  strategy-compare [--data PATH] [--strategy ma|rsi|rsi-regime|buy-hold|all] [--fee-bps N] [--slippage-bps N] [--csv] [--folds]");
            println!("  dataset-verify [--data PATH]");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(3)
        }
    }
}

const DEFAULT_RECORDED: &str = "data/btcusdt_15m_recorded.csv";
const RECORDED_SHA256: &str = "c9a96984ce4b62734d082091c1778f9b5292aef49c9f6c383292210d2c0a6251";

fn load_recorded(args: &[String]) -> Result<Vec<tbe_backtest::wf_engine::RecCandle>, String> {
    let path = opt_value(args, "--data").unwrap_or_else(|| DEFAULT_RECORDED.to_string());
    let text = std::fs::read_to_string(&path)
        .map_err(|err| format!("could not read recorded dataset {path}: {err}"))?;
    tbe_backtest::wf_engine::parse_recorded_csv(&text)
}

fn cmd_dataset_verify(args: &[String]) -> Result<(), String> {
    let path = opt_value(args, "--data").unwrap_or_else(|| DEFAULT_RECORDED.to_string());
    let bytes = std::fs::read(&path)
        .map_err(|err| format!("could not read recorded dataset {path}: {err}"))?;
    let hash = tbe_backtest::wf_engine::sha256_hex(&bytes);
    let candles = load_recorded(args)?;
    let gaps = tbe_backtest::wf_engine::count_gaps(&candles, INTERVAL_MS);
    let aligned = candles
        .iter()
        .all(|candle| candle.open_time_ms % INTERVAL_MS == 0);
    println!("dataset={path}");
    println!("candles={}", candles.len());
    if let (Some(first), Some(last)) = (candles.first(), candles.last()) {
        println!("first_open_time_ms={}", first.open_time_ms);
        println!("last_open_time_ms={}", last.open_time_ms);
    }
    println!("gaps={gaps}");
    println!("aligned_15m={aligned}");
    println!("sha256={hash}");
    println!("sha256_matches_manifest={}", hash == RECORDED_SHA256);
    if gaps > 0 || !aligned {
        return Err("dataset failed gap/alignment verification".to_string());
    }
    Ok(())
}

fn cmd_walk_forward(args: &[String]) -> Result<(), String> {
    let candles = load_recorded(args)?;
    let bars_per_day = 96_usize;
    let train_days: usize = opt_parse(args, "--train-days", 30)?;
    let test_days: usize = opt_parse(args, "--test-days", 7)?;
    let step_days: usize = opt_parse(args, "--step-days", 7)?;
    let fee_bps: f64 = opt_parse(args, "--fee-bps", 10.0)?;
    let slippage_bps: f64 = opt_parse(args, "--slippage-bps", 5.0)?;
    let cost = fee_bps + slippage_bps;
    let train = train_days * bars_per_day;
    let test = test_days * bars_per_day;
    let step = step_days * bars_per_day;
    let folds = tbe_backtest::wf_engine::walk_forward(&candles, train, test, step, cost);
    if folds.is_empty() {
        return Err("not enough candles for one walk-forward fold".to_string());
    }
    let csv = args.iter().any(|arg| arg == "--csv");
    if csv {
        println!(
            "fold,fast,slow,train_return_pct,oos_return_pct,oos_trades,oos_win_rate_pct,oos_expectancy_bps,oos_profit_factor,oos_max_drawdown_pct,oos_sharpe"
        );
        for fold in &folds {
            println!(
                "{},{},{},{:.4},{:.4},{},{:.2},{:.2},{:.4},{:.4},{:.4}",
                fold.fold,
                fold.fast,
                fold.slow,
                fold.train_return * 100.0,
                fold.oos.ret * 100.0,
                fold.oos.trades,
                fold.oos.win_rate * 100.0,
                fold.oos.expectancy * 10_000.0,
                fold.oos.profit_factor,
                fold.oos.max_drawdown * 100.0,
                fold.oos.sharpe
            );
        }
        return Ok(());
    }
    println!("walk_forward=ok symbol=BTCUSDT interval=15m source=recorded-archive");
    println!(
        "candles={} train_days={train_days} test_days={test_days} step_days={step_days} fee_bps={fee_bps} slippage_bps={slippage_bps}",
        candles.len()
    );
    for fold in &folds {
        println!(
            "fold={} fast={} slow={} train_pct={:.2} oos_pct={:.2} trades={} win_rate_pct={:.1} expectancy_bps={:.1} profit_factor={:.2} max_dd_pct={:.2} sharpe={:.2}",
            fold.fold,
            fold.fast,
            fold.slow,
            fold.train_return * 100.0,
            fold.oos.ret * 100.0,
            fold.oos.trades,
            fold.oos.win_rate * 100.0,
            fold.oos.expectancy * 10_000.0,
            fold.oos.profit_factor,
            fold.oos.max_drawdown * 100.0,
            fold.oos.sharpe
        );
    }
    let oos = tbe_backtest::wf_engine::oos_compounded(&folds);
    let trades: usize = folds.iter().map(|fold| fold.oos.trades).sum();
    let wins: usize = folds.iter().map(|fold| fold.oos.wins).sum();
    println!(
        "oos_compounded_pct={:.2} folds={} oos_trades={trades} oos_wins={wins}",
        oos * 100.0,
        folds.len()
    );
    let rows = tbe_backtest::wf_engine::sensitivity(
        &candles,
        train,
        test,
        step,
        &[0.0, 5.0, 10.0, 15.0, 20.0],
    );
    for (cost_bps, ret) in rows {
        println!(
            "sensitivity_cost_bps_per_side={cost_bps:.0} oos_compounded_pct={:.2}",
            ret * 100.0
        );
    }
    println!("note=measured on recorded Dec 2025-Nov 2026 only; not a profit claim");
    Ok(())
}


fn cmd_strategy_compare(args: &[String]) -> Result<(), String> {
    use tbe_backtest::strat_engine::{
        family_sensitivity, walk_forward_family, Family, Indicators,
    };
    let candles = load_recorded(args)?;
    let fee_bps: f64 = opt_parse(args, "--fee-bps", 10.0)?;
    let slippage_bps: f64 = opt_parse(args, "--slippage-bps", 5.0)?;
    let cost = fee_bps + slippage_bps;
    let strategy = opt_value(args, "--strategy").unwrap_or_else(|| "all".to_string());
    let families: Vec<Family> = match strategy.as_str() {
        "all" => vec![Family::Ma, Family::Rsi, Family::RsiRegime, Family::BuyHold],
        "ma" => vec![Family::Ma],
        "rsi" => vec![Family::Rsi],
        "rsi-regime" => vec![Family::RsiRegime],
        "buy-hold" => vec![Family::BuyHold],
        other => {
            return Err(format!(
                "unknown --strategy {other} (expected ma|rsi|rsi-regime|buy-hold|all)"
            ))
        }
    };
    let bars_per_day = 96_usize;
    let train = 30 * bars_per_day;
    let test = 7 * bars_per_day;
    let step = 7 * bars_per_day;
    let ind = Indicators::compute(&candles);
    let csv = args.iter().any(|arg| arg == "--csv");
    let show_folds = args.iter().any(|arg| arg == "--folds");
    if csv {
        println!("strategy,grid_size,folds,oos_compounded_pct,benchmark_pct,trades,wins,win_rate_pct,positive_folds,mean_is_oos_gap_pp,distinct_params,passed");
    } else {
        println!("strategy_compare=ok symbol=BTCUSDT interval=15m source=recorded-archive-12m");
        println!(
            "candles={} train_days=30 test_days=7 step_days=7 fee_bps={fee_bps} slippage_bps={slippage_bps}",
            candles.len()
        );
        println!("pass_gate=oos_compounded_positive_after_costs");
        println!("multiple_testing=63 combos across ma/rsi/rsi-regime grids, 47 selection events; best-of-grid bias applies");
    }
    for family in families {
        let summary = walk_forward_family(&candles, &ind, family, train, test, step, cost);
        let win_rate = if summary.trades > 0 {
            summary.wins as f64 / summary.trades as f64 * 100.0
        } else {
            0.0
        };
        if csv {
            println!(
                "{},{},{},{:.4},{:.4},{},{},{:.2},{},{:.4},{},{}",
                family.label(),
                summary.grid_size,
                summary.folds.len(),
                summary.oos_compounded * 100.0,
                summary.benchmark_compounded * 100.0,
                summary.trades,
                summary.wins,
                win_rate,
                summary.positive_folds,
                summary.mean_is_oos_gap * 100.0,
                summary.distinct_params,
                summary.passed
            );
        } else {
            println!(
                "strategy={} grid={} folds={} oos_compounded_pct={:.2} benchmark_pct={:.2} trades={} win_rate_pct={:.1} positive_folds={}/{} mean_is_oos_gap_pp={:.2} distinct_params={} passed={}",
                family.label(),
                summary.grid_size,
                summary.folds.len(),
                summary.oos_compounded * 100.0,
                summary.benchmark_compounded * 100.0,
                summary.trades,
                win_rate,
                summary.positive_folds,
                summary.folds.len(),
                summary.mean_is_oos_gap * 100.0,
                summary.distinct_params,
                summary.passed
            );
            if show_folds {
                for fold in &summary.folds {
                    println!(
                        "fold={} strategy={} chosen={} train_pct={:.2} oos_pct={:.2} trades={} benchmark_pct={:.2}",
                        fold.fold,
                        family.label(),
                        fold.chosen.label(),
                        fold.train_return * 100.0,
                        fold.oos.ret * 100.0,
                        fold.oos.trades,
                        fold.benchmark_return * 100.0
                    );
                }
            }
            let rows = family_sensitivity(
                &candles,
                &ind,
                family,
                train,
                test,
                step,
                &[0.0, 5.0, 10.0, 15.0, 20.0],
            );
            for (cost_bps, ret) in rows {
                println!(
                    "sensitivity strategy={} cost_bps_per_side={cost_bps:.0} oos_compounded_pct={:.2}",
                    family.label(),
                    ret * 100.0
                );
            }
        }
    }
    if !csv {
        println!("note=measured on recorded Dec 2025-Nov 2026 only; negative is reported as negative; not a profit claim");
    }
    Ok(())
}

fn opt_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn opt_parse<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    match opt_value(args, name) {
        Some(value) => value
            .parse::<T>()
            .map_err(|_| format!("invalid value for {name}: {value}")),
        None => Ok(default),
    }
}

fn cmd_fetch(args: &[String]) -> Result<(), String> {
    let limit: u32 = opt_parse(args, "--limit", 100)?;
    if limit == 0 || limit > 1000 {
        return Err("limit must be in 1..=1000".to_string());
    }
    let out =
        opt_value(args, "--out").unwrap_or_else(|| "data/btcusdt_15m_testnet.json".to_string());
    let url = format!("{TESTNET_KLINES_URL}?symbol=BTCUSDT&interval=15m&limit={limit}");
    // Zero external crates: HTTPS is delegated to the system curl binary
    // with a fixed testnet URL. No shell, no keys, no signed request.
    let output = std::process::Command::new("curl")
        .args(["-fsS", "--max-time", "20", &url])
        .output()
        .map_err(|err| format!("could not run curl ({err}); install curl to fetch"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "testnet fetch failed: {} (HTTP 451 means the testnet is \
             unavailable from this network/region; fixture replay still works)",
            stderr.trim()
        ));
    }
    let body = String::from_utf8_lossy(&output.stdout).into_owned();
    let candles = parse_klines_json(&body)?;
    validate_series(&candles)?;
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    std::fs::write(&out, &body).map_err(|err| err.to_string())?;
    let store_path = "data/btcusdt_15m_candles.csv";
    let stored = merge_candle_store(store_path, &candles)?;
    append_audit(&format!(
        "fetch symbol=BTCUSDT interval=15m fetched={} stored_total={stored}",
        candles.len()
    ));
    println!("fetch=ok source=binance-spot-testnet");
    println!(
        "candles={} out={out} store={store_path} stored_total={stored}",
        candles.len()
    );
    Ok(())
}

fn load_candles(args: &[String]) -> Result<Vec<CandleRow>, String> {
    let path = opt_value(args, "--fixture").unwrap_or_else(|| DEFAULT_FIXTURE.to_string());
    let text = std::fs::read_to_string(&path)
        .map_err(|err| format!("cannot read fixture {path}: {err}"))?;
    let candles = parse_klines_json(&text)?;
    validate_series(&candles)?;
    Ok(candles)
}

fn ma_periods(args: &[String]) -> Result<(usize, usize), String> {
    let fast: usize = opt_parse(args, "--fast", 9)?;
    let slow: usize = opt_parse(args, "--slow", 21)?;
    if fast == 0 || fast >= slow {
        return Err("require 0 < fast < slow".to_string());
    }
    Ok((fast, slow))
}

fn sma(closes: &[f64], period: usize, end: usize) -> Option<f64> {
    if period == 0 || end + 1 < period || end >= closes.len() {
        return None;
    }
    let sum: f64 = closes[end + 1 - period..=end].iter().sum();
    Some(sum / period as f64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cross {
    Bullish,
    Bearish,
}

fn cross_events(candles: &[CandleRow], fast: usize, slow: usize) -> Vec<(usize, Cross)> {
    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let mut events = Vec::new();
    let mut previous: Option<bool> = None;
    for index in 0..closes.len() {
        let (Some(fast_ma), Some(slow_ma)) = (sma(&closes, fast, index), sma(&closes, slow, index))
        else {
            continue;
        };
        if (fast_ma - slow_ma).abs() < f64::EPSILON {
            continue;
        }
        let above = fast_ma > slow_ma;
        if let Some(was_above) = previous {
            if above && !was_above {
                events.push((index, Cross::Bullish));
            } else if !above && was_above {
                events.push((index, Cross::Bearish));
            }
        }
        previous = Some(above);
    }
    events
}

fn cmd_replay(args: &[String]) -> Result<(), String> {
    let candles = load_candles(args)?;
    let (fast, slow) = ma_periods(args)?;
    let events = cross_events(&candles, fast, slow);
    println!(
        "replay=ok symbol=BTCUSDT interval=15m candles={}",
        candles.len()
    );
    println!("strategy=ma-crossover fast={fast} slow={slow}");
    for (index, cross) in &events {
        let candle = &candles[*index];
        let name = match cross {
            Cross::Bullish => "BULLISH_CROSS",
            Cross::Bearish => "BEARISH_CROSS",
        };
        println!(
            "event bar={index} open_time_ms={} signal={name} close={:.2} risk=OK",
            candle.open_time_ms, candle.close
        );
    }
    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let last = closes.len() - 1;
    let fast_ma = sma(&closes, fast, last).unwrap_or(0.0);
    let slow_ma = sma(&closes, slow, last).unwrap_or(0.0);
    let signal = if fast_ma > slow_ma { "LONG" } else { "SHORT" };
    println!("crosses={} final_signal={signal}", events.len());
    append_audit(&format!(
        "replay candles={} crosses={} final_signal={signal}",
        candles.len(),
        events.len()
    ));
    Ok(())
}

fn cmd_backtest(args: &[String]) -> Result<(), String> {
    let candles = load_candles(args)?;
    let (fast, slow) = ma_periods(args)?;
    let fee_bps: f64 = opt_parse(args, "--fee-bps", 10.0)?;
    let slippage_bps: f64 = opt_parse(args, "--slippage-bps", 5.0)?;
    let start_equity: f64 = opt_parse(args, "--equity", 10_000.0)?;
    if fee_bps < 0.0 || slippage_bps < 0.0 || start_equity <= 0.0 {
        return Err("fee/slippage must be >= 0 and equity > 0".to_string());
    }
    // Long-only, no look-ahead: a cross on closed bar i fills at bar i+1
    // open, adjusted by slippage; fees apply to both sides.
    let events = cross_events(&candles, fast, slow);
    let mut cash = start_equity;
    let mut qty = 0.0_f64;
    let mut entry_cost = 0.0_f64;
    let mut trades = 0_u32;
    let mut wins = 0_u32;
    let mut total_fees = 0.0_f64;
    let mut peak = start_equity;
    let mut max_drawdown_pct = 0.0_f64;
    for (index, cross) in &events {
        let Some(fill_bar) = candles.get(index + 1) else {
            continue;
        };
        match cross {
            Cross::Bullish if qty == 0.0 => {
                let price = fill_bar.open * (1.0 + slippage_bps / 10_000.0);
                let fee = cash * fee_bps / 10_000.0;
                qty = (cash - fee) / price;
                entry_cost = cash;
                total_fees += fee;
                cash = 0.0;
            }
            Cross::Bearish if qty > 0.0 => {
                let price = fill_bar.open * (1.0 - slippage_bps / 10_000.0);
                let gross = qty * price;
                let fee = gross * fee_bps / 10_000.0;
                cash = gross - fee;
                total_fees += fee;
                trades += 1;
                if cash > entry_cost {
                    wins += 1;
                }
                qty = 0.0;
            }
            _ => {}
        }
        let equity = cash + qty * fill_bar.close;
        peak = peak.max(equity);
        if peak > 0.0 {
            max_drawdown_pct = max_drawdown_pct.max((peak - equity) / peak * 100.0);
        }
    }
    let final_equity = cash + qty * candles.last().map(|c| c.close).unwrap_or(0.0);
    let net_pct = (final_equity / start_equity - 1.0) * 100.0;
    println!("backtest=ok fixture=synthetic-testnet-shaped symbol=BTCUSDT interval=15m");
    println!(
        "candles={} fast={fast} slow={slow} fee_bps={fee_bps} slippage_bps={slippage_bps}",
        candles.len()
    );
    println!("trades={trades} wins={wins} total_fees={total_fees:.2}");
    println!("start_equity={start_equity:.2} final_equity={final_equity:.2} net_pct={net_pct:.4}");
    println!("max_drawdown_pct={max_drawdown_pct:.4} open_position_qty={qty:.8}");
    println!("note=fixture result only; no profit or accuracy claim");
    append_audit(&format!(
        "backtest candles={} trades={trades} net_pct={net_pct:.4}",
        candles.len()
    ));
    Ok(())
}

/// Minimal tokenizer for Binance klines JSON: an array of 12-field rows
/// mixing integers and decimal strings. Returns typed candles or an error.
fn parse_klines_json(text: &str) -> Result<Vec<CandleRow>, String> {
    let mut scalars: Vec<String> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let mut value = String::new();
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                    }
                    value.push(bytes[i] as char);
                    i += 1;
                }
                scalars.push(value);
                i += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                while i < bytes.len()
                    && matches!(bytes[i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                {
                    i += 1;
                }
                scalars.push(text[start..i].to_string());
            }
            _ => i += 1,
        }
    }
    if scalars.is_empty() || !scalars.len().is_multiple_of(12) {
        return Err(format!(
            "klines JSON: expected rows of 12 fields, got {} scalar fields",
            scalars.len()
        ));
    }
    let mut candles = Vec::new();
    for row in scalars.as_chunks::<12>().0.iter() {
        let parse_i64 = |field: &str| {
            field
                .parse::<i64>()
                .map_err(|_| format!("klines JSON: bad integer {field}"))
        };
        let parse_f64 = |field: &str| {
            field
                .parse::<f64>()
                .map_err(|_| format!("klines JSON: bad decimal {field}"))
        };
        candles.push(CandleRow {
            open_time_ms: parse_i64(&row[0])?,
            open: parse_f64(&row[1])?,
            high: parse_f64(&row[2])?,
            low: parse_f64(&row[3])?,
            close: parse_f64(&row[4])?,
            volume: parse_f64(&row[5])?,
        });
    }
    Ok(candles)
}

fn validate_series(candles: &[CandleRow]) -> Result<(), String> {
    if candles.is_empty() {
        return Err("no candles".to_string());
    }
    for (index, candle) in candles.iter().enumerate() {
        if candle.open_time_ms.rem_euclid(INTERVAL_MS) != 0 {
            return Err(format!("bar {index}: open_time not 15m-aligned"));
        }
        let sane = candle.high >= candle.low
            && candle.high >= candle.open
            && candle.high >= candle.close
            && candle.low <= candle.open
            && candle.low <= candle.close
            && candle.open > 0.0
            && candle.volume >= 0.0;
        if !sane {
            return Err(format!("bar {index}: OHLCV sanity failed"));
        }
        if index > 0 && candle.open_time_ms <= candles[index - 1].open_time_ms {
            return Err(format!("bar {index}: timestamps not strictly increasing"));
        }
    }
    Ok(())
}

/// Persistent candle store: CSV rows merged by open_time (dedupe, sorted).
fn merge_candle_store(path: &str, new_candles: &[CandleRow]) -> Result<usize, String> {
    let mut rows: BTreeMap<i64, String> = BTreeMap::new();
    if let Ok(existing) = std::fs::read_to_string(path) {
        for line in existing.lines().skip(1) {
            if let Some((time, _)) = line.split_once(',') {
                if let Ok(open_time) = time.trim().parse::<i64>() {
                    rows.insert(open_time, line.to_string());
                }
            }
        }
    }
    for candle in new_candles {
        rows.insert(
            candle.open_time_ms,
            format!(
                "{},{:.2},{:.2},{:.2},{:.2},{:.5}",
                candle.open_time_ms,
                candle.open,
                candle.high,
                candle.low,
                candle.close,
                candle.volume
            ),
        );
    }
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    let mut text = String::from("open_time_ms,open,high,low,close,volume\n");
    for line in rows.values() {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|err| err.to_string())?;
    Ok(rows.len())
}

fn append_audit(entry: &str) {
    if std::fs::create_dir_all("data").is_ok() {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("data/audit.log")
        {
            let _ = writeln!(file, "{entry}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[[1766016000000,\"87000.00\",\"87100.00\",\"86900.00\",\
        \"87050.00\",\"12.50000\",1766016899999,\"1088000.00\",120,\"6.80000\",\
        \"592000.00\",\"0\"]]";

    #[test]
    fn parses_kline_row() {
        let candles = parse_klines_json(SAMPLE).expect("parse");
        assert_eq!(candles.len(), 1);
        assert!((candles[0].close - 87050.0).abs() < 1e-9);
        validate_series(&candles).expect("valid");
    }

    #[test]
    fn rejects_bad_field_count() {
        assert!(parse_klines_json("[[1,2,3]]").is_err());
        assert!(parse_klines_json("[]").is_err());
    }

    #[test]
    fn cross_events_need_warmup() {
        let candles: Vec<CandleRow> = (0..30)
            .map(|i| CandleRow {
                open_time_ms: i * INTERVAL_MS,
                open: 100.0,
                high: 101.0,
                low: 99.0,
                close: 100.0 + i as f64,
                volume: 1.0,
            })
            .collect();
        assert!(cross_events(&candles, 9, 21).is_empty());
    }
}
