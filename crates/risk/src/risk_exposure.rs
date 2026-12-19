//! Total exposure across open positions.
//!
//! This module aggregates position notionals into gross, net, long, and
//! short exposure, breaks exposure down by symbol, and checks the result
//! against caller-supplied limits. It is market-agnostic: a position is
//! only a symbol, a side, a quantity, and a mark price, so the same code
//! serves spot, futures, or any other venue. It performs no I/O, holds no
//! credentials, and makes no claim about future prices or profitability.
//!
//! Quantities are magnitudes; direction comes from [`Side`]. Positions
//! whose quantity or price is negative or non-finite (possible only when
//! constructed by writing the public fields directly) are skipped by the
//! aggregation functions rather than poisoning the totals with `NaN`.

/// Direction of a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Side {
    /// Profits when the price rises; contributes positive signed notional.
    #[default]
    Long,
    /// Profits when the price falls; contributes negative signed notional.
    Short,
}

impl Side {
    /// Sign applied to a notional magnitude: `1.0` long, `-1.0` short.
    #[must_use]
    pub fn sign(self) -> f64 {
        match self {
            Side::Long => 1.0,
            Side::Short => -1.0,
        }
    }

    /// Whether this side is long.
    #[must_use]
    pub fn is_long(self) -> bool {
        matches!(self, Side::Long)
    }

    /// Whether this side is short.
    #[must_use]
    pub fn is_short(self) -> bool {
        matches!(self, Side::Short)
    }

    /// The opposite side.
    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Side::Long => Side::Short,
            Side::Short => Side::Long,
        }
    }
}

/// One open position, reduced to what exposure math needs.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionExposure {
    /// Instrument identifier, for example `"BTCUSDT"`.
    pub symbol: String,
    /// Long or short.
    pub side: Side,
    /// Position size as a non-negative magnitude in base units.
    pub quantity: f64,
    /// Current mark price in quote currency per base unit.
    pub mark_price: f64,
}

impl PositionExposure {
    /// Creates a position, returning `None` for an empty symbol, a
    /// negative or non-finite quantity, or a non-positive or non-finite
    /// mark price. A zero quantity is accepted and contributes nothing.
    #[must_use]
    pub fn new(
        symbol: impl Into<String>,
        side: Side,
        quantity: f64,
        mark_price: f64,
    ) -> Option<Self> {
        let symbol = symbol.into();
        let trimmed = symbol.trim();
        if trimmed.is_empty()
            || !quantity.is_finite()
            || quantity < 0.0
            || !mark_price.is_finite()
            || mark_price <= 0.0
        {
            return None;
        }
        Some(Self {
            symbol: trimmed.to_owned(),
            side,
            quantity,
            mark_price,
        })
    }

    /// Whether the fields hold values the aggregators can use.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.symbol.trim().is_empty()
            && self.quantity.is_finite()
            && self.quantity >= 0.0
            && self.mark_price.is_finite()
            && self.mark_price > 0.0
    }

    /// Unsigned notional value, `quantity * mark_price`, saturated at
    /// [`f64::MAX`] instead of overflowing to infinity. Zero if invalid.
    #[must_use]
    pub fn notional(&self) -> f64 {
        if !self.is_valid() {
            return 0.0;
        }
        let value = self.quantity * self.mark_price;
        if value.is_finite() {
            value
        } else {
            f64::MAX
        }
    }

    /// Notional with the side's sign applied.
    #[must_use]
    pub fn signed_notional(&self) -> f64 {
        self.side.sign() * self.notional()
    }
}

/// Adds two finite values, saturating instead of producing infinity.
fn add_saturating(acc: f64, value: f64) -> f64 {
    let sum = acc + value;
    if sum.is_finite() {
        sum
    } else if sum > 0.0 {
        f64::MAX
    } else if sum < 0.0 {
        f64::MIN
    } else {
        acc
    }
}

/// Aggregated exposure over a set of positions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExposureSummary {
    /// Number of valid positions included.
    pub position_count: usize,
    /// Number of valid long positions included.
    pub long_count: usize,
    /// Number of valid short positions included.
    pub short_count: usize,
    /// Sum of unsigned notionals: total capital at work.
    pub gross_notional: f64,
    /// Signed sum: long notionals minus short notionals.
    pub net_notional: f64,
    /// Sum of long notionals.
    pub long_notional: f64,
    /// Sum of short notionals, as a positive magnitude.
    pub short_notional: f64,
    /// Largest single position notional, or zero when flat.
    pub largest_position_notional: f64,
    /// Symbol of the largest single position, if any.
    pub largest_symbol: Option<String>,
}

impl ExposureSummary {
    /// Whether there is no exposure at all.
    #[must_use]
    pub fn is_flat(&self) -> bool {
        self.gross_notional <= 0.0
    }

    /// Absolute net exposure, ignoring direction.
    #[must_use]
    pub fn abs_net_notional(&self) -> f64 {
        self.net_notional.abs()
    }

    /// Net as a fraction of gross in `-1.0..=1.0`; zero when flat.
    /// Near `1.0` means one-directional, near `0.0` means hedged.
    #[must_use]
    pub fn net_to_gross_ratio(&self) -> f64 {
        if self.gross_notional <= 0.0 {
            0.0
        } else {
            (self.net_notional / self.gross_notional).clamp(-1.0, 1.0)
        }
    }

    /// Fraction of gross exposure offset by opposite-side positions,
    /// in `0.0..=1.0`; zero when flat or fully one-directional.
    #[must_use]
    pub fn hedge_ratio(&self) -> f64 {
        if self.gross_notional <= 0.0 {
            0.0
        } else {
            (1.0 - self.abs_net_notional() / self.gross_notional).clamp(0.0, 1.0)
        }
    }

    /// Long share of gross exposure in `0.0..=1.0`; zero when flat.
    #[must_use]
    pub fn long_share(&self) -> f64 {
        if self.gross_notional <= 0.0 {
            0.0
        } else {
            (self.long_notional / self.gross_notional).clamp(0.0, 1.0)
        }
    }

    /// Short share of gross exposure in `0.0..=1.0`; zero when flat.
    #[must_use]
    pub fn short_share(&self) -> f64 {
        if self.gross_notional <= 0.0 {
            0.0
        } else {
            (self.short_notional / self.gross_notional).clamp(0.0, 1.0)
        }
    }

    /// Largest single position as a fraction of gross exposure, in
    /// `0.0..=1.0`; zero when flat. A concentration measure.
    #[must_use]
    pub fn largest_concentration(&self) -> f64 {
        if self.gross_notional <= 0.0 {
            0.0
        } else {
            (self.largest_position_notional / self.gross_notional).clamp(0.0, 1.0)
        }
    }

    /// Gross exposure divided by account equity (effective leverage).
    /// `None` when equity is not positive and finite.
    #[must_use]
    pub fn gross_to_equity(&self, equity: f64) -> Option<f64> {
        ratio_to_equity(self.gross_notional, equity)
    }

    /// Signed net exposure divided by account equity. `None` when
    /// equity is not positive and finite.
    #[must_use]
    pub fn net_to_equity(&self, equity: f64) -> Option<f64> {
        ratio_to_equity(self.net_notional, equity)
    }
}

/// Divides a notional by equity, rejecting unusable equity values.
fn ratio_to_equity(notional: f64, equity: f64) -> Option<f64> {
    if !equity.is_finite() || equity <= 0.0 || !notional.is_finite() {
        return None;
    }
    let ratio = notional / equity;
    if ratio.is_finite() {
        Some(ratio)
    } else if ratio > 0.0 {
        Some(f64::MAX)
    } else {
        Some(f64::MIN)
    }
}

/// Aggregates positions into an [`ExposureSummary`]. Invalid positions
/// are skipped; an empty slice yields the flat default summary.
#[must_use]
pub fn summarize(positions: &[PositionExposure]) -> ExposureSummary {
    let mut summary = ExposureSummary::default();
    for position in positions {
        if !position.is_valid() {
            continue;
        }
        let notional = position.notional();
        summary.position_count = summary.position_count.saturating_add(1);
        summary.gross_notional = add_saturating(summary.gross_notional, notional);
        summary.net_notional = add_saturating(summary.net_notional, position.signed_notional());
        match position.side {
            Side::Long => {
                summary.long_count = summary.long_count.saturating_add(1);
                summary.long_notional = add_saturating(summary.long_notional, notional);
            }
            Side::Short => {
                summary.short_count = summary.short_count.saturating_add(1);
                summary.short_notional = add_saturating(summary.short_notional, notional);
            }
        }
        if notional > summary.largest_position_notional {
            summary.largest_position_notional = notional;
            summary.largest_symbol = Some(position.symbol.clone());
        }
    }
    summary
}

/// Total unsigned notional across positions.
#[must_use]
pub fn gross_notional(positions: &[PositionExposure]) -> f64 {
    summarize(positions).gross_notional
}

/// Signed total notional across positions (long minus short).
#[must_use]
pub fn net_notional(positions: &[PositionExposure]) -> f64 {
    summarize(positions).net_notional
}

/// Exposure grouped under one symbol.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SymbolExposure {
    /// Instrument identifier.
    pub symbol: String,
    /// Number of valid positions in this symbol.
    pub position_count: usize,
    /// Sum of unsigned notionals in this symbol.
    pub gross_notional: f64,
    /// Signed sum within this symbol.
    pub net_notional: f64,
    /// Sum of long notionals in this symbol.
    pub long_notional: f64,
    /// Sum of short notionals in this symbol, as a positive magnitude.
    pub short_notional: f64,
}

impl SymbolExposure {
    /// This symbol's gross exposure as a fraction of a total gross.
    /// Zero when the total is not positive.
    #[must_use]
    pub fn share_of_gross(&self, total_gross: f64) -> f64 {
        if !total_gross.is_finite() || total_gross <= 0.0 {
            0.0
        } else {
            (self.gross_notional / total_gross).clamp(0.0, 1.0)
        }
    }
}

/// Groups exposure by symbol, sorted by gross notional descending with
/// symbol name ascending as the tie-break. Invalid positions are skipped.
#[must_use]
pub fn exposure_by_symbol(positions: &[PositionExposure]) -> Vec<SymbolExposure> {
    let mut groups: Vec<SymbolExposure> = Vec::new();
    for position in positions {
        if !position.is_valid() {
            continue;
        }
        let notional = position.notional();
        let index = groups.iter().position(|g| g.symbol == position.symbol);
        let group = match index {
            Some(i) => &mut groups[i],
            None => {
                groups.push(SymbolExposure {
                    symbol: position.symbol.clone(),
                    ..SymbolExposure::default()
                });
                match groups.last_mut() {
                    Some(group) => group,
                    None => continue,
                }
            }
        };
        group.position_count = group.position_count.saturating_add(1);
        group.gross_notional = add_saturating(group.gross_notional, notional);
        group.net_notional = add_saturating(group.net_notional, position.signed_notional());
        match position.side {
            Side::Long => {
                group.long_notional = add_saturating(group.long_notional, notional);
            }
            Side::Short => {
                group.short_notional = add_saturating(group.short_notional, notional);
            }
        }
    }
    groups.sort_by(|a, b| {
        b.gross_notional
            .partial_cmp(&a.gross_notional)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    groups
}

/// Optional caps checked by [`check_limits`]. A `None` field disables
/// that check.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ExposureLimits {
    /// Maximum gross notional across all positions.
    pub max_gross_notional: Option<f64>,
    /// Maximum absolute net notional across all positions.
    pub max_abs_net_notional: Option<f64>,
    /// Maximum gross notional in any single symbol.
    pub max_single_symbol_notional: Option<f64>,
    /// Maximum share of gross exposure held by one symbol, `0.0..=1.0`.
    pub max_single_symbol_concentration: Option<f64>,
    /// Maximum gross notional as a multiple of account equity.
    pub max_gross_to_equity: Option<f64>,
}

impl ExposureLimits {
    /// Limits with every check disabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the gross cap, or returns `None` if it is negative or
    /// non-finite.
    #[must_use]
    pub fn try_with_max_gross_notional(mut self, limit: f64) -> Option<Self> {
        if !limit.is_finite() || limit < 0.0 {
            return None;
        }
        self.max_gross_notional = Some(limit);
        Some(self)
    }

    /// Sets the absolute-net cap, or returns `None` if it is negative
    /// or non-finite.
    #[must_use]
    pub fn try_with_max_abs_net_notional(mut self, limit: f64) -> Option<Self> {
        if !limit.is_finite() || limit < 0.0 {
            return None;
        }
        self.max_abs_net_notional = Some(limit);
        Some(self)
    }

    /// Sets the per-symbol gross cap, or returns `None` if it is
    /// negative or non-finite.
    #[must_use]
    pub fn try_with_max_single_symbol_notional(mut self, limit: f64) -> Option<Self> {
        if !limit.is_finite() || limit < 0.0 {
            return None;
        }
        self.max_single_symbol_notional = Some(limit);
        Some(self)
    }

    /// Sets the per-symbol concentration cap, or returns `None` unless
    /// it lies in `0.0..=1.0`.
    #[must_use]
    pub fn try_with_max_single_symbol_concentration(mut self, limit: f64) -> Option<Self> {
        if !limit.is_finite() || !(0.0..=1.0).contains(&limit) {
            return None;
        }
        self.max_single_symbol_concentration = Some(limit);
        Some(self)
    }

    /// Sets the gross-to-equity cap, or returns `None` if it is
    /// negative or non-finite.
    #[must_use]
    pub fn try_with_max_gross_to_equity(mut self, limit: f64) -> Option<Self> {
        if !limit.is_finite() || limit < 0.0 {
            return None;
        }
        self.max_gross_to_equity = Some(limit);
        Some(self)
    }
}

/// One violated exposure limit, with the limit and the observed value.
#[derive(Debug, Clone, PartialEq)]
pub enum ExposureBreach {
    /// Gross notional exceeded its cap.
    GrossExceeded {
        /// Configured cap.
        limit: f64,
        /// Observed gross notional.
        actual: f64,
    },
    /// Absolute net notional exceeded its cap.
    NetExceeded {
        /// Configured cap.
        limit: f64,
        /// Observed absolute net notional.
        actual: f64,
    },
    /// One symbol's gross notional exceeded its cap.
    SingleSymbolExceeded {
        /// Offending symbol.
        symbol: String,
        /// Configured cap.
        limit: f64,
        /// Observed gross notional for the symbol.
        actual: f64,
    },
    /// One symbol's share of gross exposure exceeded its cap.
    ConcentrationExceeded {
        /// Offending symbol.
        symbol: String,
        /// Configured cap as a fraction of gross.
        limit_ratio: f64,
        /// Observed share of gross.
        actual_ratio: f64,
    },
    /// Gross notional as a multiple of equity exceeded its cap.
    GrossToEquityExceeded {
        /// Configured cap as a multiple of equity.
        limit: f64,
        /// Observed gross-to-equity multiple.
        actual: f64,
    },
}

/// Checks positions against limits and returns every breach found, in a
/// stable order: gross, net, per-symbol, concentration, equity multiple.
/// `equity` is only consulted for the gross-to-equity check; pass `None`
/// (or a non-positive value) to skip it. Invalid limit values set
/// directly through the public fields are ignored.
#[must_use]
pub fn check_limits(
    positions: &[PositionExposure],
    limits: &ExposureLimits,
    equity: Option<f64>,
) -> Vec<ExposureBreach> {
    let summary = summarize(positions);
    let mut breaches = Vec::new();

    if let Some(limit) = valid_cap(limits.max_gross_notional) {
        if summary.gross_notional > limit {
            breaches.push(ExposureBreach::GrossExceeded {
                limit,
                actual: summary.gross_notional,
            });
        }
    }
    if let Some(limit) = valid_cap(limits.max_abs_net_notional) {
        let actual = summary.abs_net_notional();
        if actual > limit {
            breaches.push(ExposureBreach::NetExceeded { limit, actual });
        }
    }

    let by_symbol = exposure_by_symbol(positions);
    if let Some(limit) = valid_cap(limits.max_single_symbol_notional) {
        for group in &by_symbol {
            if group.gross_notional > limit {
                breaches.push(ExposureBreach::SingleSymbolExceeded {
                    symbol: group.symbol.clone(),
                    limit,
                    actual: group.gross_notional,
                });
            }
        }
    }
    if let Some(limit_ratio) = valid_ratio_cap(limits.max_single_symbol_concentration) {
        for group in &by_symbol {
            let actual_ratio = group.share_of_gross(summary.gross_notional);
            if summary.gross_notional > 0.0 && actual_ratio > limit_ratio {
                breaches.push(ExposureBreach::ConcentrationExceeded {
                    symbol: group.symbol.clone(),
                    limit_ratio,
                    actual_ratio,
                });
            }
        }
    }
    if let Some(limit) = valid_cap(limits.max_gross_to_equity) {
        if let Some(actual) = equity.and_then(|e| summary.gross_to_equity(e)) {
            if actual > limit {
                breaches.push(ExposureBreach::GrossToEquityExceeded { limit, actual });
            }
        }
    }
    breaches
}

/// Returns a cap only when it is finite and non-negative.
fn valid_cap(cap: Option<f64>) -> Option<f64> {
    cap.filter(|value| value.is_finite() && *value >= 0.0)
}

/// Returns a concentration cap only when it lies in `0.0..=1.0`.
fn valid_ratio_cap(cap: Option<f64>) -> Option<f64> {
    cap.filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

/// Whether positions satisfy every configured limit.
#[must_use]
pub fn is_within_limits(
    positions: &[PositionExposure],
    limits: &ExposureLimits,
    equity: Option<f64>,
) -> bool {
    check_limits(positions, limits, equity).is_empty()
}

/// Breaches that would result from adding `candidate` to `positions`,
/// without modifying the original slice.
#[must_use]
pub fn breaches_if_added(
    positions: &[PositionExposure],
    candidate: &PositionExposure,
    limits: &ExposureLimits,
    equity: Option<f64>,
) -> Vec<ExposureBreach> {
    let mut combined: Vec<PositionExposure> = positions.to_vec();
    combined.push(candidate.clone());
    check_limits(&combined, limits, equity)
}

/// Remaining gross headroom under the gross cap, floored at zero.
/// `None` when no valid gross cap is configured.
#[must_use]
pub fn gross_headroom(summary: &ExposureSummary, limits: &ExposureLimits) -> Option<f64> {
    valid_cap(limits.max_gross_notional).map(|limit| (limit - summary.gross_notional).max(0.0))
}

/// Factor in `0.0..=1.0` by which every position would need to shrink
/// for gross exposure to meet `max_gross`. `1.0` when already within
/// the cap or flat; `None` for a negative or non-finite cap.
#[must_use]
pub fn scale_factor_to_gross_limit(summary: &ExposureSummary, max_gross: f64) -> Option<f64> {
    if !max_gross.is_finite() || max_gross < 0.0 {
        return None;
    }
    if summary.gross_notional <= 0.0 || summary.gross_notional <= max_gross {
        return Some(1.0);
    }
    Some((max_gross / summary.gross_notional).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(symbol: &str, side: Side, quantity: f64, price: f64) -> PositionExposure {
        match PositionExposure::new(symbol, side, quantity, price) {
            Some(p) => p,
            None => panic!("test position should be valid"),
        }
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn empty_and_invalid_inputs_are_flat() {
        let summary = summarize(&[]);
        assert!(summary.is_flat());
        assert_eq!(summary.position_count, 0);
        close(summary.gross_notional, 0.0);
        close(summary.net_to_gross_ratio(), 0.0);
        assert!(exposure_by_symbol(&[]).is_empty());
        assert!(PositionExposure::new(" ", Side::Long, 1.0, 10.0).is_none());
        assert!(PositionExposure::new("BTCUSDT", Side::Long, -1.0, 10.0).is_none());
        assert!(PositionExposure::new("BTCUSDT", Side::Long, 1.0, f64::NAN).is_none());
        assert!(PositionExposure::new("BTCUSDT", Side::Long, 1.0, 0.0).is_none());

        let invalid = PositionExposure {
            symbol: "BTCUSDT".to_owned(),
            side: Side::Long,
            quantity: f64::INFINITY,
            mark_price: 10.0,
        };
        assert_eq!(summarize(&[invalid]).position_count, 0);
    }

    #[test]
    fn aggregates_gross_net_and_shares() {
        let positions = vec![
            position("BTCUSDT", Side::Long, 2.0, 100.0),
            position("ETHUSDT", Side::Short, 10.0, 5.0),
            position("BTCUSDT", Side::Short, 1.0, 100.0),
        ];
        let summary = summarize(&positions);
        assert_eq!(summary.position_count, 3);
        assert_eq!(summary.long_count, 1);
        assert_eq!(summary.short_count, 2);
        close(summary.gross_notional, 350.0);
        close(summary.net_notional, 50.0);
        close(summary.long_notional, 200.0);
        close(summary.short_notional, 150.0);
        close(summary.long_share(), 200.0 / 350.0);
        close(summary.hedge_ratio(), 1.0 - 50.0 / 350.0);
        close(summary.largest_position_notional, 200.0);
        assert_eq!(summary.largest_symbol.as_deref(), Some("BTCUSDT"));
        close(gross_notional(&positions), 350.0);
        close(net_notional(&positions), 50.0);
        close(summary.gross_to_equity(175.0).unwrap_or(0.0), 2.0);
        assert!(summary.gross_to_equity(0.0).is_none());
    }

    #[test]
    fn groups_by_symbol_sorted_by_gross() {
        let positions = vec![
            position("ETHUSDT", Side::Long, 10.0, 5.0),
            position("BTCUSDT", Side::Long, 2.0, 100.0),
            position("BTCUSDT", Side::Short, 1.0, 100.0),
        ];
        let groups = exposure_by_symbol(&positions);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].symbol, "BTCUSDT");
        assert_eq!(groups[0].position_count, 2);
        close(groups[0].gross_notional, 300.0);
        close(groups[0].net_notional, 100.0);
        close(groups[0].share_of_gross(350.0), 300.0 / 350.0);
        assert_eq!(groups[1].symbol, "ETHUSDT");
        close(groups[1].gross_notional, 50.0);
    }

    #[test]
    fn limit_checks_report_each_breach_kind() {
        let positions = vec![
            position("BTCUSDT", Side::Long, 2.0, 100.0),
            position("ETHUSDT", Side::Long, 10.0, 5.0),
        ];
        let limits = ExposureLimits::new()
            .try_with_max_gross_notional(200.0)
            .and_then(|l| l.try_with_max_abs_net_notional(200.0))
            .and_then(|l| l.try_with_max_single_symbol_notional(150.0))
            .and_then(|l| l.try_with_max_single_symbol_concentration(0.7))
            .and_then(|l| l.try_with_max_gross_to_equity(2.0));
        let limits = match limits {
            Some(limits) => limits,
            None => panic!("test limits should be valid"),
        };
        let breaches = check_limits(&positions, &limits, Some(100.0));
        assert_eq!(breaches.len(), 5);
        assert!(matches!(breaches[0], ExposureBreach::GrossExceeded { .. }));
        assert!(matches!(breaches[1], ExposureBreach::NetExceeded { .. }));
        assert!(matches!(
            breaches[2],
            ExposureBreach::SingleSymbolExceeded { .. }
        ));
        assert!(matches!(
            breaches[3],
            ExposureBreach::ConcentrationExceeded { .. }
        ));
        assert!(matches!(
            breaches[4],
            ExposureBreach::GrossToEquityExceeded { .. }
        ));
        assert!(!is_within_limits(&positions, &limits, Some(100.0)));
        assert!(is_within_limits(&[], &limits, Some(100.0)));
        assert!(ExposureLimits::new()
            .try_with_max_gross_notional(-1.0)
            .is_none());
        assert!(ExposureLimits::new()
            .try_with_max_single_symbol_concentration(1.5)
            .is_none());
    }

    #[test]
    fn candidate_headroom_and_scaling() {
        let positions = vec![position("BTCUSDT", Side::Long, 1.0, 100.0)];
        let candidate = position("ETHUSDT", Side::Long, 10.0, 20.0);
        let limits = match ExposureLimits::new().try_with_max_gross_notional(250.0) {
            Some(limits) => limits,
            None => panic!("test limit should be valid"),
        };
        assert!(is_within_limits(&positions, &limits, None));
        assert_eq!(
            breaches_if_added(&positions, &candidate, &limits, None).len(),
            1
        );
        let summary = summarize(&positions);
        close(gross_headroom(&summary, &limits).unwrap_or(-1.0), 150.0);
        assert!(gross_headroom(&summary, &ExposureLimits::new()).is_none());
        close(
            scale_factor_to_gross_limit(&summary, 50.0).unwrap_or(0.0),
            0.5,
        );
        close(
            scale_factor_to_gross_limit(&summary, 200.0).unwrap_or(0.0),
            1.0,
        );
        assert!(scale_factor_to_gross_limit(&summary, -1.0).is_none());
    }

    #[test]
    fn side_helpers_and_saturation() {
        close(Side::Long.sign(), 1.0);
        close(Side::Short.sign(), -1.0);
        assert!(Side::Long.is_long());
        assert!(Side::Short.is_short());
        assert_eq!(Side::Long.opposite(), Side::Short);
        let huge = position("BTCUSDT", Side::Long, f64::MAX, 2.0);
        close(huge.notional(), f64::MAX);
        let summary = summarize(&[huge.clone(), huge]);
        close(summary.gross_notional, f64::MAX);
    }
}
