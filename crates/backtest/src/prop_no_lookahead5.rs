//! Property tests for the Step 5 no-lookahead contract.
//!
//! A signal at bar `i` may use only bars `<= i`; mutating or
//! truncating later bars must not change it. It fills at the open of
//! bar `i + 1`, never in bar `i`; a final-bar signal never fills.
//! Standalone std-only model plus deterministic generators. No
//! profitability claim: causality and fill timing only.

/// One OHLC-reduced bar: only the fields the contract needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Open price; fill price for the previous bar's signal.
    pub open: f64,
    /// Close price; latest data a signal at this bar may use.
    pub close: f64,
}

impl Candle {
    /// Creates a candle from its open and close prices.
    pub fn new(open: f64, close: f64) -> Self {
        Self { open, close }
    }
}

/// Long-only signal direction: `Buy` enters, `Sell` exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Enter long at the next open.
    Buy,
    /// Exit long at the next open.
    Sell,
    /// Do nothing; never fills.
    Hold,
}

impl Action {
    /// Returns `true` when the action is expected to produce a fill.
    pub fn is_actionable(self) -> bool {
        !matches!(self, Action::Hold)
    }
}

/// Signal decided at the close of `bar_index` from bars `<= bar_index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimedSignal {
    /// Bar whose close produced the signal.
    pub bar_index: usize,
    /// What the strategy wants to do.
    pub action: Action,
}

/// Fill executed at a later bar's open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedFill {
    /// Bar whose close produced the signal.
    pub signal_bar: usize,
    /// Fill bar; must be `signal_bar + 1`.
    pub fill_bar: usize,
    /// Fill price; must equal the fill bar's open.
    pub price: f64,
    /// Action that was filled.
    pub action: Action,
}

/// Why a fill violates the contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropViolation {
    /// Fill bar is not `signal_bar + 1`.
    FillNotNextBar,
    /// Price differs from the fill bar's open.
    FillPriceNotNextOpen,
    /// Signal bar outside the series.
    SignalOutOfRange,
    /// Fill bar outside the series.
    FillOutOfRange,
    /// A `Hold` produced a fill.
    HoldFilled,
}

/// Outcome of checking fills against the contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropReport {
    /// Fills examined.
    pub checked_fills: usize,
    /// Violations found, in input order.
    pub violations: Vec<PropViolation>,
}

impl PropReport {
    /// Returns `true` when no violation was found.
    pub fn is_valid(&self) -> bool {
        self.violations.is_empty()
    }

    /// Returns `true` when the report holds no violations.
    pub fn is_empty(&self) -> bool {
        self.violations.is_empty()
    }
}

/// SMA of closes over `period` bars ending at `i`; reads bars `<= i` only.
pub fn sma_at(bars: &[Candle], i: usize, period: usize) -> Option<f64> {
    if period == 0 || i >= bars.len() || i + 1 < period {
        return None;
    }
    let start = i + 1 - period;
    let sum: f64 = bars[start..=i].iter().map(|bar| bar.close).sum();
    Some(sum / period as f64)
}

/// MA-crossover signals at bar `i` from SMAs at `i` and `i - 1` only.
pub fn ma_crossover_signals(bars: &[Candle], fast: usize, slow: usize) -> Vec<TimedSignal> {
    let mut signals = Vec::new();
    if fast == 0 || slow == 0 || fast >= slow {
        return signals;
    }
    for i in 1..bars.len() {
        let (Some(fast_now), Some(slow_now), Some(fast_prev), Some(slow_prev)) = (
            sma_at(bars, i, fast),
            sma_at(bars, i, slow),
            sma_at(bars, i - 1, fast),
            sma_at(bars, i - 1, slow),
        ) else {
            continue;
        };
        let action = if fast_prev <= slow_prev && fast_now > slow_now {
            Some(Action::Buy)
        } else if fast_prev >= slow_prev && fast_now < slow_now {
            Some(Action::Sell)
        } else {
            None
        };
        if let Some(action) = action {
            signals.push(TimedSignal {
                bar_index: i,
                action,
            });
        }
    }
    signals
}

/// Causal threshold-crossing signals using bars `i - 1` and `i` only.
pub fn threshold_signals(bars: &[Candle], buy_below: f64, sell_above: f64) -> Vec<TimedSignal> {
    let mut signals = Vec::new();
    for (i, pair) in bars.windows(2).enumerate() {
        let prev = pair[0].close;
        let now = pair[1].close;
        let action = if prev >= buy_below && now < buy_below {
            Some(Action::Buy)
        } else if prev <= sell_above && now > sell_above {
            Some(Action::Sell)
        } else {
            None
        };
        if let Some(action) = action {
            signals.push(TimedSignal {
                bar_index: i + 1,
                action,
            });
        }
    }
    signals
}

/// Fills at the next bar's open; `Hold` and final-bar signals drop.
pub fn fills_next_open(bars: &[Candle], signals: &[TimedSignal]) -> Vec<TimedFill> {
    let mut fills = Vec::new();
    for signal in signals {
        if !signal.action.is_actionable() {
            continue;
        }
        let Some(fill_bar) = signal.bar_index.checked_add(1) else {
            continue;
        };
        if let Some(bar) = bars.get(fill_bar) {
            fills.push(TimedFill {
                signal_bar: signal.bar_index,
                fill_bar,
                price: bar.open,
                action: signal.action,
            });
        }
    }
    fills
}

/// Checks fill bar is `signal_bar + 1` and price is that bar's open.
pub fn check_no_lookahead(bars: &[Candle], fills: &[TimedFill]) -> PropReport {
    let mut violations = Vec::new();
    for fill in fills {
        if fill.signal_bar >= bars.len() {
            violations.push(PropViolation::SignalOutOfRange);
            continue;
        }
        if fill.fill_bar >= bars.len() {
            violations.push(PropViolation::FillOutOfRange);
            continue;
        }
        if !fill.action.is_actionable() {
            violations.push(PropViolation::HoldFilled);
        }
        if fill.fill_bar != fill.signal_bar + 1 {
            violations.push(PropViolation::FillNotNextBar);
        }
        if (fill.price - bars[fill.fill_bar].open).abs() > 1e-9 {
            violations.push(PropViolation::FillPriceNotNextOpen);
        }
    }
    PropReport {
        checked_fills: fills.len(),
        violations,
    }
}

/// Deterministic synthetic bars from a seed (small LCG, positive prices).
pub fn synthetic_bars(seed: u64, count: usize) -> Vec<Candle> {
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut price = 100.0_f64;
    let mut bars = Vec::with_capacity(count);
    for _ in 0..count {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let unit = ((state >> 33) % 2001) as f64 / 1000.0 - 1.0;
        let open = price;
        let close = (open * (1.0 + unit * 0.02)).max(0.01);
        bars.push(Candle::new(open, close));
        price = close;
    }
    bars
}

/// Copy with bars after `cut` replaced by extreme values.
pub fn mutate_future(bars: &[Candle], cut: usize) -> Vec<Candle> {
    bars.iter()
        .enumerate()
        .map(|(i, bar)| {
            if i <= cut {
                *bar
            } else if i & 1 == 0 {
                Candle::new(1.0e6, 1.0e6)
            } else {
                Candle::new(0.01, 0.01)
            }
        })
        .collect()
}

/// Property: mutating bars after `cut` leaves signals `<= cut` unchanged.
pub fn future_mutation_preserves_prefix<F>(bars: &[Candle], cut: usize, signal_fn: F) -> bool
where
    F: Fn(&[Candle]) -> Vec<TimedSignal>,
{
    let original: Vec<TimedSignal> = signal_fn(bars)
        .into_iter()
        .filter(|signal| signal.bar_index <= cut)
        .collect();
    let mutated = mutate_future(bars, cut);
    let after: Vec<TimedSignal> = signal_fn(&mutated)
        .into_iter()
        .filter(|signal| signal.bar_index <= cut)
        .collect();
    original == after
}

/// Property: truncating after `cut` leaves signals `<= cut` unchanged.
pub fn truncation_preserves_prefix<F>(bars: &[Candle], cut: usize, signal_fn: F) -> bool
where
    F: Fn(&[Candle]) -> Vec<TimedSignal>,
{
    if cut >= bars.len() {
        return true;
    }
    let original: Vec<TimedSignal> = signal_fn(bars)
        .into_iter()
        .filter(|signal| signal.bar_index <= cut)
        .collect();
    let truncated = signal_fn(&bars[..=cut]);
    original == truncated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn sma_uses_only_bars_up_to_i() {
        let bars = synthetic_bars(7, 40);
        for i in 0..bars.len() {
            let expected = sma_at(&bars, i, 5);
            let mutated = mutate_future(&bars, i);
            match (expected, sma_at(&mutated, i, 5), sma_at(&bars[..=i], i, 5)) {
                (Some(a), Some(b), Some(c)) => {
                    assert_close(a, b);
                    assert_close(a, c);
                }
                (None, None, None) => {}
                other => panic!("sma mismatch at {i}: {other:?}"),
            }
        }
        assert_eq!(sma_at(&bars, 3, 5), None);
        assert_eq!(sma_at(&bars, 10, 0), None);
        assert_eq!(sma_at(&bars, 10_000, 5), None);
    }

    #[test]
    fn fill_is_next_bar_open_never_signal_bar() {
        for seed in 0..25_u64 {
            let bars = synthetic_bars(seed, 120);
            let signals = ma_crossover_signals(&bars, 5, 21);
            let fills = fills_next_open(&bars, &signals);
            for fill in &fills {
                assert_eq!(fill.fill_bar, fill.signal_bar + 1);
                assert_close(fill.price, bars[fill.fill_bar].open);
            }
            let report = check_no_lookahead(&bars, &fills);
            assert!(report.is_valid(), "seed {seed}: {:?}", report.violations);
            assert_eq!(report.checked_fills, fills.len());
        }
    }

    #[test]
    fn future_mutation_never_changes_past_signals() {
        for seed in 0..25_u64 {
            let bars = synthetic_bars(seed * 31 + 1, 150);
            let ma = |b: &[Candle]| ma_crossover_signals(b, 9, 30);
            let th = |b: &[Candle]| threshold_signals(b, 95.0, 105.0);
            for cut in [0_usize, 10, 50, 100, 149] {
                assert!(future_mutation_preserves_prefix(&bars, cut, ma));
                assert!(future_mutation_preserves_prefix(&bars, cut, th));
            }
        }
    }

    #[test]
    fn truncation_never_changes_past_signals() {
        for seed in 0..25_u64 {
            let bars = synthetic_bars(seed * 17 + 3, 150);
            let ma = |b: &[Candle]| ma_crossover_signals(b, 12, 50);
            let th = |b: &[Candle]| threshold_signals(b, 98.0, 102.0);
            for cut in [0_usize, 21, 75, 149] {
                assert!(truncation_preserves_prefix(&bars, cut, ma));
                assert!(truncation_preserves_prefix(&bars, cut, th));
            }
        }
    }

    #[test]
    fn signal_on_final_bar_and_hold_never_fill() {
        let bars = synthetic_bars(42, 10);
        let signals = [
            TimedSignal {
                bar_index: 9,
                action: Action::Buy,
            },
            TimedSignal {
                bar_index: 3,
                action: Action::Hold,
            },
            TimedSignal {
                bar_index: 8,
                action: Action::Sell,
            },
        ];
        let fills = fills_next_open(&bars, &signals);
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].signal_bar, 8);
        assert_eq!(fills[0].fill_bar, 9);
        assert_close(fills[0].price, bars[9].open);
        assert!(fills_next_open(&[], &signals).is_empty());
        assert!(fills_next_open(&bars, &[]).is_empty());
    }

    #[test]
    fn checker_flags_same_bar_and_wrong_price_fills() {
        let bars = synthetic_bars(5, 20);
        let same_bar = [TimedFill {
            signal_bar: 4,
            fill_bar: 4,
            price: bars[4].open,
            action: Action::Buy,
        }];
        let report = check_no_lookahead(&bars, &same_bar);
        assert_eq!(report.violations, [PropViolation::FillNotNextBar]);
        assert!(!report.is_empty());

        let wrong_price = [TimedFill {
            signal_bar: 4,
            fill_bar: 5,
            price: bars[4].close,
            action: Action::Buy,
        }];
        if (bars[4].close - bars[5].open).abs() > 1e-9 {
            let report = check_no_lookahead(&bars, &wrong_price);
            assert_eq!(report.violations, [PropViolation::FillPriceNotNextOpen]);
        }

        let out_of_range = [TimedFill {
            signal_bar: 19,
            fill_bar: 20,
            price: 1.0,
            action: Action::Hold,
        }];
        let report = check_no_lookahead(&bars, &out_of_range);
        assert_eq!(report.violations, [PropViolation::FillOutOfRange]);
    }

    #[test]
    fn known_crossover_fills_at_following_open() {
        // Flat, then rising: fast SMA crosses above slow SMA once.
        let mut bars: Vec<Candle> = (0..10).map(|_| Candle::new(10.0, 10.0)).collect();
        bars.extend((0..10).map(|k| {
            let price = 11.0 + k as f64;
            Candle::new(price - 1.0, price)
        }));
        let signals = ma_crossover_signals(&bars, 2, 5);
        assert!(!signals.is_empty());
        assert_eq!(signals[0].action, Action::Buy);
        let fills = fills_next_open(&bars, &signals);
        assert_eq!(fills.len(), signals.len());
        assert_close(fills[0].price, bars[signals[0].bar_index + 1].open);
        assert!(check_no_lookahead(&bars, &fills).is_valid());
    }

    #[test]
    fn synthetic_bars_are_deterministic_and_positive() {
        let a = synthetic_bars(99, 200);
        let b = synthetic_bars(99, 200);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b.iter()) {
            assert_close(x.open, y.open);
            assert_close(x.close, y.close);
        }
        let other = synthetic_bars(100, 200);
        let differs = a
            .iter()
            .zip(other.iter())
            .any(|(x, y)| (x.close - y.close).abs() > 1e-9);
        assert!(differs);
        for pair in a.windows(2) {
            assert!(pair[0].close > 0.0);
            assert_close(pair[1].open, pair[0].close);
        }
        assert!(synthetic_bars(1, 0).is_empty());
    }

    #[test]
    fn invalid_grid_parameters_emit_no_signals() {
        let bars = synthetic_bars(3, 60);
        assert!(ma_crossover_signals(&bars, 21, 21).is_empty());
        assert!(ma_crossover_signals(&bars, 50, 21).is_empty());
        assert!(ma_crossover_signals(&bars, 0, 21).is_empty());
        assert!(ma_crossover_signals(&[], 5, 21).is_empty());
    }
}
