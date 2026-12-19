//! Fill pricing at the next candle's open, with slippage applied by side.
//!
//! A signal observed on candle `i` (for example an MA-crossover close) must
//! not fill at that same candle's prices: that would be look-ahead bias.
//! This module fills it at the open of candle `i + 1`, then moves the price
//! adversely by a configurable number of basis points (bps):
//!
//! - a buy fills above the open: `open * (1 + bps / 10_000)`;
//! - a sell fills below the open: `open * (1 - bps / 10_000)`.
//!
//! The module is pure logic: no network, no file I/O, no order placement.
//! Malformed input (empty series, missing next candle, non-finite or
//! non-positive prices, out-of-range slippage) is reported as a
//! [`FillError`] instead of panicking.

use std::fmt;

/// Basis points in one whole unit: 10_000 bps = 100%.
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Largest accepted slippage, in basis points (100%).
pub const MAX_SLIPPAGE_BPS: f64 = 10_000.0;

/// Side of a simulated fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buying the base asset; slippage raises the fill price.
    Buy,
    /// Selling the base asset; slippage lowers the fill price.
    Sell,
}

impl Side {
    /// Sign of the adverse price move: `+1.0` for buys, `-1.0` for sells.
    pub fn slippage_sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }

    /// The opposite side.
    pub fn opposite(self) -> Side {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Side::Buy => f.write_str("buy"),
            Side::Sell => f.write_str("sell"),
        }
    }
}

/// Minimal candle view needed for next-open fills.
///
/// Only the open (and its timestamp) influence the fill; the remaining
/// fields are carried so callers can pass their candle series unchanged
/// in shape and so fills can be audited against the source candle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price of the candle.
    pub open: f64,
    /// Highest traded price during the candle.
    pub high: f64,
    /// Lowest traded price during the candle.
    pub low: f64,
    /// Closing price of the candle.
    pub close: f64,
    /// Traded volume during the candle, in base-asset units.
    pub volume: f64,
}

/// A trading signal pinned to the candle on which it was observed.
///
/// The fill, if any, happens at the open of the following candle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Signal {
    /// Index of the candle that produced the signal.
    pub candle_index: usize,
    /// Direction the strategy wants to trade.
    pub side: Side,
}

/// A completed simulated fill at the next candle's open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Index of the candle that produced the signal.
    pub signal_index: usize,
    /// Index of the candle whose open priced the fill (`signal_index + 1`).
    pub fill_index: usize,
    /// Open time of the fill candle, milliseconds since the Unix epoch.
    pub fill_open_time_ms: i64,
    /// Direction of the fill.
    pub side: Side,
    /// Reference price before slippage: the fill candle's open.
    pub reference_open: f64,
    /// Slippage applied, in basis points.
    pub slippage_bps: f64,
    /// Final fill price after adverse slippage.
    pub fill_price: f64,
}

impl Fill {
    /// Signed per-unit price move caused by slippage.
    ///
    /// Positive for buys (paid more), negative for sells (received less).
    pub fn slippage_amount(self) -> f64 {
        self.fill_price - self.reference_open
    }

    /// Absolute per-unit cost of slippage; always non-negative.
    pub fn slippage_cost_per_unit(self) -> f64 {
        self.slippage_amount().abs()
    }

    /// Total slippage cost for `quantity` units of the base asset.
    ///
    /// Returns `None` for non-finite or negative quantities, or when the
    /// product overflows to a non-finite value.
    pub fn slippage_cost_for_quantity(self, quantity: f64) -> Option<f64> {
        if !quantity.is_finite() || quantity < 0.0 {
            return None;
        }
        let cost = self.slippage_cost_per_unit() * quantity;
        if cost.is_finite() {
            Some(cost)
        } else {
            None
        }
    }

    /// Notional value of the fill for `quantity` units at the fill price.
    ///
    /// Returns `None` for non-finite or negative quantities, or when the
    /// product overflows to a non-finite value.
    pub fn notional(self, quantity: f64) -> Option<f64> {
        if !quantity.is_finite() || quantity < 0.0 {
            return None;
        }
        let value = self.fill_price * quantity;
        if value.is_finite() {
            Some(value)
        } else {
            None
        }
    }

    /// Realised slippage in basis points, signed by side.
    ///
    /// For a correctly priced fill this equals `slippage_bps` for buys and
    /// `-slippage_bps` for sells, up to floating-point rounding.
    pub fn realised_slippage_bps(self) -> f64 {
        if self.reference_open == 0.0 {
            return 0.0;
        }
        (self.fill_price - self.reference_open) / self.reference_open * BPS_PER_UNIT
    }
}

/// Why a next-open fill could not be priced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FillError {
    /// The candle series is empty.
    EmptySeries,
    /// The signal index is outside the candle series.
    SignalIndexOutOfRange {
        /// The offending signal index.
        signal_index: usize,
        /// Number of candles available.
        candle_count: usize,
    },
    /// The signal is on the last candle, so there is no next open.
    NoNextCandle {
        /// Index of the signal candle (the last candle).
        signal_index: usize,
    },
    /// The next candle's open is non-finite or not positive.
    InvalidOpenPrice {
        /// Index of the candle with the bad open.
        candle_index: usize,
        /// The offending open price.
        open: f64,
    },
    /// Slippage is non-finite, negative, or above [`MAX_SLIPPAGE_BPS`].
    InvalidSlippageBps {
        /// The offending slippage value, in basis points.
        slippage_bps: f64,
    },
    /// Slippage moved the price to zero or below (a sell at 100% slippage).
    NonPositiveFillPrice {
        /// Reference open before slippage.
        reference_open: f64,
        /// Slippage that was applied, in basis points.
        slippage_bps: f64,
    },
}

impl fmt::Display for FillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FillError::EmptySeries => f.write_str("candle series is empty"),
            FillError::SignalIndexOutOfRange {
                signal_index,
                candle_count,
            } => write!(
                f,
                "signal index {signal_index} out of range for {candle_count} candles"
            ),
            FillError::NoNextCandle { signal_index } => {
                write!(f, "no next candle after signal index {signal_index}")
            }
            FillError::InvalidOpenPrice { candle_index, open } => {
                write!(f, "invalid open price {open} at candle {candle_index}")
            }
            FillError::InvalidSlippageBps { slippage_bps } => {
                write!(f, "invalid slippage {slippage_bps} bps")
            }
            FillError::NonPositiveFillPrice {
                reference_open,
                slippage_bps,
            } => write!(
                f,
                "slippage {slippage_bps} bps on open {reference_open} \
                 leaves a non-positive fill price"
            ),
        }
    }
}

impl std::error::Error for FillError {}

/// Validate a slippage value, returning it unchanged when acceptable.
///
/// Acceptable slippage is finite and within `0.0..=MAX_SLIPPAGE_BPS`.
pub fn validate_slippage_bps(slippage_bps: f64) -> Result<f64, FillError> {
    if slippage_bps.is_finite() && (0.0..=MAX_SLIPPAGE_BPS).contains(&slippage_bps) {
        Ok(slippage_bps)
    } else {
        Err(FillError::InvalidSlippageBps { slippage_bps })
    }
}

/// Convert basis points to a plain fraction: `25 bps -> 0.0025`.
///
/// Returns `None` when the input is not acceptable slippage.
pub fn bps_to_fraction(slippage_bps: f64) -> Option<f64> {
    validate_slippage_bps(slippage_bps)
        .ok()
        .map(|bps| bps / BPS_PER_UNIT)
}

/// Apply adverse slippage to a reference price for the given side.
///
/// Buys pay `reference * (1 + bps / 10_000)`; sells receive
/// `reference * (1 - bps / 10_000)`. The reference must be finite and
/// positive, and the result must stay finite and positive.
pub fn apply_slippage(
    reference_price: f64,
    side: Side,
    slippage_bps: f64,
) -> Result<f64, FillError> {
    let bps = validate_slippage_bps(slippage_bps)?;
    if !reference_price.is_finite() || reference_price <= 0.0 {
        return Err(FillError::InvalidOpenPrice {
            candle_index: 0,
            open: reference_price,
        });
    }
    let fraction = bps / BPS_PER_UNIT;
    let fill_price = reference_price * (1.0 + side.slippage_sign() * fraction);
    if fill_price.is_finite() && fill_price > 0.0 {
        Ok(fill_price)
    } else {
        Err(FillError::NonPositiveFillPrice {
            reference_open: reference_price,
            slippage_bps: bps,
        })
    }
}

/// Price a fill for a signal on `signal_index` at the next candle's open.
///
/// This is the core no-look-ahead rule: the signal candle's own prices are
/// never used, only `candles[signal_index + 1].open`, moved adversely by
/// `slippage_bps` according to `side`.
pub fn fill_at_next_open(
    candles: &[Candle],
    signal_index: usize,
    side: Side,
    slippage_bps: f64,
) -> Result<Fill, FillError> {
    let bps = validate_slippage_bps(slippage_bps)?;
    if candles.is_empty() {
        return Err(FillError::EmptySeries);
    }
    if signal_index >= candles.len() {
        return Err(FillError::SignalIndexOutOfRange {
            signal_index,
            candle_count: candles.len(),
        });
    }
    let fill_index = match signal_index.checked_add(1) {
        Some(index) if index < candles.len() => index,
        _ => return Err(FillError::NoNextCandle { signal_index }),
    };
    let next = candles[fill_index];
    if !next.open.is_finite() || next.open <= 0.0 {
        return Err(FillError::InvalidOpenPrice {
            candle_index: fill_index,
            open: next.open,
        });
    }
    let fill_price = apply_slippage(next.open, side, bps).map_err(|err| match err {
        FillError::InvalidOpenPrice { open, .. } => FillError::InvalidOpenPrice {
            candle_index: fill_index,
            open,
        },
        other => other,
    })?;
    Ok(Fill {
        signal_index,
        fill_index,
        fill_open_time_ms: next.open_time_ms,
        side,
        reference_open: next.open,
        slippage_bps: bps,
        fill_price,
    })
}

/// Convenience wrapper returning `None` instead of a [`FillError`].
///
/// Useful in backtest loops that simply skip signals which cannot fill
/// (for example a crossover on the final candle).
pub fn fill_at_next_open_opt(
    candles: &[Candle],
    signal_index: usize,
    side: Side,
    slippage_bps: f64,
) -> Option<Fill> {
    fill_at_next_open(candles, signal_index, side, slippage_bps).ok()
}

/// Outcome of pricing a batch of signals against one candle series.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchFills {
    /// Successfully priced fills, in signal order.
    pub fills: Vec<Fill>,
    /// Signals that could not fill, paired with the reason, in signal order.
    pub rejected: Vec<(Signal, FillError)>,
}

impl BatchFills {
    /// Number of signals that produced a fill.
    pub fn filled_count(&self) -> usize {
        self.fills.len()
    }

    /// Number of signals that were rejected.
    pub fn rejected_count(&self) -> usize {
        self.rejected.len()
    }

    /// Whether every signal in the batch filled.
    pub fn all_filled(&self) -> bool {
        self.rejected.is_empty()
    }

    /// Total per-unit slippage cost summed over all fills.
    ///
    /// This sums absolute per-unit costs; multiply by traded quantity
    /// separately when position sizes differ per fill.
    pub fn total_slippage_cost_per_unit(&self) -> f64 {
        self.fills
            .iter()
            .map(|fill| fill.slippage_cost_per_unit())
            .sum()
    }
}

/// Price every signal at its next candle's open with shared slippage.
///
/// Signals keep their input order within both the filled and rejected
/// lists. A bad signal never aborts the batch and never panics.
pub fn fill_signals_at_next_open(
    candles: &[Candle],
    signals: &[Signal],
    slippage_bps: f64,
) -> BatchFills {
    let mut batch = BatchFills {
        fills: Vec::new(),
        rejected: Vec::new(),
    };
    for signal in signals {
        match fill_at_next_open(candles, signal.candle_index, signal.side, slippage_bps) {
            Ok(fill) => batch.fills.push(fill),
            Err(err) => batch.rejected.push((*signal, err)),
        }
    }
    batch
}

/// Whether a signal at `signal_index` has a next candle to fill on.
pub fn has_next_candle(candle_count: usize, signal_index: usize) -> bool {
    signal_index
        .checked_add(1)
        .is_some_and(|next| next < candle_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(open_time_ms: i64, open: f64) -> Candle {
        Candle {
            open_time_ms,
            open,
            high: open,
            low: open,
            close: open,
            volume: 1.0,
        }
    }

    fn series() -> Vec<Candle> {
        vec![
            candle(0, 100.0),
            candle(900_000, 110.0),
            candle(1_800_000, 120.0),
        ]
    }

    fn assert_close(actual: f64, expected: f64) {
        let tolerance = 1e-9 * expected.abs().max(1.0);
        assert!(
            (actual - expected).abs() <= tolerance,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn buy_fills_above_next_open() {
        let candles = series();
        let fill = fill_at_next_open(&candles, 0, Side::Buy, 50.0).expect("fill");
        assert_eq!(fill.signal_index, 0);
        assert_eq!(fill.fill_index, 1);
        assert_eq!(fill.fill_open_time_ms, 900_000);
        assert_close(fill.reference_open, 110.0);
        // 110 * (1 + 50 / 10_000) = 110.55, not the signal candle's 100.
        assert_close(fill.fill_price, 110.55);
        assert_close(fill.slippage_amount(), 0.55);
        assert_close(fill.realised_slippage_bps(), 50.0);
    }

    #[test]
    fn sell_fills_below_next_open() {
        let candles = series();
        let fill = fill_at_next_open(&candles, 1, Side::Sell, 25.0).expect("fill");
        assert_eq!(fill.fill_index, 2);
        assert_close(fill.reference_open, 120.0);
        // 120 * (1 - 25 / 10_000) = 119.70.
        assert_close(fill.fill_price, 119.70);
        assert_close(fill.slippage_amount(), -0.30);
        assert_close(fill.slippage_cost_per_unit(), 0.30);
        assert_close(fill.realised_slippage_bps(), -25.0);
    }

    #[test]
    fn zero_slippage_fills_exactly_at_open() {
        let candles = series();
        let buy = fill_at_next_open(&candles, 0, Side::Buy, 0.0).expect("buy fill");
        let sell = fill_at_next_open(&candles, 0, Side::Sell, 0.0).expect("sell fill");
        assert_close(buy.fill_price, 110.0);
        assert_close(sell.fill_price, 110.0);
        assert_close(buy.slippage_cost_per_unit(), 0.0);
    }

    #[test]
    fn signal_on_last_candle_has_no_next_open() {
        let candles = series();
        let err = fill_at_next_open(&candles, 2, Side::Buy, 10.0).expect_err("no next");
        assert_eq!(err, FillError::NoNextCandle { signal_index: 2 });
        assert!(fill_at_next_open_opt(&candles, 2, Side::Buy, 10.0).is_none());
        assert!(!has_next_candle(candles.len(), 2));
        assert!(has_next_candle(candles.len(), 1));
    }

    #[test]
    fn empty_and_out_of_range_inputs_are_rejected() {
        assert_eq!(
            fill_at_next_open(&[], 0, Side::Buy, 10.0),
            Err(FillError::EmptySeries)
        );
        let candles = series();
        assert_eq!(
            fill_at_next_open(&candles, 99, Side::Sell, 10.0),
            Err(FillError::SignalIndexOutOfRange {
                signal_index: 99,
                candle_count: 3,
            })
        );
        assert!(!has_next_candle(0, 0));
        assert!(!has_next_candle(3, usize::MAX));
    }

    #[test]
    fn invalid_slippage_and_open_are_rejected() {
        let candles = series();
        for bad_bps in [-1.0, f64::NAN, f64::INFINITY, MAX_SLIPPAGE_BPS + 1.0] {
            let err = fill_at_next_open(&candles, 0, Side::Buy, bad_bps)
                .expect_err("bad slippage must fail");
            assert!(
                matches!(err, FillError::InvalidSlippageBps { .. }),
                "unexpected error {err:?} for {bad_bps} bps"
            );
        }
        let broken = vec![candle(0, 100.0), candle(900_000, f64::NAN)];
        assert!(matches!(
            fill_at_next_open(&broken, 0, Side::Buy, 10.0),
            Err(FillError::InvalidOpenPrice {
                candle_index: 1,
                ..
            })
        ));
        let zero = vec![candle(0, 100.0), candle(900_000, 0.0)];
        assert!(fill_at_next_open(&zero, 0, Side::Sell, 10.0).is_err());
    }

    #[test]
    fn full_slippage_sell_is_rejected_but_buy_doubles() {
        let candles = series();
        assert!(matches!(
            fill_at_next_open(&candles, 0, Side::Sell, MAX_SLIPPAGE_BPS),
            Err(FillError::NonPositiveFillPrice { .. })
        ));
        let buy = fill_at_next_open(&candles, 0, Side::Buy, MAX_SLIPPAGE_BPS)
            .expect("buy at 100% slippage");
        assert_close(buy.fill_price, 220.0);
    }

    #[test]
    fn batch_keeps_order_and_collects_rejections() {
        let candles = series();
        let signals = [
            Signal {
                candle_index: 0,
                side: Side::Buy,
            },
            Signal {
                candle_index: 2,
                side: Side::Sell,
            },
            Signal {
                candle_index: 1,
                side: Side::Sell,
            },
        ];
        let batch = fill_signals_at_next_open(&candles, &signals, 10.0);
        assert_eq!(batch.filled_count(), 2);
        assert_eq!(batch.rejected_count(), 1);
        assert!(!batch.all_filled());
        assert_eq!(batch.fills[0].side, Side::Buy);
        assert_eq!(batch.fills[1].side, Side::Sell);
        assert_eq!(batch.rejected[0].0.candle_index, 2);
        // 110 * 0.001 + 120 * 0.001 = 0.23 per unit in total.
        assert_close(batch.total_slippage_cost_per_unit(), 0.23);
        let empty = fill_signals_at_next_open(&candles, &[], 10.0);
        assert!(empty.all_filled());
        assert_eq!(empty.filled_count(), 0);
    }

    #[test]
    fn quantity_helpers_validate_input() {
        let candles = series();
        let fill = fill_at_next_open(&candles, 0, Side::Buy, 100.0).expect("fill");
        assert_close(fill.fill_price, 111.10);
        assert_close(fill.slippage_cost_for_quantity(2.0).expect("cost"), 2.20);
        assert_close(fill.notional(2.0).expect("notional"), 222.20);
        assert!(fill.notional(-1.0).is_none());
        assert!(fill.slippage_cost_for_quantity(f64::NAN).is_none());
        assert!(fill.notional(f64::MAX).is_none());
    }

    #[test]
    fn bps_conversion_and_side_helpers() {
        assert_close(bps_to_fraction(25.0).expect("fraction"), 0.0025);
        assert!(bps_to_fraction(-5.0).is_none());
        assert_close(Side::Buy.slippage_sign(), 1.0);
        assert_close(Side::Sell.slippage_sign(), -1.0);
        assert_eq!(Side::Buy.opposite(), Side::Sell);
        assert_eq!(Side::Sell.opposite(), Side::Buy);
        assert_eq!(Side::Buy.to_string(), "buy");
        assert_eq!(Side::Sell.to_string(), "sell");
        assert_close(
            apply_slippage(200.0, Side::Sell, 50.0).expect("priced"),
            199.0,
        );
    }
}
