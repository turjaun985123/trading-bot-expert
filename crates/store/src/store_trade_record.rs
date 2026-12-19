//! Trade record type and profit-and-loss (PnL) calculations.
//!
//! A [`TradeRecord`] captures one round-trip position: an entry fill and,
//! once closed, an exit fill, together with quantities, fees, and
//! timestamps. The type is market-agnostic — it knows nothing about any
//! exchange — and is intended for the storage layer to persist and for
//! reporting code to aggregate. It makes no claim about future results;
//! PnL here is plain arithmetic over fills that already happened (for
//! example on a testnet or in a backtest).
//!
//! Money and prices are `f64` values in the quote currency of the symbol.
//! Callers that need exact decimal accounting should reconcile against
//! exchange statements; this module favours simple, checked, panic-free
//! arithmetic for records already validated on construction.

use std::fmt;

/// Absolute tolerance used when classifying a closed trade as breakeven.
pub const PNL_EPSILON: f64 = 1e-9;

/// Direction of a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeSide {
    /// Bought first, profits when the exit price is above the entry price.
    Long,
    /// Sold first, profits when the exit price is below the entry price.
    Short,
}

impl TradeSide {
    /// Sign applied to `(exit - entry)` when computing gross PnL.
    pub fn sign(self) -> f64 {
        match self {
            Self::Long => 1.0,
            Self::Short => -1.0,
        }
    }

    /// Short lowercase label, e.g. for CSV export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Long => "long",
            Self::Short => "short",
        }
    }
}

/// Lifecycle state of a trade record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeStatus {
    /// Entry filled, no exit yet.
    Open,
    /// Entry and exit both filled.
    Closed,
}

/// Outcome classification of a trade based on its net PnL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeOutcome {
    /// Still open, so no realised outcome yet.
    Open,
    /// Closed with net PnL above [`PNL_EPSILON`].
    Win,
    /// Closed with net PnL below `-PNL_EPSILON`.
    Loss,
    /// Closed with net PnL within [`PNL_EPSILON`] of zero.
    Breakeven,
}

/// Why a trade record could not be created or closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeRecordError {
    /// The trade id was empty or contained a comma or newline.
    InvalidId,
    /// The symbol was empty or contained a comma or newline.
    InvalidSymbol,
    /// Quantity was not finite and strictly positive.
    InvalidQuantity,
    /// A price was not finite and strictly positive.
    InvalidPrice,
    /// A fee was negative or not finite.
    InvalidFee,
    /// A timestamp was negative, or the exit preceded the entry.
    InvalidTimestamp,
    /// `close` was called on a record that is already closed.
    AlreadyClosed,
}

impl fmt::Display for TradeRecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidId => "trade id must be non-empty without commas or newlines",
            Self::InvalidSymbol => "symbol must be non-empty without commas or newlines",
            Self::InvalidQuantity => "quantity must be finite and greater than zero",
            Self::InvalidPrice => "price must be finite and greater than zero",
            Self::InvalidFee => "fee must be finite and not negative",
            Self::InvalidTimestamp => "timestamps must be non-negative and ordered",
            Self::AlreadyClosed => "trade record is already closed",
        };
        f.write_str(message)
    }
}

impl std::error::Error for TradeRecordError {}

/// Parameters for opening a new [`TradeRecord`].
#[derive(Debug, Clone, PartialEq)]
pub struct NewTrade {
    /// Caller-supplied unique identifier for this round trip.
    pub id: String,
    /// Market symbol, e.g. `"BTCUSDT"`.
    pub symbol: String,
    /// Position direction.
    pub side: TradeSide,
    /// Base-asset quantity traded; must be finite and positive.
    pub quantity: f64,
    /// Entry fill price in quote currency; must be finite and positive.
    pub entry_price: f64,
    /// Entry time as Unix milliseconds; must not be negative.
    pub entry_time_ms: i64,
    /// Entry fee in quote currency; must be finite and not negative.
    pub entry_fee: f64,
}

/// Parameters for closing an open [`TradeRecord`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloseTrade {
    /// Exit fill price in quote currency; must be finite and positive.
    pub exit_price: f64,
    /// Exit time as Unix milliseconds; must not precede the entry time.
    pub exit_time_ms: i64,
    /// Exit fee in quote currency; must be finite and not negative.
    pub exit_fee: f64,
}

/// One round-trip trade: entry fill plus an optional exit fill.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeRecord {
    /// Caller-supplied unique identifier for this round trip.
    pub id: String,
    /// Market symbol, e.g. `"BTCUSDT"`.
    pub symbol: String,
    /// Position direction.
    pub side: TradeSide,
    /// Base-asset quantity traded.
    pub quantity: f64,
    /// Entry fill price in quote currency.
    pub entry_price: f64,
    /// Entry time as Unix milliseconds.
    pub entry_time_ms: i64,
    /// Entry fee in quote currency.
    pub entry_fee: f64,
    /// Exit fill price, present once closed.
    pub exit_price: Option<f64>,
    /// Exit time as Unix milliseconds, present once closed.
    pub exit_time_ms: Option<i64>,
    /// Exit fee in quote currency; zero while open.
    pub exit_fee: f64,
}

fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains(',') && !value.contains('\n')
}

fn valid_positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn valid_fee(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

impl TradeRecord {
    /// Opens a new record after validating every field.
    pub fn new(params: NewTrade) -> Result<Self, TradeRecordError> {
        if !valid_label(&params.id) {
            return Err(TradeRecordError::InvalidId);
        }
        if !valid_label(&params.symbol) {
            return Err(TradeRecordError::InvalidSymbol);
        }
        if !valid_positive(params.quantity) {
            return Err(TradeRecordError::InvalidQuantity);
        }
        if !valid_positive(params.entry_price) {
            return Err(TradeRecordError::InvalidPrice);
        }
        if !valid_fee(params.entry_fee) {
            return Err(TradeRecordError::InvalidFee);
        }
        if params.entry_time_ms < 0 {
            return Err(TradeRecordError::InvalidTimestamp);
        }
        Ok(Self {
            id: params.id,
            symbol: params.symbol,
            side: params.side,
            quantity: params.quantity,
            entry_price: params.entry_price,
            entry_time_ms: params.entry_time_ms,
            entry_fee: params.entry_fee,
            exit_price: None,
            exit_time_ms: None,
            exit_fee: 0.0,
        })
    }

    /// Closes an open record with its exit fill.
    ///
    /// Returns [`TradeRecordError::AlreadyClosed`] without mutating the
    /// record if it was already closed, and validates the exit fields
    /// before applying any of them.
    pub fn close(&mut self, params: CloseTrade) -> Result<(), TradeRecordError> {
        if self.is_closed() {
            return Err(TradeRecordError::AlreadyClosed);
        }
        if !valid_positive(params.exit_price) {
            return Err(TradeRecordError::InvalidPrice);
        }
        if !valid_fee(params.exit_fee) {
            return Err(TradeRecordError::InvalidFee);
        }
        if params.exit_time_ms < self.entry_time_ms {
            return Err(TradeRecordError::InvalidTimestamp);
        }
        self.exit_price = Some(params.exit_price);
        self.exit_time_ms = Some(params.exit_time_ms);
        self.exit_fee = params.exit_fee;
        Ok(())
    }

    /// Current lifecycle state.
    pub fn status(&self) -> TradeStatus {
        if self.exit_price.is_some() {
            TradeStatus::Closed
        } else {
            TradeStatus::Open
        }
    }

    /// Whether the exit fill has been recorded.
    pub fn is_closed(&self) -> bool {
        self.status() == TradeStatus::Closed
    }

    /// Whether the position is still open.
    pub fn is_open(&self) -> bool {
        self.status() == TradeStatus::Open
    }

    /// Entry notional value (`entry_price * quantity`) in quote currency.
    pub fn entry_notional(&self) -> f64 {
        self.entry_price * self.quantity
    }

    /// Exit notional value, or `None` while open.
    pub fn exit_notional(&self) -> Option<f64> {
        self.exit_price.map(|price| price * self.quantity)
    }

    /// Total fees paid so far (entry fee, plus exit fee once closed).
    pub fn total_fees(&self) -> f64 {
        self.entry_fee + self.exit_fee
    }

    /// Gross realised PnL before fees, or `None` while open.
    ///
    /// Long: `(exit - entry) * quantity`.
    /// Short: `(entry - exit) * quantity`.
    pub fn gross_pnl(&self) -> Option<f64> {
        self.exit_price
            .map(|exit| self.side.sign() * (exit - self.entry_price) * self.quantity)
    }

    /// Net realised PnL after entry and exit fees, or `None` while open.
    pub fn net_pnl(&self) -> Option<f64> {
        self.gross_pnl().map(|gross| gross - self.total_fees())
    }

    /// Unrealised PnL at `mark_price`, net of the entry fee only.
    ///
    /// Returns `None` for a closed record or a non-positive/non-finite
    /// mark price, rather than guessing.
    pub fn unrealised_pnl(&self, mark_price: f64) -> Option<f64> {
        if self.is_closed() || !valid_positive(mark_price) {
            return None;
        }
        let gross = self.side.sign() * (mark_price - self.entry_price) * self.quantity;
        Some(gross - self.entry_fee)
    }

    /// Net PnL as a percentage of entry notional, or `None` while open.
    pub fn net_pnl_percent(&self) -> Option<f64> {
        let notional = self.entry_notional();
        if !valid_positive(notional) {
            return None;
        }
        self.net_pnl().map(|net| net / notional * 100.0)
    }

    /// Holding duration in milliseconds, or `None` while open.
    ///
    /// Uses checked subtraction, so extreme timestamps yield `None`
    /// instead of overflowing.
    pub fn duration_ms(&self) -> Option<i64> {
        self.exit_time_ms
            .and_then(|exit| exit.checked_sub(self.entry_time_ms))
    }

    /// Win/loss/breakeven classification from net PnL.
    pub fn outcome(&self) -> TradeOutcome {
        match self.net_pnl() {
            None => TradeOutcome::Open,
            Some(net) if net > PNL_EPSILON => TradeOutcome::Win,
            Some(net) if net < -PNL_EPSILON => TradeOutcome::Loss,
            Some(_) => TradeOutcome::Breakeven,
        }
    }

    /// CSV header matching [`TradeRecord::to_csv_row`].
    pub fn csv_header() -> &'static str {
        "id,symbol,side,quantity,entry_price,entry_time_ms,entry_fee,\
         exit_price,exit_time_ms,exit_fee,net_pnl"
    }

    /// One CSV row for this record; exit and PnL fields are empty while open.
    ///
    /// Ids and symbols are validated to contain no commas or newlines, so
    /// no quoting is needed.
    pub fn to_csv_row(&self) -> String {
        let exit_price = self.exit_price.map_or_else(String::new, |v| v.to_string());
        let exit_time = self
            .exit_time_ms
            .map_or_else(String::new, |v| v.to_string());
        let net_pnl = self.net_pnl().map_or_else(String::new, |v| v.to_string());
        format!(
            "{},{},{},{},{},{},{},{},{},{},{}",
            self.id,
            self.symbol,
            self.side.as_str(),
            self.quantity,
            self.entry_price,
            self.entry_time_ms,
            self.entry_fee,
            exit_price,
            exit_time,
            self.exit_fee,
            net_pnl,
        )
    }
}

/// Aggregate statistics over a set of trade records.
///
/// Only closed records contribute to PnL figures; open records are counted
/// separately. Averages over an empty set are `0.0`, and ratios that would
/// divide by zero are `None`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TradeSummary {
    /// Total records considered.
    pub total: usize,
    /// Records still open.
    pub open: usize,
    /// Records closed.
    pub closed: usize,
    /// Closed records with net PnL above [`PNL_EPSILON`].
    pub wins: usize,
    /// Closed records with net PnL below `-PNL_EPSILON`.
    pub losses: usize,
    /// Closed records with net PnL within [`PNL_EPSILON`] of zero.
    pub breakevens: usize,
    /// Sum of gross PnL over closed records.
    pub gross_pnl: f64,
    /// Sum of net PnL over closed records.
    pub net_pnl: f64,
    /// Sum of all fees (entry fees of open records included).
    pub total_fees: f64,
    /// Sum of net PnL over winning records only.
    pub total_wins: f64,
    /// Sum of net PnL over losing records only (negative or zero).
    pub total_losses: f64,
    /// Largest single net PnL among closed records, if any.
    pub best_net_pnl: Option<f64>,
    /// Smallest single net PnL among closed records, if any.
    pub worst_net_pnl: Option<f64>,
}

impl TradeSummary {
    /// Builds a summary from any slice of records, including an empty one.
    pub fn from_records(records: &[TradeRecord]) -> Self {
        let mut summary = Self::default();
        for record in records {
            summary.total = summary.total.saturating_add(1);
            summary.total_fees += record.total_fees();
            match record.net_pnl() {
                None => summary.open = summary.open.saturating_add(1),
                Some(net) => {
                    summary.closed = summary.closed.saturating_add(1);
                    summary.net_pnl += net;
                    if let Some(gross) = record.gross_pnl() {
                        summary.gross_pnl += gross;
                    }
                    match record.outcome() {
                        TradeOutcome::Win => {
                            summary.wins = summary.wins.saturating_add(1);
                            summary.total_wins += net;
                        }
                        TradeOutcome::Loss => {
                            summary.losses = summary.losses.saturating_add(1);
                            summary.total_losses += net;
                        }
                        TradeOutcome::Breakeven => {
                            summary.breakevens = summary.breakevens.saturating_add(1);
                        }
                        TradeOutcome::Open => {}
                    }
                    summary.best_net_pnl = Some(match summary.best_net_pnl {
                        Some(best) if best >= net => best,
                        _ => net,
                    });
                    summary.worst_net_pnl = Some(match summary.worst_net_pnl {
                        Some(worst) if worst <= net => worst,
                        _ => net,
                    });
                }
            }
        }
        summary
    }

    /// Fraction of closed records that were wins, in `0.0..=1.0`.
    ///
    /// Returns `None` when nothing has closed yet.
    pub fn win_rate(&self) -> Option<f64> {
        if self.closed == 0 {
            None
        } else {
            Some(self.wins as f64 / self.closed as f64)
        }
    }

    /// Mean net PnL per closed record; `0.0` when nothing has closed.
    pub fn expectancy(&self) -> f64 {
        if self.closed == 0 {
            0.0
        } else {
            self.net_pnl / self.closed as f64
        }
    }

    /// Mean net PnL of winning records; `0.0` when there are no wins.
    pub fn average_win(&self) -> f64 {
        if self.wins == 0 {
            0.0
        } else {
            self.total_wins / self.wins as f64
        }
    }

    /// Mean net PnL of losing records (negative); `0.0` when no losses.
    pub fn average_loss(&self) -> f64 {
        if self.losses == 0 {
            0.0
        } else {
            self.total_losses / self.losses as f64
        }
    }

    /// Total wins divided by the magnitude of total losses.
    ///
    /// Returns `None` when there are no losses to divide by.
    pub fn profit_factor(&self) -> Option<f64> {
        if self.total_losses < -PNL_EPSILON {
            Some(self.total_wins / self.total_losses.abs())
        } else {
            None
        }
    }
}

/// Net realised PnL summed over closed records for one symbol.
///
/// Returns `0.0` when no closed record matches, including for an empty
/// slice or an empty symbol.
pub fn net_pnl_for_symbol(records: &[TradeRecord], symbol: &str) -> f64 {
    records
        .iter()
        .filter(|record| record.symbol == symbol)
        .filter_map(TradeRecord::net_pnl)
        .sum()
}

/// Closed records for one symbol, in input order.
pub fn closed_for_symbol<'a>(records: &'a [TradeRecord], symbol: &str) -> Vec<&'a TradeRecord> {
    records
        .iter()
        .filter(|record| record.symbol == symbol && record.is_closed())
        .collect()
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

    fn long_trade(id: &str, entry: f64, exit: Option<f64>) -> TradeRecord {
        let mut record = TradeRecord::new(NewTrade {
            id: id.to_string(),
            symbol: "BTCUSDT".to_string(),
            side: TradeSide::Long,
            quantity: 0.5,
            entry_price: entry,
            entry_time_ms: 1_000,
            entry_fee: 1.0,
        })
        .expect("valid long trade");
        if let Some(exit_price) = exit {
            record
                .close(CloseTrade {
                    exit_price,
                    exit_time_ms: 61_000,
                    exit_fee: 1.0,
                })
                .expect("valid close");
        }
        record
    }

    #[test]
    fn long_trade_net_pnl_subtracts_both_fees() {
        let record = long_trade("t1", 100.0, Some(110.0));
        assert!(record.is_closed());
        assert_close(record.gross_pnl().expect("closed"), 5.0);
        assert_close(record.net_pnl().expect("closed"), 3.0);
        assert_close(record.total_fees(), 2.0);
        assert_close(record.net_pnl_percent().expect("closed"), 6.0);
        assert_eq!(record.duration_ms(), Some(60_000));
        assert_eq!(record.outcome(), TradeOutcome::Win);
    }

    #[test]
    fn short_trade_profits_when_price_falls() {
        let mut record = TradeRecord::new(NewTrade {
            id: "t2".to_string(),
            symbol: "ETHUSDT".to_string(),
            side: TradeSide::Short,
            quantity: 2.0,
            entry_price: 50.0,
            entry_time_ms: 0,
            entry_fee: 0.5,
        })
        .expect("valid short trade");
        assert_eq!(record.outcome(), TradeOutcome::Open);
        assert_close(record.unrealised_pnl(40.0).expect("open"), 19.5);
        record
            .close(CloseTrade {
                exit_price: 60.0,
                exit_time_ms: 10,
                exit_fee: 0.5,
            })
            .expect("valid close");
        assert_close(record.net_pnl().expect("closed"), -21.0);
        assert_eq!(record.outcome(), TradeOutcome::Loss);
        assert!(record.unrealised_pnl(40.0).is_none());
    }

    #[test]
    fn invalid_inputs_are_rejected_without_panicking() {
        let bad_quantity = TradeRecord::new(NewTrade {
            id: "t3".to_string(),
            symbol: "BTCUSDT".to_string(),
            side: TradeSide::Long,
            quantity: 0.0,
            entry_price: 100.0,
            entry_time_ms: 0,
            entry_fee: 0.0,
        });
        assert_eq!(bad_quantity, Err(TradeRecordError::InvalidQuantity));

        let mut record = long_trade("t4", 100.0, None);
        let early_exit = record.close(CloseTrade {
            exit_price: 101.0,
            exit_time_ms: 999,
            exit_fee: 0.0,
        });
        assert_eq!(early_exit, Err(TradeRecordError::InvalidTimestamp));
        assert!(record.is_open());

        let mut closed = long_trade("t5", 100.0, Some(100.0));
        let second_close = closed.close(CloseTrade {
            exit_price: 101.0,
            exit_time_ms: 62_000,
            exit_fee: 0.0,
        });
        assert_eq!(second_close, Err(TradeRecordError::AlreadyClosed));
    }

    #[test]
    fn summary_aggregates_closed_and_open_records() {
        let records = vec![
            long_trade("a", 100.0, Some(110.0)),
            long_trade("b", 100.0, Some(90.0)),
            long_trade("c", 100.0, None),
        ];
        let summary = TradeSummary::from_records(&records);
        assert_eq!(summary.total, 3);
        assert_eq!(summary.open, 1);
        assert_eq!(summary.closed, 2);
        assert_eq!(summary.wins, 1);
        assert_eq!(summary.losses, 1);
        assert_close(summary.net_pnl, -4.0);
        assert_close(summary.win_rate().expect("closed trades"), 0.5);
        assert_close(summary.expectancy(), -2.0);
        assert_close(summary.profit_factor().expect("has losses"), 3.0 / 7.0);
        assert_close(net_pnl_for_symbol(&records, "BTCUSDT"), -4.0);
        assert_close(net_pnl_for_symbol(&records, "DOGEUSDT"), 0.0);
        assert_eq!(closed_for_symbol(&records, "BTCUSDT").len(), 2);
    }

    #[test]
    fn empty_summary_and_csv_row_are_safe() {
        let summary = TradeSummary::from_records(&[]);
        assert_eq!(summary.total, 0);
        assert!(summary.win_rate().is_none());
        assert!(summary.profit_factor().is_none());
        assert_close(summary.expectancy(), 0.0);

        let open = long_trade("open-1", 100.0, None);
        let row = open.to_csv_row();
        assert_eq!(row.split(',').count(), 11);
        assert!(row.starts_with("open-1,BTCUSDT,long,"));
        assert_eq!(TradeRecord::csv_header().split(',').count(), 11);
    }
}
