//! Adverse slippage adjustment, in basis points, for walk-forward fills.
//!
//! In the Step 4 walk-forward backtest a signal is formed on a closed
//! bar and filled at the next bar's open (no look-ahead). Slippage
//! models the fill being worse than that reference open: a buy pays
//! more, a sell receives less, by a fixed fraction expressed in basis
//! points (bps), where 1 bp is 0.01% (`1 / 10_000`).
//!
//! The Step 4 default is [`DEFAULT_SLIPPAGE_BPS`] = 5 bps per side,
//! on top of the separate 10 bps fee per side (15 bps total cost per
//! side). Sensitivity runs vary the total cost per side over
//! 0/5/10/15/20 bps; this module only applies the slippage part a
//! caller hands it, it does not choose the scenario.
//!
//! This is a deliberately simple, constant-fraction model: it does
//! not depend on volatility, spread, order size, or liquidity, so it
//! can understate the cost of large or illiquid fills. It makes no
//! profit or accuracy claim; it only makes measured out-of-sample
//! results more conservative than frictionless fills would.
//!
//! Validity: a reference price must be finite and strictly positive,
//! and a slippage must be finite with `0 <= bps < 10_000` (at
//! 10_000 bps a sell fill would be zero or negative). Anything else
//! yields `None` rather than a fabricated price.

/// Basis points in one whole unit: 10_000 bps = 100%.
pub const BPS_DENOMINATOR: f64 = 10_000.0;

/// Step 4 default slippage: 5 bps (0.05%) adverse per side.
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;

/// Which side of a trade a fill is on. The strategy is long-only, so
/// `Buy` opens or adds to a position and `Sell` reduces or closes it;
/// both sides are slipped adversely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buying: the fill price moves up against the buyer.
    Buy,
    /// Selling: the fill price moves down against the seller.
    Sell,
}

impl Side {
    /// Sign of the adverse move: `+1.0` for a buy, `-1.0` for a sell.
    pub fn adverse_sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }
}

/// A validated slippage amount in basis points per side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlippageBps {
    bps: f64,
}

impl SlippageBps {
    /// Creates a slippage from `bps`, or `None` when it is not finite
    /// or outside `0 <= bps < 10_000`.
    pub fn new(bps: f64) -> Option<Self> {
        if is_valid_bps(bps) {
            Some(Self { bps })
        } else {
            None
        }
    }

    /// The Step 4 default of [`DEFAULT_SLIPPAGE_BPS`] per side.
    pub fn step4_default() -> Self {
        Self {
            bps: DEFAULT_SLIPPAGE_BPS,
        }
    }

    /// Zero slippage: fills exactly at the reference price. Useful as
    /// the frictionless end of a sensitivity sweep, not as a claim
    /// that real fills are frictionless.
    pub fn zero() -> Self {
        Self { bps: 0.0 }
    }

    /// The slippage in basis points.
    pub fn bps(self) -> f64 {
        self.bps
    }

    /// The slippage as a fraction: `bps / 10_000` (5 bps = 0.0005).
    pub fn fraction(self) -> f64 {
        self.bps / BPS_DENOMINATOR
    }

    /// Multiplier applied to a reference price for `side`:
    /// `1 + fraction` for a buy, `1 - fraction` for a sell.
    pub fn multiplier(self, side: Side) -> f64 {
        1.0 + side.adverse_sign() * self.fraction()
    }

    /// Adverse fill price for `side` from a reference price (the next
    /// bar's open). `None` when the reference price is not finite and
    /// strictly positive.
    pub fn fill_price(self, reference_price: f64, side: Side) -> Option<f64> {
        if is_valid_price(reference_price) {
            Some(reference_price * self.multiplier(side))
        } else {
            None
        }
    }

    /// Adverse buy fill: reference price marked up by the slippage.
    pub fn buy_fill_price(self, reference_price: f64) -> Option<f64> {
        self.fill_price(reference_price, Side::Buy)
    }

    /// Adverse sell fill: reference price marked down by the slippage.
    pub fn sell_fill_price(self, reference_price: f64) -> Option<f64> {
        self.fill_price(reference_price, Side::Sell)
    }

    /// Per-unit adverse amount, always non-negative: how much worse
    /// than the reference price one unit fills, on either side.
    /// `None` for an invalid reference price.
    pub fn adverse_amount_per_unit(self, reference_price: f64) -> Option<f64> {
        if is_valid_price(reference_price) {
            Some(reference_price * self.fraction())
        } else {
            None
        }
    }

    /// Total slippage cost in quote currency for `quantity` units at
    /// `reference_price`, on either side (the magnitude is the same).
    /// `None` when the price is invalid or the quantity is not finite
    /// and non-negative. A zero quantity costs exactly zero.
    pub fn cost(self, quantity: f64, reference_price: f64) -> Option<f64> {
        if quantity.is_finite() && quantity >= 0.0 {
            self.adverse_amount_per_unit(reference_price)
                .map(|per_unit| per_unit * quantity)
        } else {
            None
        }
    }

    /// Fraction lost to slippage alone on a round trip that buys and
    /// later sells at the same reference price:
    /// `1 - (1 - fraction) / (1 + fraction)`. At 5 bps this is just
    /// under 10 bps, because the sell markdown applies to a price
    /// already marked up on entry. Fees are not included.
    pub fn round_trip_drag_fraction(self) -> f64 {
        let fraction = self.fraction();
        1.0 - (1.0 - fraction) / (1.0 + fraction)
    }
}

impl Default for SlippageBps {
    /// The Step 4 default, [`DEFAULT_SLIPPAGE_BPS`] per side.
    fn default() -> Self {
        Self::step4_default()
    }
}

/// Whether `bps` is a usable slippage: finite and in
/// `0 <= bps < 10_000`.
pub fn is_valid_bps(bps: f64) -> bool {
    bps.is_finite() && (0.0..BPS_DENOMINATOR).contains(&bps)
}

/// Whether `price` is a usable reference price: finite and strictly
/// positive.
pub fn is_valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

/// Adverse fill price for `side` at `bps` slippage from
/// `reference_price`. `None` when either input is invalid.
pub fn adjusted_fill_price(reference_price: f64, bps: f64, side: Side) -> Option<f64> {
    SlippageBps::new(bps)?.fill_price(reference_price, side)
}

/// Adverse buy fill at `bps` slippage: `reference * (1 + bps / 10_000)`.
/// `None` when either input is invalid.
pub fn buy_fill_price(reference_price: f64, bps: f64) -> Option<f64> {
    adjusted_fill_price(reference_price, bps, Side::Buy)
}

/// Adverse sell fill at `bps` slippage: `reference * (1 - bps / 10_000)`.
/// `None` when either input is invalid.
pub fn sell_fill_price(reference_price: f64, bps: f64) -> Option<f64> {
    adjusted_fill_price(reference_price, bps, Side::Sell)
}

/// Total slippage cost in quote currency for `quantity` units at
/// `reference_price` and `bps` slippage, on either side. `None` when
/// any input is invalid.
pub fn slippage_cost(quantity: f64, reference_price: f64, bps: f64) -> Option<f64> {
    SlippageBps::new(bps)?.cost(quantity, reference_price)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn default_is_five_bps_per_side() {
        let slippage = SlippageBps::step4_default();
        assert_close(slippage.bps(), 5.0);
        assert_close(slippage.fraction(), 0.0005);
        assert_close(SlippageBps::default().bps(), DEFAULT_SLIPPAGE_BPS);
    }

    #[test]
    fn buy_fills_above_and_sell_below_reference() {
        // 5 bps on 100.0 is 0.05 adverse on each side.
        assert_close(buy_fill_price(100.0, 5.0).expect("valid"), 100.05);
        assert_close(sell_fill_price(100.0, 5.0).expect("valid"), 99.95);
        assert_close(
            adjusted_fill_price(100.0, 5.0, Side::Buy).expect("valid"),
            100.05,
        );
        assert_close(
            adjusted_fill_price(100.0, 5.0, Side::Sell).expect("valid"),
            99.95,
        );
    }

    #[test]
    fn zero_slippage_fills_at_reference() {
        let slippage = SlippageBps::zero();
        assert_close(slippage.buy_fill_price(64_000.0).expect("valid"), 64_000.0);
        assert_close(slippage.sell_fill_price(64_000.0).expect("valid"), 64_000.0);
        assert_close(slippage.round_trip_drag_fraction(), 0.0);
    }

    #[test]
    fn larger_bps_moves_fill_further_adversely() {
        // Sensitivity end: 20 bps on 250.0 is 0.50 adverse per side.
        assert_close(buy_fill_price(250.0, 20.0).expect("valid"), 250.50);
        assert_close(sell_fill_price(250.0, 20.0).expect("valid"), 249.50);
        let mild = buy_fill_price(250.0, 5.0).expect("valid");
        let harsh = buy_fill_price(250.0, 20.0).expect("valid");
        assert!(harsh > mild && mild > 250.0);
    }

    #[test]
    fn cost_scales_with_quantity_and_price() {
        // 2 units at 100.0 with 5 bps: 2 * 100.0 * 0.0005 = 0.10.
        assert_close(slippage_cost(2.0, 100.0, 5.0).expect("valid"), 0.10);
        assert_close(slippage_cost(0.0, 100.0, 5.0).expect("valid"), 0.0);
        let slippage = SlippageBps::step4_default();
        assert_close(
            slippage.adverse_amount_per_unit(100.0).expect("valid"),
            0.05,
        );
        assert_close(slippage.cost(2.0, 100.0).expect("valid"), 0.10);
    }

    #[test]
    fn round_trip_drag_is_just_under_twice_one_side() {
        let slippage = SlippageBps::step4_default();
        let drag = slippage.round_trip_drag_fraction();
        // 1 - 0.9995 / 1.0005 = 0.0009995002..., just under 10 bps.
        assert_close(drag, 1.0 - 0.9995 / 1.0005);
        assert!(drag > 0.0009 && drag < 0.0010);
        // Cross-check through the fill prices at one reference price.
        let entry = slippage.buy_fill_price(100.0).expect("valid");
        let exit = slippage.sell_fill_price(100.0).expect("valid");
        assert_close(1.0 - exit / entry, drag);
    }

    #[test]
    fn invalid_bps_is_rejected() {
        assert!(SlippageBps::new(-1.0).is_none());
        assert!(SlippageBps::new(10_000.0).is_none());
        assert!(SlippageBps::new(f64::NAN).is_none());
        assert!(SlippageBps::new(f64::INFINITY).is_none());
        assert!(buy_fill_price(100.0, -5.0).is_none());
        assert!(is_valid_bps(0.0));
        assert!(is_valid_bps(9_999.0));
        assert!(!is_valid_bps(10_000.0));
    }

    #[test]
    fn invalid_price_or_quantity_is_rejected() {
        let slippage = SlippageBps::step4_default();
        assert!(slippage.buy_fill_price(0.0).is_none());
        assert!(slippage.sell_fill_price(-100.0).is_none());
        assert!(slippage.fill_price(f64::NAN, Side::Buy).is_none());
        assert!(slippage.cost(-1.0, 100.0).is_none());
        assert!(slippage.cost(f64::NAN, 100.0).is_none());
        assert!(sell_fill_price(f64::INFINITY, 5.0).is_none());
        assert!(is_valid_price(0.01));
        assert!(!is_valid_price(0.0));
    }

    #[test]
    fn multipliers_are_symmetric_around_one() {
        let slippage = SlippageBps::new(15.0).expect("valid");
        assert_close(slippage.multiplier(Side::Buy), 1.0015);
        assert_close(slippage.multiplier(Side::Sell), 0.9985);
        assert_close(Side::Buy.adverse_sign(), 1.0);
        assert_close(Side::Sell.adverse_sign(), -1.0);
    }
}
