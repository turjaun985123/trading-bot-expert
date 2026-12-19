//! Parity vector runner (Rust variant): same fixture, same output as the
//! Pirbaba Banglish variant. Integer math only, scaled x100.

fn sma_x100(closes: &[i64], period: usize) -> i64 {
    let start = closes.len() - period;
    let sum: i64 = closes[start..].iter().sum();
    sum * 100 / period as i64
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "parity/candles.csv".to_string());
    let text = std::fs::read_to_string(&path).expect("read parity fixture");
    let closes: Vec<i64> = text
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.trim().parse::<i64>().expect("close price is an integer"))
        .collect();
    let fast = sma_x100(&closes, 3);
    let slow = sma_x100(&closes, 5);
    let signal = if fast > slow {
        "LONG"
    } else if fast < slow {
        "SHORT"
    } else {
        "FLAT"
    };
    let position: i64 = 1;
    let max_position: i64 = 10;
    let kill_switch = false;
    let risk = if !kill_switch && position > 0 && position <= max_position {
        "OK"
    } else {
        "BLOCKED"
    };
    println!("SIGNAL={signal}");
    println!("SMA_FAST_X100={fast}");
    println!("SMA_SLOW_X100={slow}");
    println!("RISK={risk}");
}
