//! Parity vector runner (Rust variant), Step 3: BTCUSDT 15m MA crossover
//! (fast 9 / slow 21) over the synthetic testnet-shaped fixture. Integer
//! cents math only, identical output to the Pirbaba Banglish variant.

fn close_cents(text: &str) -> Vec<i64> {
    // Kline rows have 12 fields; close is field 4 (0-based). Tokenize
    // scalars (quoted strings and numbers) in order, then take every
    // 12th field starting at index 4.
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
    assert!(
        !scalars.is_empty() && scalars.len().is_multiple_of(12),
        "fixture must be kline rows of 12 fields"
    );
    scalars
        .as_chunks::<12>()
        .0
        .iter()
        .map(|row| parse_cents(&row[4]))
        .collect()
}

fn parse_cents(field: &str) -> i64 {
    let (whole, frac) = match field.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (field, "00"),
    };
    let whole: i64 = whole.parse().expect("close whole part");
    let mut frac_digits = frac.chars().take(2).collect::<String>();
    while frac_digits.len() < 2 {
        frac_digits.push('0');
    }
    let frac: i64 = frac_digits.parse().expect("close fraction part");
    whole * 100 + frac
}

fn sma_cents_x100(closes: &[i64], period: usize, end: usize) -> i64 {
    let sum: i64 = closes[end + 1 - period..=end].iter().sum();
    sum * 100 / period as i64
}

fn recorded_slice(path: &str) -> (Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>) {
    let text = std::fs::read_to_string(path).expect("read recorded dataset");
    let mut opens = Vec::new();
    let mut highs = Vec::new();
    let mut lows = Vec::new();
    let mut closes = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() == 6 {
            opens.push(parse_cents(fields[1]));
            highs.push(parse_cents(fields[2]));
            lows.push(parse_cents(fields[3]));
            closes.push(parse_cents(fields[4]));
        }
    }
    let start = opens.len().saturating_sub(120);
    (
        opens[start..].to_vec(),
        highs[start..].to_vec(),
        lows[start..].to_vec(),
        closes[start..].to_vec(),
    )
}

fn trade_bps(exit: i64, entry: i64) -> i64 {
    let diff = exit - entry;
    if diff >= 0 {
        diff * 10_000 / entry
    } else {
        -((-diff) * 10_000 / entry)
    }
}

fn print_recorded() {
    let path = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "data/btcusdt_15m_recorded.csv".to_string());
    let (opens, highs, lows, closes) = recorded_slice(&path);
    let n = closes.len();
    let mut crosses = 0_i64;
    let mut previous = 0_i64;
    let mut entry: Option<i64> = None;
    let mut trades = 0_i64;
    let mut sum_bps = 0_i64;
    for end in 20..n {
        let fast = sma_cents_x100(&closes, 9, end);
        let slow = sma_cents_x100(&closes, 21, end);
        let current = if fast > slow {
            1
        } else if fast < slow {
            2
        } else {
            0
        };
        if current != 0 {
            if previous != 0 && current != previous {
                crosses += 1;
                if current == 1 && entry.is_none() && end + 1 < n {
                    entry = Some(opens[end + 1] * 10_015 / 10_000);
                } else if current == 2 {
                    if let Some(entry_price) = entry {
                        if end + 1 < n {
                            sum_bps += trade_bps(opens[end + 1] * 9_985 / 10_000, entry_price);
                            trades += 1;
                            entry = None;
                        }
                    }
                }
            }
            previous = current;
        }
    }
    if let Some(entry_price) = entry {
        sum_bps += trade_bps(closes[n - 1] * 9_985 / 10_000, entry_price);
        trades += 1;
    }
    let fast = sma_cents_x100(&closes, 9, n - 1);
    let slow = sma_cents_x100(&closes, 21, n - 1);
    let signal = if fast > slow {
        "LONG"
    } else if fast < slow {
        "SHORT"
    } else {
        "FLAT"
    };
    println!("RECORDED_CANDLES={n}");
    println!("REC_SIGNAL={signal}");
    println!("REC_SMA_FAST_CENTS_X100={fast}");
    println!("REC_SMA_SLOW_CENTS_X100={slow}");
    println!("REC_CROSSES={crosses}");
    println!("REC_TRADES={trades}");
    println!("REC_SUM_TRADE_BPS={sum_bps}");
    print_rsi_regime(&opens, &highs, &lows, &closes);
}

/// Step 5 parity: RSI(14) mean-reversion + ATR regime gate over the
/// last 120 recorded candles, integer cents math identical to the
/// Pirbaba Banglish variant. Buy cross below RSI 30.00 with
/// ATR <= 40 bps of close; exit RSI >= 55.00, stop 300 bps, or
/// max-hold 96 bars; fills next open, 15 bps/side cost.
fn print_rsi_regime(opens: &[i64], highs: &[i64], lows: &[i64], closes: &[i64]) {
    let n = closes.len();
    let period = 14_usize;
    let mut avg_gain: i64 = (1..=period)
        .map(|i| (closes[i] - closes[i - 1]).max(0))
        .sum::<i64>()
        * 1000
        / period as i64;
    let mut avg_loss: i64 = (1..=period)
        .map(|i| (closes[i - 1] - closes[i]).max(0))
        .sum::<i64>()
        * 1000
        / period as i64;
    let rsi_value = |gain: i64, loss: i64| -> i64 {
        if loss == 0 {
            10_000
        } else {
            10_000 - 10_000 * loss / (gain + loss)
        }
    };
    let true_range = |i: usize| -> i64 {
        (highs[i] - lows[i])
            .max((highs[i] - closes[i - 1]).abs())
            .max((lows[i] - closes[i - 1]).abs())
    };
    let mut atr: i64 =
        (1..=period).map(true_range).sum::<i64>() * 1000 / period as i64;
    let mut rsi_prev = rsi_value(avg_gain, avg_loss);
    let mut rsi_cur = rsi_prev;
    let mut entry: Option<i64> = None;
    let mut entry_bar = 0_usize;
    let mut trades = 0_i64;
    let mut sum_bps = 0_i64;
    for i in (period + 1)..n {
        let diff = closes[i] - closes[i - 1];
        avg_gain = (avg_gain * 13 + diff.max(0) * 1000) / 14;
        avg_loss = (avg_loss * 13 + (-diff).max(0) * 1000) / 14;
        rsi_cur = rsi_value(avg_gain, avg_loss);
        atr = (atr * 13 + true_range(i) * 1000) / 14;
        let atr_bps = atr * 10 / closes[i];
        match entry {
            None => {
                if i + 1 < n && rsi_prev >= 3000 && rsi_cur < 3000 && atr_bps <= 40 {
                    entry = Some(opens[i + 1] * 10_015 / 10_000);
                    entry_bar = i + 1;
                }
            }
            Some(entry_price) => {
                let exit = rsi_cur >= 5500
                    || closes[i] <= entry_price * 9700 / 10_000
                    || i - entry_bar >= 96;
                if exit && i + 1 < n {
                    sum_bps += trade_bps(opens[i + 1] * 9_985 / 10_000, entry_price);
                    trades += 1;
                    entry = None;
                }
            }
        }
        rsi_prev = rsi_cur;
    }
    let signal = if entry.is_some() { "LONG" } else { "FLAT" };
    if let Some(entry_price) = entry {
        sum_bps += trade_bps(closes[n - 1] * 9_985 / 10_000, entry_price);
        trades += 1;
    }
    println!("RSI_REGIME_CANDLES={n}");
    println!("RSI_LAST_X100={rsi_cur}");
    println!("ATR_BPS_LAST={}", atr * 10 / closes[n - 1]);
    println!("RSI_REGIME_TRADES={trades}");
    println!("RSI_REGIME_SUM_BPS={sum_bps}");
    println!("RSI_REGIME_SIGNAL={signal}");
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "parity/btcusdt_15m_fixture.json".to_string());
    let text = std::fs::read_to_string(&path).expect("read parity fixture");
    let closes = close_cents(&text);
    let mut crosses = 0_i64;
    let mut previous = 0_i64;
    for end in 20..closes.len() {
        let fast = sma_cents_x100(&closes, 9, end);
        let slow = sma_cents_x100(&closes, 21, end);
        let current = if fast > slow {
            1
        } else if fast < slow {
            2
        } else {
            0
        };
        if current != 0 {
            if previous != 0 && current != previous {
                crosses += 1;
            }
            previous = current;
        }
    }
    let last = closes.len() - 1;
    let fast = sma_cents_x100(&closes, 9, last);
    let slow = sma_cents_x100(&closes, 21, last);
    let signal = if fast > slow {
        "LONG"
    } else if fast < slow {
        "SHORT"
    } else {
        "FLAT"
    };
    println!("SYMBOL=BTCUSDT");
    println!("INTERVAL=15m");
    println!("CANDLES={}", closes.len());
    println!("SIGNAL={signal}");
    println!("SMA_FAST_CENTS_X100={fast}");
    println!("SMA_SLOW_CENTS_X100={slow}");
    println!("CROSSES={crosses}");
    print_recorded();
    println!("RISK=OK");
}
