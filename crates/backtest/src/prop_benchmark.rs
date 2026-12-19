//! Property checks for the buy-and-hold benchmark.
//!
//! The benchmark is a single long round trip: buy at the entry price, sell at
//! the exit price. Fees and slippage are charged symmetrically on both sides
//! as basis points of the traded price, so the effective entry price is
//! `entry * (1 + c)` and the effective exit price is `exit * (1 - c)`, where
//! `c` is the combined per-side cost rate. The net return therefore satisfies
//! the identity
//!
//! `net_return = (exit / entry) * (1 - c) / (1 + c) - 1`.
//!
//! This module exposes that identity directly so callers (and the property
//! tests below) can verify any buy-and-hold figure against the raw price
//! ratio minus costs. It models nothing else: no funding, taxes, partial
//! fills, spread beyond the slippage term, or intra-period path. It makes no
//! claim that buy-and-hold, or any strategy compared against it, is
//! profitable; it only pins down the arithmetic of the benchmark itself.

/// Per-side transaction costs, expressed in basis points (1 bp = 0.01%).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostModel {
    /// Fee charged on each side, in basis points.
    pub fee_bps: f64,
    /// Slippage charged on each side, in basis points.
    pub slippage_bps: f64,
}

impl CostModel {
    /// Creates a cost model from per-side fee and slippage in basis points.
    pub const fn new(fee_bps: f64, slippage_bps: f64) -> Self {
        Self {
            fee_bps,
            slippage_bps,
        }
    }

    /// A frictionless cost model: no fee, no slippage.
    pub const fn zero() -> Self {
        Self::new(0.0, 0.0)
    }

    /// The Step 5 default costs: 10 bps fee plus 5 bps slippage per side.
    pub const fn step5_default() -> Self {
        Self::new(10.0, 5.0)
    }

    /// Combined per-side cost in basis points.
    pub fn total_bps(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }

    /// Combined per-side cost as a fraction (for example, 15 bps is 0.0015).
    ///
    /// Returns `None` when either component is negative or non-finite, or
    /// when the combined cost reaches 10,000 bps (100% of price), where the
    /// effective exit price would be zero or negative.
    pub fn rate(&self) -> Option<f64> {
        let total = self.total_bps();
        if self.fee_bps.is_finite()
            && self.slippage_bps.is_finite()
            && self.fee_bps >= 0.0
            && self.slippage_bps >= 0.0
            && total < 10_000.0
        {
            Some(total / 10_000.0)
        } else {
            None
        }
    }

    /// Whether this cost model is usable: see [`CostModel::rate`].
    pub fn is_valid(&self) -> bool {
        self.rate().is_some()
    }
}

impl Default for CostModel {
    fn default() -> Self {
        Self::step5_default()
    }
}

/// Whether `price` is a usable trade price: positive and finite.
fn valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

/// The raw price ratio `exit_price / entry_price`.
///
/// Returns `None` unless both prices are positive and finite.
pub fn price_ratio(entry_price: f64, exit_price: f64) -> Option<f64> {
    if valid_price(entry_price) && valid_price(exit_price) {
        Some(exit_price / entry_price)
    } else {
        None
    }
}

/// Gross buy-and-hold return before any costs: `exit / entry - 1`.
///
/// Returns `None` unless both prices are positive and finite.
pub fn gross_buy_hold_return(entry_price: f64, exit_price: f64) -> Option<f64> {
    price_ratio(entry_price, exit_price).map(|ratio| ratio - 1.0)
}

/// Net return implied by a price `ratio` under `costs`:
/// `ratio * (1 - c) / (1 + c) - 1`, where `c` is the per-side cost rate.
///
/// Returns `None` unless `ratio` is positive and finite and `costs` is valid.
pub fn net_return_from_ratio(ratio: f64, costs: CostModel) -> Option<f64> {
    if !valid_price(ratio) {
        return None;
    }
    let rate = costs.rate()?;
    Some(ratio * (1.0 - rate) / (1.0 + rate) - 1.0)
}

/// Net buy-and-hold return after per-side fees and slippage.
///
/// This is the price ratio minus costs in the precise sense of the module
/// identity: `(exit / entry) * (1 - c) / (1 + c) - 1`. Returns `None`
/// unless both prices are positive and finite and `costs` is valid.
pub fn net_buy_hold_return(entry_price: f64, exit_price: f64, costs: CostModel) -> Option<f64> {
    let ratio = price_ratio(entry_price, exit_price)?;
    net_return_from_ratio(ratio, costs)
}

/// Ending equity from investing `initial_equity` in the buy-and-hold round
/// trip: `initial_equity * (1 + net_return)`.
///
/// Returns `None` unless `initial_equity` is finite and non-negative and the
/// net return itself is defined.
pub fn net_buy_hold_equity(
    initial_equity: f64,
    entry_price: f64,
    exit_price: f64,
    costs: CostModel,
) -> Option<f64> {
    if !initial_equity.is_finite() || initial_equity < 0.0 {
        return None;
    }
    let net = net_buy_hold_return(entry_price, exit_price, costs)?;
    Some(initial_equity * (1.0 + net))
}

/// Cost drag: how much return the costs remove, `gross_return - net_return`.
///
/// For valid inputs this is always non-negative, and it is zero only when
/// the combined cost rate is zero. Returns `None` on invalid inputs.
pub fn cost_drag(entry_price: f64, exit_price: f64, costs: CostModel) -> Option<f64> {
    let gross = gross_buy_hold_return(entry_price, exit_price)?;
    let net = net_buy_hold_return(entry_price, exit_price, costs)?;
    Some(gross - net)
}

/// Whether two finite values agree within an absolute `epsilon`.
///
/// Returns `false` if any argument is non-finite or `epsilon` is negative.
pub fn approx_equal(a: f64, b: f64, epsilon: f64) -> bool {
    a.is_finite()
        && b.is_finite()
        && epsilon.is_finite()
        && epsilon >= 0.0
        && (a - b).abs() <= epsilon
}

/// Whether `observed_return` matches the buy-and-hold identity for the given
/// prices and costs, within an absolute `epsilon`.
///
/// This is the check a reported benchmark figure must pass: the observed
/// return has to equal the price ratio adjusted for both sides' costs,
/// `(exit / entry) * (1 - c) / (1 + c) - 1`. Any mismatch, invalid price,
/// invalid cost model, or non-finite observed value returns `false`.
pub fn buy_hold_identity_holds(
    entry_price: f64,
    exit_price: f64,
    costs: CostModel,
    observed_return: f64,
    epsilon: f64,
) -> bool {
    match net_buy_hold_return(entry_price, exit_price, costs) {
        Some(expected) => approx_equal(expected, observed_return, epsilon),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic linear congruential generator for property-style tests,
    /// so the sampled cases are identical on every run and platform.
    struct Lcg(u64);

    impl Lcg {
        fn next_unit(&mut self) -> f64 {
            let mut state = self.0;
            state = state.wrapping_mul(6_364_136_223_846_793_005);
            state = state.wrapping_add(1_442_695_040_888_963_407);
            self.0 = state;
            ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
        }

        fn price(&mut self) -> f64 {
            0.01 + self.next_unit() * 100_000.0
        }

        fn costs(&mut self) -> CostModel {
            CostModel::new(self.next_unit() * 50.0, self.next_unit() * 50.0)
        }
    }

    fn assert_close(actual: f64, expected: f64, epsilon: f64) {
        assert!(
            (actual - expected).abs() <= epsilon,
            "expected {expected}, got {actual} (epsilon {epsilon})"
        );
    }

    #[test]
    fn zero_costs_net_equals_price_ratio_minus_one() {
        let mut rng = Lcg(0x5eed_0001);
        for _ in 0..1_000 {
            let entry = rng.price();
            let exit = rng.price();
            let net = net_buy_hold_return(entry, exit, CostModel::zero()).unwrap();
            let gross = gross_buy_hold_return(entry, exit).unwrap();
            let ratio = price_ratio(entry, exit).unwrap();
            assert_close(net, ratio - 1.0, 1e-12 * (1.0 + ratio));
            assert_close(net, gross, 1e-12 * (1.0 + gross.abs()));
            assert_close(
                cost_drag(entry, exit, CostModel::zero()).unwrap(),
                0.0,
                1e-12,
            );
        }
    }

    #[test]
    fn net_return_equals_ratio_minus_both_sides_costs() {
        let mut rng = Lcg(0x5eed_0002);
        for _ in 0..1_000 {
            let entry = rng.price();
            let exit = rng.price();
            let costs = rng.costs();
            let rate = costs.rate().unwrap();
            // Independent recomputation via effective traded prices.
            let effective_entry = entry * (1.0 + rate);
            let effective_exit = exit * (1.0 - rate);
            let expected = effective_exit / effective_entry - 1.0;
            let net = net_buy_hold_return(entry, exit, costs).unwrap();
            assert_close(net, expected, 1e-12 * (1.0 + expected.abs()));
            assert!(buy_hold_identity_holds(entry, exit, costs, expected, 1e-12));
        }
    }

    #[test]
    fn equity_equals_initial_times_one_plus_net_return() {
        let mut rng = Lcg(0x5eed_0003);
        for _ in 0..1_000 {
            let entry = rng.price();
            let exit = rng.price();
            let costs = rng.costs();
            let initial = rng.next_unit() * 1_000_000.0;
            let net = net_buy_hold_return(entry, exit, costs).unwrap();
            let equity = net_buy_hold_equity(initial, entry, exit, costs).unwrap();
            assert_close(equity, initial * (1.0 + net), 1e-9 * (1.0 + initial));
        }
    }

    #[test]
    fn costs_never_help_and_higher_costs_never_help_more() {
        let mut rng = Lcg(0x5eed_0004);
        for _ in 0..1_000 {
            let entry = rng.price();
            let exit = rng.price();
            let gross = gross_buy_hold_return(entry, exit).unwrap();
            let cheap = CostModel::new(rng.next_unit() * 10.0, rng.next_unit() * 10.0);
            let dear = CostModel::new(cheap.fee_bps + 5.0, cheap.slippage_bps + 5.0);
            let net_cheap = net_buy_hold_return(entry, exit, cheap).unwrap();
            let net_dear = net_buy_hold_return(entry, exit, dear).unwrap();
            assert!(net_cheap <= gross + 1e-15, "costs must not add return");
            assert!(net_dear < net_cheap, "higher costs must reduce return");
            assert!(cost_drag(entry, exit, dear).unwrap() > 0.0);
        }
    }

    #[test]
    fn sensitivity_levels_are_monotonic_in_cost() {
        // The Step 5 sensitivity grid: 0/5/10/15/20 bps per side in total.
        let entry = 60_000.0;
        let exit = 66_000.0;
        let mut previous = f64::INFINITY;
        for total_bps in [0.0, 5.0, 10.0, 15.0, 20.0] {
            let costs = CostModel::new(total_bps, 0.0);
            let net = net_buy_hold_return(entry, exit, costs).unwrap();
            assert!(net < previous, "net return must fall as costs rise");
            previous = net;
        }
        // The default 10 + 5 bps must match a single 15 bps charge.
        let split = net_buy_hold_return(entry, exit, CostModel::step5_default()).unwrap();
        let combined = net_buy_hold_return(entry, exit, CostModel::new(15.0, 0.0)).unwrap();
        assert_close(split, combined, 1e-15);
    }

    #[test]
    fn flat_price_loses_exactly_the_round_trip_cost() {
        let mut rng = Lcg(0x5eed_0005);
        for _ in 0..1_000 {
            let price = rng.price();
            let costs = rng.costs();
            let rate = costs.rate().unwrap();
            let net = net_buy_hold_return(price, price, costs).unwrap();
            assert_close(net, (1.0 - rate) / (1.0 + rate) - 1.0, 1e-15);
            assert!(net <= 0.0, "flat price with costs cannot gain");
        }
    }

    #[test]
    fn identity_check_rejects_perturbed_returns() {
        let entry = 50_000.0;
        let exit = 55_000.0;
        let costs = CostModel::step5_default();
        let net = net_buy_hold_return(entry, exit, costs).unwrap();
        assert!(buy_hold_identity_holds(entry, exit, costs, net, 1e-12));
        // Gross return (ignoring costs) must not pass as the net figure.
        let gross = gross_buy_hold_return(entry, exit).unwrap();
        assert!(!buy_hold_identity_holds(entry, exit, costs, gross, 1e-12));
        // One-sided cost accounting must not pass either.
        let one_sided = (exit / entry) * (1.0 - costs.rate().unwrap()) - 1.0;
        assert!(!buy_hold_identity_holds(
            entry, exit, costs, one_sided, 1e-12
        ));
        assert!(!buy_hold_identity_holds(
            entry,
            exit,
            costs,
            f64::NAN,
            1e-12
        ));
    }

    #[test]
    fn zero_cost_round_trip_reciprocates() {
        let mut rng = Lcg(0x5eed_0006);
        for _ in 0..1_000 {
            let entry = rng.price();
            let exit = rng.price();
            let forward = net_buy_hold_return(entry, exit, CostModel::zero()).unwrap();
            let backward = net_buy_hold_return(exit, entry, CostModel::zero()).unwrap();
            assert_close((1.0 + forward) * (1.0 + backward), 1.0, 1e-12);
        }
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let costs = CostModel::step5_default();
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(price_ratio(bad, 100.0).is_none());
            assert!(price_ratio(100.0, bad).is_none());
            assert!(net_buy_hold_return(bad, 100.0, costs).is_none());
            assert!(!buy_hold_identity_holds(bad, 100.0, costs, 0.0, 1e-12));
        }
        for bad_costs in [
            CostModel::new(-1.0, 0.0),
            CostModel::new(0.0, -0.5),
            CostModel::new(f64::NAN, 0.0),
            CostModel::new(0.0, f64::INFINITY),
            CostModel::new(6_000.0, 4_000.0),
            CostModel::new(10_000.0, 0.0),
        ] {
            assert!(!bad_costs.is_valid());
            assert!(net_buy_hold_return(100.0, 110.0, bad_costs).is_none());
        }
        assert!(net_buy_hold_equity(-1.0, 100.0, 110.0, costs).is_none());
        assert!(net_buy_hold_equity(f64::NAN, 100.0, 110.0, costs).is_none());
        assert!(!approx_equal(1.0, 1.0, -1.0));
    }

    #[test]
    fn known_values_match_hand_computation() {
        // Entry 100, exit 110, 15 bps per side: ratio 1.1, rate 0.0015.
        let costs = CostModel::step5_default();
        assert_close(costs.total_bps(), 15.0, 1e-15);
        assert_close(costs.rate().unwrap(), 0.0015, 1e-15);
        let net = net_buy_hold_return(100.0, 110.0, costs).unwrap();
        assert_close(net, 1.1 * 0.9985 / 1.0015 - 1.0, 1e-15);
        let equity = net_buy_hold_equity(10_000.0, 100.0, 110.0, costs).unwrap();
        assert_close(equity, 10_000.0 * 1.1 * 0.9985 / 1.0015, 1e-9);
        assert_close(cost_drag(100.0, 110.0, costs).unwrap(), 0.1 - net, 1e-15);
    }
}
