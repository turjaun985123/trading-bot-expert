//! Long-only position ledger for backtesting.
//!
//! Tracks cash, held quantity, average entry price, realized and
//! unrealized profit and loss, fees, and equity marking for a single
//! long-only instrument (for example a BTCUSDT spot position simulated
//! on 15-minute candles). Short positions are impossible by
//! construction: a sell can never exceed the quantity currently held,
//! and a buy can never spend more cash than is available.
//!
//! This module is pure logic: no network, no file I/O, no API keys,
//! and no order placement. Prices and quantities are supplied by the
//! caller, typically from synthetic or recorded candle fixtures.
//! Nothing here claims profitability or predictive accuracy; it only
//! keeps the books for whatever fills the caller feeds it.
//!
//! Accounting conventions:
//! - A buy fee is folded into the average entry price (cost basis),
//!   so realized PnL on a later sell already reflects it.
//! - A sell fee is deducted from the realized PnL of that sell.
//! - Equity at a price is `cash + qty * price`.
//! - Marking records the last mark price and the peak equity seen,
//!   which supports drawdown-from-peak queries.
//!
//! All mutating operations validate their inputs first and leave the
//! ledger unchanged on error. Non-finite, non-positive prices and
//! quantities, negative fees, insufficient cash, and overselling are
//! reported as [`LedgerError`] values rather than panicking.

use std::fmt;

/// Tolerance used when comparing cash and quantity balances, so that
/// spending exactly all cash or selling exactly the whole position is
/// not rejected because of floating-point dust.
pub const EPSILON: f64 = 1e-9;

/// Whether a fill opened or added to a position, or reduced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillKind {
    /// Bought quantity, spending cash.
    Buy,
    /// Sold quantity, receiving cash.
    Sell,
}

/// One executed fill recorded by the ledger.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Buy or sell.
    pub kind: FillKind,
    /// Quantity traded, always positive.
    pub qty: f64,
    /// Execution price per unit, always positive.
    pub price: f64,
    /// Fee paid for this fill, in cash units, never negative.
    pub fee: f64,
    /// Cash balance immediately after this fill.
    pub cash_after: f64,
    /// Held quantity immediately after this fill.
    pub qty_after: f64,
    /// Realized PnL booked by this fill (zero for buys; the buy fee
    /// is instead carried in the average entry price).
    pub realized_pnl_delta: f64,
}

/// Why a ledger operation was rejected. The ledger is left unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LedgerError {
    /// Initial cash was negative or non-finite.
    InvalidInitialCash {
        /// The rejected initial cash value.
        value: f64,
    },
    /// Price was non-positive or non-finite.
    InvalidPrice {
        /// The rejected price value.
        value: f64,
    },
    /// Quantity was non-positive or non-finite.
    InvalidQuantity {
        /// The rejected quantity value.
        value: f64,
    },
    /// Fee or fee rate was negative, non-finite, or at least 100%.
    InvalidFee {
        /// The rejected fee or fee-rate value.
        value: f64,
    },
    /// Fraction was outside the range `(0, 1]` or non-finite.
    InvalidFraction {
        /// The rejected fraction value.
        value: f64,
    },
    /// A buy needed more cash than is available.
    InsufficientCash {
        /// Cash the buy would have needed, fee included.
        needed: f64,
        /// Cash actually available.
        available: f64,
    },
    /// A sell exceeded the quantity currently held (long-only).
    InsufficientQuantity {
        /// Quantity the sell requested.
        requested: f64,
        /// Quantity actually held.
        held: f64,
    },
    /// An operation needed an open position but the ledger is flat.
    EmptyPosition,
    /// The arithmetic would have produced a non-finite balance.
    NonFiniteResult,
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LedgerError::InvalidInitialCash { value } => {
                write!(f, "invalid initial cash: {value}")
            }
            LedgerError::InvalidPrice { value } => {
                write!(f, "invalid price: {value}")
            }
            LedgerError::InvalidQuantity { value } => {
                write!(f, "invalid quantity: {value}")
            }
            LedgerError::InvalidFee { value } => {
                write!(f, "invalid fee: {value}")
            }
            LedgerError::InvalidFraction { value } => {
                write!(f, "invalid fraction: {value}")
            }
            LedgerError::InsufficientCash { needed, available } => {
                write!(f, "insufficient cash: need {needed}, have {available}")
            }
            LedgerError::InsufficientQuantity { requested, held } => {
                write!(f, "insufficient quantity: sell {requested}, hold {held}")
            }
            LedgerError::EmptyPosition => write!(f, "no open position"),
            LedgerError::NonFiniteResult => {
                write!(f, "operation would produce a non-finite balance")
            }
        }
    }
}

impl std::error::Error for LedgerError {}

/// A point-in-time view of the ledger marked at one price.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LedgerSnapshot {
    /// Price the snapshot was marked at.
    pub mark_price: f64,
    /// Cash balance.
    pub cash: f64,
    /// Held quantity.
    pub qty: f64,
    /// Market value of the held quantity at the mark price.
    pub position_value: f64,
    /// Cash plus position value.
    pub equity: f64,
    /// Average entry price, or zero when flat.
    pub avg_entry_price: f64,
    /// PnL booked by completed sells so far.
    pub realized_pnl: f64,
    /// PnL of the open position at the mark price.
    pub unrealized_pnl: f64,
    /// Equity minus initial cash.
    pub total_pnl: f64,
    /// Total PnL divided by initial cash (zero if initial cash is 0).
    pub return_fraction: f64,
    /// Position value divided by equity (zero if equity is 0).
    pub exposure_fraction: f64,
    /// Fraction below peak equity, in `[0, 1]` for sane inputs.
    pub drawdown_fraction: f64,
}

/// Returns `true` when `value` is finite and strictly positive.
pub fn is_valid_positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// Returns `true` when `value` is finite and zero or positive.
pub fn is_valid_non_negative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

/// Long-only ledger for one instrument: cash, quantity, equity marks.
///
/// Fields are public for inspection by reporting code; prefer the
/// methods for mutation so the accounting invariants hold.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PositionLedger {
    /// Cash the ledger started with.
    pub initial_cash: f64,
    /// Cash currently available.
    pub cash: f64,
    /// Quantity currently held; never negative.
    pub qty: f64,
    /// Weighted average entry price including buy fees; zero if flat.
    pub avg_entry_price: f64,
    /// PnL booked by completed sells, sell fees deducted.
    pub realized_pnl: f64,
    /// Sum of every fee paid, buys and sells.
    pub total_fees: f64,
    /// Highest equity observed through [`PositionLedger::mark`].
    pub peak_equity: f64,
    /// Most recent mark price, if any.
    pub last_mark_price: Option<f64>,
    /// Every fill, in execution order.
    pub fills: Vec<Fill>,
}

impl PositionLedger {
    /// Creates a ledger holding `initial_cash` and no position.
    ///
    /// Negative or non-finite initial cash is rejected.
    pub fn new(initial_cash: f64) -> Result<Self, LedgerError> {
        if !is_valid_non_negative(initial_cash) {
            return Err(LedgerError::InvalidInitialCash {
                value: initial_cash,
            });
        }
        Ok(Self {
            initial_cash,
            cash: initial_cash,
            qty: 0.0,
            avg_entry_price: 0.0,
            realized_pnl: 0.0,
            total_fees: 0.0,
            peak_equity: initial_cash,
            last_mark_price: None,
            fills: Vec::new(),
        })
    }

    /// Creates a ledger, treating invalid initial cash as zero.
    ///
    /// Useful when the caller has already validated its configuration
    /// and prefers an infallible constructor.
    pub fn new_or_zero(initial_cash: f64) -> Self {
        Self::new(initial_cash).unwrap_or_default()
    }

    /// Restores the ledger to its starting state, keeping initial cash.
    pub fn reset(&mut self) {
        self.cash = self.initial_cash;
        self.qty = 0.0;
        self.avg_entry_price = 0.0;
        self.realized_pnl = 0.0;
        self.total_fees = 0.0;
        self.peak_equity = self.initial_cash;
        self.last_mark_price = None;
        self.fills.clear();
    }

    /// `true` when no quantity is held.
    pub fn is_flat(&self) -> bool {
        self.qty <= EPSILON
    }

    /// `true` when a long position is open.
    pub fn is_long(&self) -> bool {
        self.qty > EPSILON
    }

    /// Number of fills recorded so far.
    pub fn fill_count(&self) -> usize {
        self.fills.len()
    }

    /// Number of buy fills recorded so far.
    pub fn buy_count(&self) -> usize {
        self.fills
            .iter()
            .filter(|fill| fill.kind == FillKind::Buy)
            .count()
    }

    /// Number of sell fills recorded so far.
    pub fn sell_count(&self) -> usize {
        self.fills
            .iter()
            .filter(|fill| fill.kind == FillKind::Sell)
            .count()
    }

    /// Buys `qty` at `price`, paying `fee` in cash.
    ///
    /// The fee is folded into the average entry price. Fails without
    /// changing the ledger when inputs are invalid or the total cost
    /// (`qty * price + fee`) exceeds available cash.
    pub fn buy(&mut self, qty: f64, price: f64, fee: f64) -> Result<Fill, LedgerError> {
        if !is_valid_positive(price) {
            return Err(LedgerError::InvalidPrice { value: price });
        }
        if !is_valid_positive(qty) {
            return Err(LedgerError::InvalidQuantity { value: qty });
        }
        if !is_valid_non_negative(fee) {
            return Err(LedgerError::InvalidFee { value: fee });
        }
        let cost = qty * price + fee;
        if !cost.is_finite() {
            return Err(LedgerError::NonFiniteResult);
        }
        if cost > self.cash + EPSILON {
            return Err(LedgerError::InsufficientCash {
                needed: cost,
                available: self.cash,
            });
        }
        let new_qty = self.qty + qty;
        let new_avg = (self.qty * self.avg_entry_price + cost) / new_qty;
        let new_cash = (self.cash - cost).max(0.0);
        if !new_qty.is_finite() || !new_avg.is_finite() || !new_cash.is_finite() {
            return Err(LedgerError::NonFiniteResult);
        }
        self.cash = new_cash;
        self.qty = new_qty;
        self.avg_entry_price = new_avg;
        self.total_fees += fee;
        let fill = Fill {
            kind: FillKind::Buy,
            qty,
            price,
            fee,
            cash_after: self.cash,
            qty_after: self.qty,
            realized_pnl_delta: 0.0,
        };
        self.fills.push(fill);
        Ok(fill)
    }

    /// Sells `qty` at `price`, paying `fee` in cash.
    ///
    /// Long-only: selling more than is held is rejected. Realized PnL
    /// for the fill is `(price - avg_entry_price) * qty - fee`. When
    /// the position becomes flat the average entry price resets to 0.
    pub fn sell(&mut self, qty: f64, price: f64, fee: f64) -> Result<Fill, LedgerError> {
        if !is_valid_positive(price) {
            return Err(LedgerError::InvalidPrice { value: price });
        }
        if !is_valid_positive(qty) {
            return Err(LedgerError::InvalidQuantity { value: qty });
        }
        if !is_valid_non_negative(fee) {
            return Err(LedgerError::InvalidFee { value: fee });
        }
        if qty > self.qty + EPSILON {
            return Err(LedgerError::InsufficientQuantity {
                requested: qty,
                held: self.qty,
            });
        }
        let sold = qty.min(self.qty);
        let proceeds = sold * price - fee;
        let realized_delta = (price - self.avg_entry_price) * sold - fee;
        let new_cash = self.cash + proceeds;
        if !proceeds.is_finite() || !realized_delta.is_finite() || !new_cash.is_finite() {
            return Err(LedgerError::NonFiniteResult);
        }
        self.cash = new_cash;
        self.qty -= sold;
        if self.qty <= EPSILON {
            self.qty = 0.0;
            self.avg_entry_price = 0.0;
        }
        self.realized_pnl += realized_delta;
        self.total_fees += fee;
        let fill = Fill {
            kind: FillKind::Sell,
            qty: sold,
            price,
            fee,
            cash_after: self.cash,
            qty_after: self.qty,
            realized_pnl_delta: realized_delta,
        };
        self.fills.push(fill);
        Ok(fill)
    }

    /// Buys with a fraction of available cash at `price`.
    ///
    /// `fraction` must be in `(0, 1]`; `fee_rate` is the fee as a
    /// fraction of notional, in `[0, 1)`. The quantity is sized so
    /// that notional plus fee equals `fraction * cash` (before any
    /// rounding the caller may apply elsewhere; this ledger keeps
    /// full `f64` precision).
    pub fn buy_fraction_of_cash(
        &mut self,
        fraction: f64,
        price: f64,
        fee_rate: f64,
    ) -> Result<Fill, LedgerError> {
        if !is_valid_positive(price) {
            return Err(LedgerError::InvalidPrice { value: price });
        }
        if !fraction.is_finite() || fraction <= 0.0 || fraction > 1.0 {
            return Err(LedgerError::InvalidFraction { value: fraction });
        }
        if !fee_rate.is_finite() || fee_rate < 0.0 || fee_rate >= 1.0 {
            return Err(LedgerError::InvalidFee { value: fee_rate });
        }
        let budget = self.cash * fraction;
        if budget <= EPSILON {
            return Err(LedgerError::InsufficientCash {
                needed: budget,
                available: self.cash,
            });
        }
        let qty = budget / (price * (1.0 + fee_rate));
        let fee = qty * price * fee_rate;
        self.buy(qty, price, fee)
    }

    /// Sells a fraction of the held quantity at `price`.
    ///
    /// `fraction` must be in `(0, 1]`; `fee_rate` is the fee as a
    /// fraction of notional, in `[0, 1)`.
    pub fn sell_fraction(
        &mut self,
        fraction: f64,
        price: f64,
        fee_rate: f64,
    ) -> Result<Fill, LedgerError> {
        if !is_valid_positive(price) {
            return Err(LedgerError::InvalidPrice { value: price });
        }
        if !fraction.is_finite() || fraction <= 0.0 || fraction > 1.0 {
            return Err(LedgerError::InvalidFraction { value: fraction });
        }
        if !fee_rate.is_finite() || fee_rate < 0.0 || fee_rate >= 1.0 {
            return Err(LedgerError::InvalidFee { value: fee_rate });
        }
        if self.is_flat() {
            return Err(LedgerError::EmptyPosition);
        }
        let qty = self.qty * fraction;
        let fee = qty * price * fee_rate;
        self.sell(qty, price, fee)
    }

    /// Sells the entire position at `price` with fee rate `fee_rate`.
    pub fn sell_all(&mut self, price: f64, fee_rate: f64) -> Result<Fill, LedgerError> {
        self.sell_fraction(1.0, price, fee_rate)
    }

    /// Market value of the held quantity at `price`.
    ///
    /// Returns 0 for an invalid price or a flat ledger.
    pub fn position_value_at(&self, price: f64) -> f64 {
        if !is_valid_positive(price) || self.qty <= 0.0 {
            return 0.0;
        }
        let value = self.qty * price;
        if value.is_finite() {
            value
        } else {
            0.0
        }
    }

    /// Equity at `price`: cash plus position value.
    ///
    /// An invalid price values the position at zero, returning cash;
    /// use [`PositionLedger::mark`] when invalid prices must be
    /// detected rather than tolerated.
    pub fn equity_at(&self, price: f64) -> f64 {
        self.cash + self.position_value_at(price)
    }

    /// Unrealized PnL of the open position at `price`.
    ///
    /// Zero when flat or when `price` is invalid.
    pub fn unrealized_pnl_at(&self, price: f64) -> f64 {
        if !is_valid_positive(price) || self.qty <= 0.0 {
            return 0.0;
        }
        let pnl = (price - self.avg_entry_price) * self.qty;
        if pnl.is_finite() {
            pnl
        } else {
            0.0
        }
    }

    /// Total PnL at `price`: equity minus initial cash.
    pub fn total_pnl_at(&self, price: f64) -> f64 {
        self.equity_at(price) - self.initial_cash
    }

    /// Total return at `price` as a fraction of initial cash.
    ///
    /// Zero when initial cash is zero, avoiding division by zero.
    pub fn return_fraction_at(&self, price: f64) -> f64 {
        if self.initial_cash <= EPSILON {
            return 0.0;
        }
        self.total_pnl_at(price) / self.initial_cash
    }

    /// Fraction of equity invested in the position at `price`.
    ///
    /// Zero when equity is zero or the price is invalid.
    pub fn exposure_fraction_at(&self, price: f64) -> f64 {
        let equity = self.equity_at(price);
        if equity <= EPSILON {
            return 0.0;
        }
        self.position_value_at(price) / equity
    }

    /// Fraction of equity held as cash at `price`.
    ///
    /// Zero when equity is zero.
    pub fn cash_fraction_at(&self, price: f64) -> f64 {
        let equity = self.equity_at(price);
        if equity <= EPSILON {
            return 0.0;
        }
        self.cash / equity
    }

    /// Drawdown from peak equity at `price`, as a fraction.
    ///
    /// The peak considered is the higher of the recorded peak and the
    /// equity at `price`, so the result is never negative.
    pub fn drawdown_fraction_at(&self, price: f64) -> f64 {
        let equity = self.equity_at(price);
        let peak = self.peak_equity.max(equity);
        if peak <= EPSILON {
            return 0.0;
        }
        ((peak - equity) / peak).clamp(0.0, 1.0)
    }

    /// Marks the ledger at `price`, recording the mark and peak.
    ///
    /// Returns the equity at that price, or `None` when the price is
    /// invalid (in which case nothing is recorded).
    pub fn mark(&mut self, price: f64) -> Option<f64> {
        if !is_valid_positive(price) {
            return None;
        }
        let equity = self.equity_at(price);
        if !equity.is_finite() {
            return None;
        }
        self.last_mark_price = Some(price);
        if equity > self.peak_equity {
            self.peak_equity = equity;
        }
        Some(equity)
    }

    /// Equity at the last mark price.
    ///
    /// Falls back to the average entry price when never marked, and
    /// to plain cash when flat.
    pub fn equity(&self) -> f64 {
        if self.is_flat() {
            return self.cash;
        }
        let price = self.last_mark_price.unwrap_or(self.avg_entry_price);
        self.equity_at(price)
    }

    /// Unrealized PnL at the last mark (or entry) price.
    pub fn unrealized_pnl(&self) -> f64 {
        if self.is_flat() {
            return 0.0;
        }
        let price = self.last_mark_price.unwrap_or(self.avg_entry_price);
        self.unrealized_pnl_at(price)
    }

    /// Builds a [`LedgerSnapshot`] marked at `price`.
    ///
    /// An invalid price produces a snapshot valued at cash only,
    /// matching [`PositionLedger::equity_at`].
    pub fn snapshot(&self, price: f64) -> LedgerSnapshot {
        let position_value = self.position_value_at(price);
        let equity = self.cash + position_value;
        LedgerSnapshot {
            mark_price: if is_valid_positive(price) { price } else { 0.0 },
            cash: self.cash,
            qty: self.qty,
            position_value,
            equity,
            avg_entry_price: self.avg_entry_price,
            realized_pnl: self.realized_pnl,
            unrealized_pnl: self.unrealized_pnl_at(price),
            total_pnl: equity - self.initial_cash,
            return_fraction: self.return_fraction_at(price),
            exposure_fraction: self.exposure_fraction_at(price),
            drawdown_fraction: self.drawdown_fraction_at(price),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn new_ledger_is_flat_with_full_cash() {
        let ledger = PositionLedger::new(10_000.0).expect("valid cash");
        approx(ledger.cash, 10_000.0);
        approx(ledger.qty, 0.0);
        assert!(ledger.is_flat());
        assert!(!ledger.is_long());
        approx(ledger.equity_at(50_000.0), 10_000.0);
        assert_eq!(ledger.fill_count(), 0);
    }

    #[test]
    fn invalid_initial_cash_is_rejected() {
        assert!(matches!(
            PositionLedger::new(-1.0),
            Err(LedgerError::InvalidInitialCash { .. })
        ));
        assert!(matches!(
            PositionLedger::new(f64::NAN),
            Err(LedgerError::InvalidInitialCash { .. })
        ));
        approx(PositionLedger::new_or_zero(-5.0).cash, 0.0);
    }

    #[test]
    fn buy_spends_cash_and_sets_average_entry_with_fee() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        let fill = ledger.buy(2.0, 100.0, 1.0).expect("buy succeeds");
        approx(fill.cash_after, 799.0);
        approx(fill.qty_after, 2.0);
        approx(ledger.cash, 799.0);
        approx(ledger.qty, 2.0);
        // Fee folded into cost basis: (200 + 1) / 2.
        approx(ledger.avg_entry_price, 100.5);
        approx(ledger.total_fees, 1.0);
        assert!(ledger.is_long());
        assert_eq!(ledger.buy_count(), 1);
    }

    #[test]
    fn second_buy_averages_entry_price() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        ledger.buy(1.0, 100.0, 0.0).expect("first buy");
        ledger.buy(3.0, 200.0, 0.0).expect("second buy");
        approx(ledger.qty, 4.0);
        approx(ledger.avg_entry_price, 175.0);
        approx(ledger.cash, 300.0);
    }

    #[test]
    fn buy_beyond_cash_is_rejected_without_mutation() {
        let mut ledger = PositionLedger::new(100.0).expect("valid cash");
        let err = ledger.buy(2.0, 100.0, 0.0).expect_err("too expensive");
        assert!(matches!(err, LedgerError::InsufficientCash { .. }));
        approx(ledger.cash, 100.0);
        approx(ledger.qty, 0.0);
        assert_eq!(ledger.fill_count(), 0);
    }

    #[test]
    fn sell_books_realized_pnl_and_returns_cash() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        ledger.buy(2.0, 100.0, 0.0).expect("buy");
        let fill = ledger.sell(2.0, 150.0, 3.0).expect("sell");
        approx(fill.realized_pnl_delta, 97.0);
        approx(ledger.realized_pnl, 97.0);
        approx(ledger.cash, 1_097.0);
        assert!(ledger.is_flat());
        approx(ledger.avg_entry_price, 0.0);
        approx(ledger.total_fees, 3.0);
        assert_eq!(ledger.sell_count(), 1);
    }

    #[test]
    fn partial_sell_keeps_average_entry() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        ledger.buy(4.0, 100.0, 0.0).expect("buy");
        ledger.sell(1.0, 120.0, 0.0).expect("partial sell");
        approx(ledger.qty, 3.0);
        approx(ledger.avg_entry_price, 100.0);
        approx(ledger.realized_pnl, 20.0);
        approx(ledger.unrealized_pnl_at(120.0), 60.0);
        approx(ledger.equity_at(120.0), 1_080.0);
    }

    #[test]
    fn overselling_is_rejected_long_only() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        ledger.buy(1.0, 100.0, 0.0).expect("buy");
        let err = ledger.sell(2.0, 100.0, 0.0).expect_err("oversell");
        assert!(matches!(err, LedgerError::InsufficientQuantity { .. }));
        approx(ledger.qty, 1.0);
        let mut flat = PositionLedger::new(10.0).expect("valid cash");
        let flat_err = flat.sell_all(100.0, 0.0).expect_err("flat sell_all");
        assert!(matches!(flat_err, LedgerError::EmptyPosition));
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        assert!(matches!(
            ledger.buy(1.0, 0.0, 0.0),
            Err(LedgerError::InvalidPrice { .. })
        ));
        assert!(matches!(
            ledger.buy(0.0, 100.0, 0.0),
            Err(LedgerError::InvalidQuantity { .. })
        ));
        assert!(matches!(
            ledger.buy(1.0, f64::INFINITY, 0.0),
            Err(LedgerError::InvalidPrice { .. })
        ));
        assert!(matches!(
            ledger.buy(1.0, 100.0, -1.0),
            Err(LedgerError::InvalidFee { .. })
        ));
        assert!(matches!(
            ledger.buy_fraction_of_cash(1.5, 100.0, 0.0),
            Err(LedgerError::InvalidFraction { .. })
        ));
        assert!(matches!(
            ledger.buy_fraction_of_cash(0.5, 100.0, 1.0),
            Err(LedgerError::InvalidFee { .. })
        ));
        assert_eq!(ledger.fill_count(), 0);
    }

    #[test]
    fn buy_fraction_of_cash_sizes_quantity_with_fee_rate() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        // Spend half the cash at 100 with a 1% fee rate:
        // qty = 500 / 101, fee = qty * 100 * 0.01, total = 500.
        let fill = ledger
            .buy_fraction_of_cash(0.5, 100.0, 0.01)
            .expect("fraction buy");
        approx(fill.qty, 500.0 / 101.0);
        approx(ledger.cash, 500.0);
        approx(ledger.exposure_fraction_at(100.0), 0.497_512_4);
        approx(ledger.cash_fraction_at(100.0), 0.502_487_6);
    }

    #[test]
    fn mark_records_peak_and_drawdown() {
        let mut ledger = PositionLedger::new(1_000.0).expect("valid cash");
        ledger.buy(10.0, 100.0, 0.0).expect("buy all");
        approx(ledger.mark(120.0).expect("mark up"), 1_200.0);
        approx(ledger.peak_equity, 1_200.0);
        approx(ledger.mark(90.0).expect("mark down"), 900.0);
        approx(ledger.peak_equity, 1_200.0);
        approx(ledger.drawdown_fraction_at(90.0), 0.25);
        approx(ledger.equity(), 900.0);
        approx(ledger.unrealized_pnl(), -100.0);
        assert!(ledger.mark(-1.0).is_none());
        assert!(ledger.mark(f64::NAN).is_none());
    }

    #[test]
    fn snapshot_and_return_fraction_agree() {
        let mut ledger = PositionLedger::new(2_000.0).expect("valid cash");
        ledger.buy(10.0, 100.0, 0.0).expect("buy");
        let snap = ledger.snapshot(110.0);
        approx(snap.cash, 1_000.0);
        approx(snap.position_value, 1_100.0);
        approx(snap.equity, 2_100.0);
        approx(snap.unrealized_pnl, 100.0);
        approx(snap.total_pnl, 100.0);
        approx(snap.return_fraction, 0.05);
        approx(ledger.return_fraction_at(110.0), 0.05);
        approx(ledger.total_pnl_at(110.0), 100.0);
    }

    #[test]
    fn sell_all_and_reset_restore_cash_state() {
        let mut ledger = PositionLedger::new(500.0).expect("valid cash");
        ledger
            .buy_fraction_of_cash(1.0, 50.0, 0.0)
            .expect("buy all cash");
        approx(ledger.cash, 0.0);
        approx(ledger.qty, 10.0);
        ledger.sell_all(60.0, 0.0).expect("sell all");
        approx(ledger.cash, 600.0);
        assert!(ledger.is_flat());
        ledger.reset();
        approx(ledger.cash, 500.0);
        approx(ledger.realized_pnl, 0.0);
        approx(ledger.peak_equity, 500.0);
        assert_eq!(ledger.fill_count(), 0);
        assert!(ledger.last_mark_price.is_none());
    }

    #[test]
    fn zero_cash_ledger_never_panics() {
        let mut ledger = PositionLedger::default();
        approx(ledger.equity_at(100.0), 0.0);
        approx(ledger.return_fraction_at(100.0), 0.0);
        approx(ledger.exposure_fraction_at(100.0), 0.0);
        approx(ledger.drawdown_fraction_at(100.0), 0.0);
        assert!(ledger.buy(1.0, 100.0, 0.0).is_err());
        assert!(ledger.buy_fraction_of_cash(1.0, 100.0, 0.0).is_err());
        let snap = ledger.snapshot(f64::NAN);
        approx(snap.equity, 0.0);
        approx(snap.mark_price, 0.0);
    }
}
