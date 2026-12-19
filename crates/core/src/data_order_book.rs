//! Order book top-of-book and spread/depth math.
//!
//! This module is market-agnostic and self-contained: it uses only the
//! standard library, performs no network access, and knows nothing about
//! any particular venue. It models a snapshot of resting bids and asks as
//! price levels and derives the quantities a trading core typically needs
//! from such a snapshot: best bid/ask, spread (absolute and in basis
//! points), mid price, microprice, aggregated depth, order-book imbalance,
//! depth within a distance of the mid price, and the estimated cost of
//! walking the book for a given quantity.
//!
//! Conventions:
//!
//! * Bids are stored sorted by descending price, asks by ascending price,
//!   so the first level on each side is always the best price.
//! * Levels with a non-finite or non-positive price or quantity are
//!   discarded when a book is constructed.
//! * Duplicate prices on the same side are merged by summing quantities.
//! * Every derived value that is undefined for an empty or one-sided book
//!   is returned as `None` rather than panicking or inventing a number.
//! * Prices and quantities are `f64`. That is adequate for analytics and
//!   display; it is not a substitute for exact decimal accounting.

/// One resting price level: a price and the total quantity available there.
#[derive(Debug, Clone, Copy)]
pub struct PriceLevel {
    /// Price of the level. Valid levels have a finite, positive price.
    pub price: f64,
    /// Quantity available at the level. Valid levels have a finite,
    /// positive quantity.
    pub quantity: f64,
}

impl PriceLevel {
    /// Creates a level, returning `None` if the price or quantity is not
    /// finite and strictly positive.
    pub fn new(price: f64, quantity: f64) -> Option<Self> {
        let level = Self { price, quantity };
        if level.is_valid() {
            Some(level)
        } else {
            None
        }
    }

    /// Returns `true` when both price and quantity are finite and positive.
    pub fn is_valid(&self) -> bool {
        is_valid_level(*self)
    }

    /// Notional value of the level (`price * quantity`).
    ///
    /// Returns `0.0` for an invalid level or if the product overflows to a
    /// non-finite value.
    pub fn notional(&self) -> f64 {
        if !self.is_valid() {
            return 0.0;
        }
        let value = self.price * self.quantity;
        if value.is_finite() {
            value
        } else {
            0.0
        }
    }
}

/// Which side of the book a level or calculation refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Resting buy orders, best (highest) price first.
    Bid,
    /// Resting sell orders, best (lowest) price first.
    Ask,
}

impl Side {
    /// The opposite side of the book.
    pub fn opposite(&self) -> Self {
        match self {
            Self::Bid => Self::Ask,
            Self::Ask => Self::Bid,
        }
    }
}

/// Top-of-book summary, defined only when both sides are non-empty.
#[derive(Debug, Clone, Copy)]
pub struct TopOfBook {
    /// Highest bid level.
    pub best_bid: PriceLevel,
    /// Lowest ask level.
    pub best_ask: PriceLevel,
    /// `best_ask.price - best_bid.price`. Negative for a crossed book.
    pub spread: f64,
    /// Midpoint between best bid and best ask prices.
    pub mid_price: f64,
    /// Spread relative to the mid price, in basis points
    /// (1 bp = 0.01%). Negative for a crossed book.
    pub spread_bps: f64,
}

/// Aggregated depth over some number of levels on one side.
#[derive(Debug, Clone, Copy)]
pub struct DepthSummary {
    /// Side the summary was computed for.
    pub side: Side,
    /// Number of levels included in the summary.
    pub level_count: usize,
    /// Sum of quantities over the included levels.
    pub total_quantity: f64,
    /// Sum of `price * quantity` over the included levels.
    pub total_notional: f64,
    /// Quantity-weighted average price, or `None` if there is no quantity.
    pub average_price: Option<f64>,
    /// Best price among the included levels, if any.
    pub best_price: Option<f64>,
    /// Worst (deepest) price among the included levels, if any.
    pub worst_price: Option<f64>,
}

/// Estimated result of consuming liquidity on one side of the book.
///
/// Walking the ask side models a market buy; walking the bid side models a
/// market sell. This is an estimate from a static snapshot, not a promise
/// of execution.
#[derive(Debug, Clone, Copy)]
pub struct FillEstimate {
    /// Side that was consumed.
    pub side: Side,
    /// Quantity the caller asked to fill.
    pub requested_quantity: f64,
    /// Quantity the book could actually supply.
    pub filled_quantity: f64,
    /// Unfilled remainder (`requested - filled`), never negative.
    pub remaining_quantity: f64,
    /// Total notional paid or received for the filled part.
    pub total_notional: f64,
    /// Quantity-weighted average fill price, or `None` if nothing filled.
    pub average_price: Option<f64>,
    /// Deepest price touched, or `None` if nothing filled.
    pub worst_price: Option<f64>,
    /// Number of levels at least partially consumed.
    pub levels_consumed: usize,
    /// Slippage of the average price versus the best price on that side,
    /// in basis points. Positive means the fill was worse than the top of
    /// book. `None` if nothing filled.
    pub slippage_bps: Option<f64>,
}

/// Returns `true` when a level has a finite, positive price and quantity.
pub fn is_valid_level(level: PriceLevel) -> bool {
    level.price.is_finite()
        && level.price > 0.0
        && level.quantity.is_finite()
        && level.quantity > 0.0
}

/// Mid price between a bid and an ask price.
///
/// Returns `None` unless both prices are finite and positive.
pub fn mid_price_from(best_bid_price: f64, best_ask_price: f64) -> Option<f64> {
    if !best_bid_price.is_finite()
        || !best_ask_price.is_finite()
        || best_bid_price <= 0.0
        || best_ask_price <= 0.0
    {
        return None;
    }
    // Halving each side first avoids overflow for very large prices.
    let mid = best_bid_price / 2.0 + best_ask_price / 2.0;
    if mid.is_finite() && mid > 0.0 {
        Some(mid)
    } else {
        None
    }
}

/// Spread in basis points relative to the mid price.
///
/// Returns `None` unless both prices are finite and positive. The result is
/// negative for a crossed pair (`best_bid_price > best_ask_price`).
pub fn spread_bps_from(best_bid_price: f64, best_ask_price: f64) -> Option<f64> {
    let mid = mid_price_from(best_bid_price, best_ask_price)?;
    let spread = best_ask_price - best_bid_price;
    if !spread.is_finite() {
        return None;
    }
    let bps = spread / mid * 10_000.0;
    if bps.is_finite() {
        Some(bps)
    } else {
        None
    }
}

/// Normalizes raw levels for one side of a book.
///
/// Invalid levels are dropped, duplicate prices are merged by summing
/// quantities, and the result is sorted best-price-first (bids descending,
/// asks ascending).
pub fn normalize_levels(levels: Vec<PriceLevel>, side: Side) -> Vec<PriceLevel> {
    let mut valid: Vec<PriceLevel> = levels
        .into_iter()
        .filter(|level| level.is_valid())
        .collect();
    match side {
        Side::Bid => valid.sort_by(|a, b| b.price.total_cmp(&a.price)),
        Side::Ask => valid.sort_by(|a, b| a.price.total_cmp(&b.price)),
    }
    let mut merged: Vec<PriceLevel> = Vec::with_capacity(valid.len());
    for level in valid {
        match merged.last_mut() {
            Some(last) if last.price.to_bits() == level.price.to_bits() => {
                let summed = last.quantity + level.quantity;
                if summed.is_finite() {
                    last.quantity = summed;
                }
            }
            _ => merged.push(level),
        }
    }
    merged
}

/// A snapshot of an order book: sorted bid and ask price levels.
#[derive(Debug, Clone)]
pub struct OrderBook {
    /// Bid levels, highest price first.
    pub bids: Vec<PriceLevel>,
    /// Ask levels, lowest price first.
    pub asks: Vec<PriceLevel>,
}

impl Default for OrderBook {
    fn default() -> Self {
        Self::empty()
    }
}

impl OrderBook {
    /// Builds a book from raw levels, normalizing both sides (see
    /// [`normalize_levels`]). Input order does not matter.
    pub fn new(bids: Vec<PriceLevel>, asks: Vec<PriceLevel>) -> Self {
        Self {
            bids: normalize_levels(bids, Side::Bid),
            asks: normalize_levels(asks, Side::Ask),
        }
    }

    /// An empty book with no levels on either side.
    pub fn empty() -> Self {
        Self {
            bids: Vec::new(),
            asks: Vec::new(),
        }
    }

    /// Levels on the requested side, best price first.
    pub fn levels(&self, side: Side) -> &[PriceLevel] {
        match side {
            Side::Bid => &self.bids,
            Side::Ask => &self.asks,
        }
    }

    /// Returns `true` when neither side has any level.
    pub fn is_empty(&self) -> bool {
        self.bids.is_empty() && self.asks.is_empty()
    }

    /// Number of bid levels.
    pub fn bid_level_count(&self) -> usize {
        self.bids.len()
    }

    /// Number of ask levels.
    pub fn ask_level_count(&self) -> usize {
        self.asks.len()
    }

    /// Total number of levels on both sides, saturating on overflow.
    pub fn total_level_count(&self) -> usize {
        self.bids.len().saturating_add(self.asks.len())
    }

    /// Highest bid level, if the bid side is non-empty.
    pub fn best_bid(&self) -> Option<PriceLevel> {
        self.bids.first().copied()
    }

    /// Lowest ask level, if the ask side is non-empty.
    pub fn best_ask(&self) -> Option<PriceLevel> {
        self.asks.first().copied()
    }

    /// Best level on the requested side, if that side is non-empty.
    pub fn best_level(&self, side: Side) -> Option<PriceLevel> {
        self.levels(side).first().copied()
    }

    /// Inserts or replaces the level at `level.price` on `side`, keeping
    /// the side sorted. A level with a non-positive or non-finite quantity
    /// removes any existing level at that price, mirroring how streaming
    /// depth updates delete levels.
    ///
    /// Returns `false` without changing the book if the price is not finite
    /// and positive.
    pub fn upsert(&mut self, side: Side, level: PriceLevel) -> bool {
        if !level.price.is_finite() || level.price <= 0.0 {
            return false;
        }
        let levels = match side {
            Side::Bid => &mut self.bids,
            Side::Ask => &mut self.asks,
        };
        levels.retain(|existing| existing.price.to_bits() != level.price.to_bits());
        if level.quantity.is_finite() && level.quantity > 0.0 {
            levels.push(level);
        }
        let taken = std::mem::take(levels);
        *levels = normalize_levels(taken, side);
        true
    }

    /// Removes the level at `price` on `side`. Returns `true` if a level
    /// was removed.
    pub fn remove_level(&mut self, side: Side, price: f64) -> bool {
        if !price.is_finite() || price <= 0.0 {
            return false;
        }
        let levels = match side {
            Side::Bid => &mut self.bids,
            Side::Ask => &mut self.asks,
        };
        let before = levels.len();
        levels.retain(|existing| existing.price.to_bits() != price.to_bits());
        levels.len() != before
    }

    /// Top-of-book summary, or `None` if either side is empty.
    pub fn top_of_book(&self) -> Option<TopOfBook> {
        let best_bid = self.best_bid()?;
        let best_ask = self.best_ask()?;
        let mid_price = mid_price_from(best_bid.price, best_ask.price)?;
        let spread_bps = spread_bps_from(best_bid.price, best_ask.price)?;
        Some(TopOfBook {
            best_bid,
            best_ask,
            spread: best_ask.price - best_bid.price,
            mid_price,
            spread_bps,
        })
    }

    /// Absolute spread (`best ask - best bid`), or `None` if either side
    /// is empty. Negative for a crossed book.
    pub fn spread(&self) -> Option<f64> {
        let top = self.top_of_book()?;
        Some(top.spread)
    }

    /// Spread in basis points relative to the mid price, or `None` if
    /// either side is empty.
    pub fn spread_bps(&self) -> Option<f64> {
        let top = self.top_of_book()?;
        Some(top.spread_bps)
    }

    /// Mid price between best bid and best ask, or `None` if either side
    /// is empty.
    pub fn mid_price(&self) -> Option<f64> {
        let top = self.top_of_book()?;
        Some(top.mid_price)
    }

    /// Microprice: the top-of-book prices weighted by the opposite side's
    /// quantity, so a heavier bid side pulls the value toward the ask.
    ///
    /// Returns `None` if either side is empty.
    pub fn microprice(&self) -> Option<f64> {
        let bid = self.best_bid()?;
        let ask = self.best_ask()?;
        let total_quantity = bid.quantity + ask.quantity;
        if !total_quantity.is_finite() || total_quantity <= 0.0 {
            return None;
        }
        let weighted = bid.price * ask.quantity + ask.price * bid.quantity;
        if !weighted.is_finite() {
            return None;
        }
        let microprice = weighted / total_quantity;
        if microprice.is_finite() && microprice > 0.0 {
            Some(microprice)
        } else {
            None
        }
    }

    /// Returns `true` when the best bid is strictly above the best ask,
    /// which indicates a stale or inconsistent snapshot.
    pub fn is_crossed(&self) -> bool {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => bid.price > ask.price,
            _ => false,
        }
    }

    /// Returns `true` when the best bid and best ask prices are equal
    /// (within floating-point epsilon), i.e. the book is locked.
    pub fn is_locked(&self) -> bool {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => (bid.price - ask.price).abs() <= f64::EPSILON,
            _ => false,
        }
    }

    /// Aggregated depth over at most `max_levels` best levels on `side`.
    ///
    /// `max_levels` of zero, or an empty side, yields an empty summary
    /// with zero totals and `None` prices.
    pub fn depth(&self, side: Side, max_levels: usize) -> DepthSummary {
        let levels = self.levels(side);
        let included = &levels[..max_levels.min(levels.len())];
        summarize_levels(side, included)
    }

    /// Total quantity over at most `max_levels` best levels on `side`.
    pub fn total_quantity(&self, side: Side, max_levels: usize) -> f64 {
        self.depth(side, max_levels).total_quantity
    }

    /// Order-book imbalance over at most `max_levels` levels per side:
    /// `(bid_quantity - ask_quantity) / (bid_quantity + ask_quantity)`.
    ///
    /// The result lies in `[-1.0, 1.0]`; positive means more bid quantity.
    /// Returns `None` when both sides have zero quantity in range.
    pub fn imbalance(&self, max_levels: usize) -> Option<f64> {
        let bid_quantity = self.total_quantity(Side::Bid, max_levels);
        let ask_quantity = self.total_quantity(Side::Ask, max_levels);
        let total = bid_quantity + ask_quantity;
        if !total.is_finite() || total <= 0.0 {
            return None;
        }
        let imbalance = (bid_quantity - ask_quantity) / total;
        if imbalance.is_finite() {
            Some(imbalance.clamp(-1.0, 1.0))
        } else {
            None
        }
    }

    /// Depth on `side` restricted to levels whose price is within `bps`
    /// basis points of the mid price.
    ///
    /// Returns `None` if the book has no mid price (a side is empty) or
    /// `bps` is negative or non-finite.
    pub fn depth_within_bps(&self, side: Side, bps: f64) -> Option<DepthSummary> {
        if !bps.is_finite() || bps < 0.0 {
            return None;
        }
        let mid = self.mid_price()?;
        let tolerance = mid * bps / 10_000.0;
        if !tolerance.is_finite() {
            return None;
        }
        let included: Vec<PriceLevel> = self
            .levels(side)
            .iter()
            .copied()
            .filter(|level| (level.price - mid).abs() <= tolerance)
            .collect();
        Some(summarize_levels(side, &included))
    }

    /// Estimates filling `quantity` by consuming levels on `side`, best
    /// price first.
    ///
    /// Returns `None` if `quantity` is not finite and positive. If the
    /// side cannot supply the full quantity, the estimate reports the
    /// partial fill and the remaining quantity instead of failing.
    pub fn walk_book(&self, side: Side, quantity: f64) -> Option<FillEstimate> {
        if !quantity.is_finite() || quantity <= 0.0 {
            return None;
        }
        let levels = self.levels(side);
        let mut remaining = quantity;
        let mut filled = 0.0_f64;
        let mut notional = 0.0_f64;
        let mut worst_price: Option<f64> = None;
        let mut levels_consumed = 0_usize;
        for level in levels {
            if remaining <= 0.0 {
                break;
            }
            if !level.is_valid() {
                continue;
            }
            let taken = remaining.min(level.quantity);
            let cost = taken * level.price;
            if !cost.is_finite() {
                break;
            }
            filled += taken;
            notional += cost;
            remaining -= taken;
            worst_price = Some(level.price);
            levels_consumed = levels_consumed.saturating_add(1);
        }
        remaining = remaining.max(0.0);
        let average_price = if filled > 0.0 && notional.is_finite() {
            let average = notional / filled;
            if average.is_finite() && average > 0.0 {
                Some(average)
            } else {
                None
            }
        } else {
            None
        };
        let slippage_bps = match (average_price, levels.first()) {
            (Some(average), Some(best)) if best.price > 0.0 => {
                let difference = match side {
                    Side::Ask => average - best.price,
                    Side::Bid => best.price - average,
                };
                let bps = difference / best.price * 10_000.0;
                if bps.is_finite() {
                    Some(bps)
                } else {
                    None
                }
            }
            _ => None,
        };
        if !notional.is_finite() {
            notional = 0.0;
        }
        Some(FillEstimate {
            side,
            requested_quantity: quantity,
            filled_quantity: filled,
            remaining_quantity: remaining,
            total_notional: notional,
            average_price,
            worst_price,
            levels_consumed,
            slippage_bps,
        })
    }
}

/// Summarizes an already-selected slice of levels into a [`DepthSummary`].
///
/// The slice is expected to be best-price-first, as stored in an
/// [`OrderBook`]; invalid levels inside it are skipped.
pub fn summarize_levels(side: Side, levels: &[PriceLevel]) -> DepthSummary {
    let mut level_count = 0_usize;
    let mut total_quantity = 0.0_f64;
    let mut total_notional = 0.0_f64;
    let mut best_price: Option<f64> = None;
    let mut worst_price: Option<f64> = None;
    for level in levels {
        if !level.is_valid() {
            continue;
        }
        let notional = level.notional();
        let new_quantity = total_quantity + level.quantity;
        let new_notional = total_notional + notional;
        if !new_quantity.is_finite() || !new_notional.is_finite() {
            break;
        }
        total_quantity = new_quantity;
        total_notional = new_notional;
        level_count = level_count.saturating_add(1);
        if best_price.is_none() {
            best_price = Some(level.price);
        }
        worst_price = Some(level.price);
    }
    let average_price = if total_quantity > 0.0 {
        let average = total_notional / total_quantity;
        if average.is_finite() && average > 0.0 {
            Some(average)
        } else {
            None
        }
    } else {
        None
    };
    DepthSummary {
        side,
        level_count,
        total_quantity,
        total_notional,
        average_price,
        best_price,
        worst_price,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(price: f64, quantity: f64) -> PriceLevel {
        PriceLevel::new(price, quantity).expect("test level should be valid")
    }

    fn sample_book() -> OrderBook {
        OrderBook::new(
            vec![level(99.0, 2.0), level(100.0, 1.0), level(98.0, 3.0)],
            vec![level(102.0, 4.0), level(101.0, 1.5), level(103.0, 2.5)],
        )
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn construction_sorts_and_merges_levels() {
        let book = OrderBook::new(
            vec![
                level(100.0, 1.0),
                level(101.0, 2.0),
                level(100.0, 0.5),
                PriceLevel {
                    price: -1.0,
                    quantity: 5.0,
                },
                PriceLevel {
                    price: 99.0,
                    quantity: f64::NAN,
                },
            ],
            vec![level(103.0, 1.0), level(102.0, 1.0)],
        );
        assert_eq!(book.bid_level_count(), 2);
        assert_eq!(book.ask_level_count(), 2);
        assert_eq!(book.total_level_count(), 4);
        let best_bid = book.best_bid().expect("bid side should be non-empty");
        assert_close(best_bid.price, 101.0);
        assert_close(book.bids[1].price, 100.0);
        assert_close(book.bids[1].quantity, 1.5);
        let best_ask = book.best_ask().expect("ask side should be non-empty");
        assert_close(best_ask.price, 102.0);
    }

    #[test]
    fn top_of_book_spread_mid_and_microprice() {
        let book = sample_book();
        let top = book.top_of_book().expect("both sides are non-empty");
        assert_close(top.best_bid.price, 100.0);
        assert_close(top.best_ask.price, 101.0);
        assert_close(top.spread, 1.0);
        assert_close(top.mid_price, 100.5);
        assert_close(top.spread_bps, 1.0 / 100.5 * 10_000.0);
        assert_close(book.spread().expect("spread"), 1.0);
        assert_close(book.mid_price().expect("mid"), 100.5);
        // Bid qty 1.0 at 100, ask qty 1.5 at 101:
        // (100 * 1.5 + 101 * 1.0) / 2.5 = 100.4.
        assert_close(book.microprice().expect("microprice"), 100.4);
        assert!(!book.is_crossed());
        assert!(!book.is_locked());
    }

    #[test]
    fn empty_and_one_sided_books_return_none() {
        let empty = OrderBook::empty();
        assert!(empty.is_empty());
        assert!(empty.best_bid().is_none());
        assert!(empty.best_ask().is_none());
        assert!(empty.top_of_book().is_none());
        assert!(empty.spread().is_none());
        assert!(empty.spread_bps().is_none());
        assert!(empty.mid_price().is_none());
        assert!(empty.microprice().is_none());
        assert!(empty.imbalance(5).is_none());
        assert!(empty.depth_within_bps(Side::Bid, 100.0).is_none());
        assert!(!empty.is_crossed());
        assert!(!empty.is_locked());

        let one_sided = OrderBook::new(vec![level(100.0, 1.0)], Vec::new());
        assert!(!one_sided.is_empty());
        assert!(one_sided.top_of_book().is_none());
        assert!(one_sided.mid_price().is_none());
        assert_close(one_sided.total_quantity(Side::Bid, 10), 1.0);
        assert_close(one_sided.total_quantity(Side::Ask, 10), 0.0);
    }

    #[test]
    fn depth_and_imbalance_aggregate_levels() {
        let book = sample_book();
        let bid_depth = book.depth(Side::Bid, 2);
        assert_eq!(bid_depth.level_count, 2);
        assert_close(bid_depth.total_quantity, 3.0);
        assert_close(bid_depth.total_notional, 100.0 + 198.0);
        assert_close(bid_depth.average_price.expect("average price"), 298.0 / 3.0);
        assert_close(bid_depth.best_price.expect("best price"), 100.0);
        assert_close(bid_depth.worst_price.expect("worst price"), 99.0);

        let no_depth = book.depth(Side::Ask, 0);
        assert_eq!(no_depth.level_count, 0);
        assert_close(no_depth.total_quantity, 0.0);
        assert!(no_depth.average_price.is_none());

        // Top level only: (1.0 - 1.5) / 2.5 = -0.2.
        assert_close(book.imbalance(1).expect("imbalance"), -0.2);
        // All levels: bids 6.0, asks 8.0, so -2.0 / 14.0.
        assert_close(book.imbalance(10).expect("imbalance"), -2.0 / 14.0);
    }

    #[test]
    fn depth_within_bps_filters_by_distance_from_mid() {
        let book = sample_book();
        // Mid is 100.5; 100 bps is about 1.005, so only the 101 ask and
        // the 100 bid qualify.
        let ask_depth = book.depth_within_bps(Side::Ask, 100.0).expect("depth");
        assert_eq!(ask_depth.level_count, 1);
        assert_close(ask_depth.total_quantity, 1.5);
        let bid_depth = book.depth_within_bps(Side::Bid, 100.0).expect("depth");
        assert_eq!(bid_depth.level_count, 1);
        assert_close(bid_depth.total_quantity, 1.0);
        assert!(book.depth_within_bps(Side::Bid, -1.0).is_none());
        assert!(book.depth_within_bps(Side::Bid, f64::NAN).is_none());
    }

    #[test]
    fn walk_book_estimates_partial_and_full_fills() {
        let book = sample_book();
        // Buy 2.5: 1.5 at 101 and 1.0 at 102.
        let fill = book.walk_book(Side::Ask, 2.5).expect("fill estimate");
        assert_close(fill.filled_quantity, 2.5);
        assert_close(fill.remaining_quantity, 0.0);
        assert_close(fill.total_notional, 1.5 * 101.0 + 102.0);
        assert_close(
            fill.average_price.expect("average"),
            (1.5 * 101.0 + 102.0) / 2.5,
        );
        assert_close(fill.worst_price.expect("worst price"), 102.0);
        assert_eq!(fill.levels_consumed, 2);
        let slippage = fill.slippage_bps.expect("slippage");
        assert!(slippage > 0.0);

        // Selling more than the bid side holds fills only what exists.
        let oversized = book.walk_book(Side::Bid, 100.0).expect("fill estimate");
        assert_close(oversized.filled_quantity, 6.0);
        assert_close(oversized.remaining_quantity, 94.0);
        assert_eq!(oversized.levels_consumed, 3);
        assert_close(oversized.worst_price.expect("worst price"), 98.0);

        assert!(book.walk_book(Side::Ask, 0.0).is_none());
        assert!(book.walk_book(Side::Ask, -1.0).is_none());
        assert!(book.walk_book(Side::Ask, f64::INFINITY).is_none());

        let empty_fill = OrderBook::empty().walk_book(Side::Ask, 1.0).expect("fill");
        assert_close(empty_fill.filled_quantity, 0.0);
        assert_close(empty_fill.remaining_quantity, 1.0);
        assert!(empty_fill.average_price.is_none());
        assert!(empty_fill.slippage_bps.is_none());
    }

    #[test]
    fn upsert_and_remove_keep_book_sorted() {
        let mut book = sample_book();
        assert!(book.upsert(Side::Bid, level(100.5, 0.25)));
        assert_close(book.best_bid().expect("best bid").price, 100.5);
        // Replacing an existing price updates its quantity in place.
        assert!(book.upsert(Side::Bid, level(100.5, 0.75)));
        assert_eq!(book.bid_level_count(), 4);
        assert_close(book.best_bid().expect("best bid").quantity, 0.75);
        // Zero quantity deletes the level.
        let removal = PriceLevel {
            price: 100.5,
            quantity: 0.0,
        };
        assert!(book.upsert(Side::Bid, removal));
        assert_close(book.best_bid().expect("best bid").price, 100.0);
        assert!(book.upsert(Side::Bid, level(100.0, 1.0)));
        assert!(book.remove_level(Side::Ask, 101.0));
        assert_close(book.best_ask().expect("best ask").price, 102.0);
        assert!(!book.remove_level(Side::Ask, 101.0));
        assert!(!book.remove_level(Side::Ask, f64::NAN));
    }

    #[test]
    fn crossed_and_locked_books_are_detected() {
        let crossed = OrderBook::new(vec![level(102.0, 1.0)], vec![level(101.0, 1.0)]);
        assert!(crossed.is_crossed());
        assert!(!crossed.is_locked());
        assert_close(crossed.spread().expect("spread"), -1.0);
        assert!(crossed.spread_bps().expect("spread bps") < 0.0);

        let locked = OrderBook::new(vec![level(101.0, 1.0)], vec![level(101.0, 2.0)]);
        assert!(locked.is_locked());
        assert!(!locked.is_crossed());
        assert_close(locked.spread().expect("spread"), 0.0);
    }

    #[test]
    fn invalid_levels_and_free_helpers_are_rejected() {
        assert!(PriceLevel::new(0.0, 1.0).is_none());
        assert!(PriceLevel::new(100.0, 0.0).is_none());
        assert!(PriceLevel::new(f64::NAN, 1.0).is_none());
        assert!(PriceLevel::new(100.0, f64::INFINITY).is_none());
        assert_close(level(100.0, 2.0).notional(), 200.0);
        let invalid = PriceLevel {
            price: -100.0,
            quantity: 2.0,
        };
        assert_close(invalid.notional(), 0.0);
        assert!(mid_price_from(0.0, 101.0).is_none());
        assert!(spread_bps_from(100.0, f64::NAN).is_none());
        assert_close(mid_price_from(100.0, 102.0).expect("mid"), 101.0);
        assert_eq!(Side::Bid.opposite(), Side::Ask);
        assert_eq!(Side::Ask.opposite(), Side::Bid);
    }
}
