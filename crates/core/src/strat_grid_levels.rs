//! Grid trading level generation.
//!
//! A grid strategy places orders at a ladder of prices between a lower and
//! an upper bound. This module builds that ladder in two classic shapes:
//!
//! * **Arithmetic** — equal absolute spacing between neighbouring levels.
//! * **Geometric** — equal percentage spacing (a constant ratio) between
//!   neighbouring levels, so spacing widens as price rises.
//!
//! It also provides the small queries a grid engine needs around a ladder:
//! the nearest level to a price, the bracket a price sits in, the levels a
//! price move crossed, spacing statistics, and an equal-quote allocation
//! across levels.
//!
//! The module is market-agnostic and pure: no I/O, no network, no account
//! or venue concepts. Prices are plain `f64` values in whatever quote unit
//! the caller uses. Nothing here places orders or makes any claim about
//! strategy performance; it only computes levels deterministically.

use std::error::Error;
use std::fmt;

/// Maximum number of levels a single grid may contain.
///
/// Guards against accidental huge allocations from a bad configuration.
pub const MAX_LEVELS: usize = 10_000;

/// Minimum number of levels a grid must contain (a lower and an upper bound).
pub const MIN_LEVELS: usize = 2;

/// How the spacing between neighbouring grid levels is determined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridKind {
    /// Equal absolute price difference between neighbouring levels.
    Arithmetic,
    /// Equal ratio (percentage step) between neighbouring levels.
    Geometric,
}

impl GridKind {
    /// Short lowercase name, suitable for config files and logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            GridKind::Arithmetic => "arithmetic",
            GridKind::Geometric => "geometric",
        }
    }

    /// Parse a kind from its [`GridKind::as_str`] name (case-insensitive).
    pub fn from_name(name: &str) -> Option<GridKind> {
        if name.eq_ignore_ascii_case("arithmetic") {
            Some(GridKind::Arithmetic)
        } else if name.eq_ignore_ascii_case("geometric") {
            Some(GridKind::Geometric)
        } else {
            None
        }
    }
}

impl fmt::Display for GridKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a grid could not be built or a grid query could not be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridError {
    /// A price, bound, or amount was NaN or infinite.
    NonFiniteValue,
    /// A price or bound was zero or negative; grid prices must be positive.
    NonPositivePrice,
    /// The lower bound was not strictly below the upper bound.
    LowerNotBelowUpper,
    /// Fewer than [`MIN_LEVELS`] levels were requested.
    TooFewLevels,
    /// More than [`MAX_LEVELS`] levels were requested or produced.
    TooManyLevels,
    /// A spacing, half-width, or percentage step was not positive.
    InvalidSpacing,
    /// A total amount to allocate was not positive.
    InvalidAmount,
    /// A level list was empty, unsorted, or contained duplicates.
    InvalidLevels,
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            GridError::NonFiniteValue => "value must be finite",
            GridError::NonPositivePrice => "price must be positive",
            GridError::LowerNotBelowUpper => "lower bound must be below upper bound",
            GridError::TooFewLevels => "grid needs at least two levels",
            GridError::TooManyLevels => "grid exceeds the maximum level count",
            GridError::InvalidSpacing => "spacing must be positive",
            GridError::InvalidAmount => "amount must be positive",
            GridError::InvalidLevels => "levels must be non-empty and strictly increasing",
        };
        f.write_str(message)
    }
}

impl Error for GridError {}

/// Configuration for a bounded grid ladder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridConfig {
    /// Lowest level price (inclusive).
    pub lower: f64,
    /// Highest level price (inclusive).
    pub upper: f64,
    /// Total number of levels, including both bounds.
    pub level_count: usize,
    /// Spacing shape of the ladder.
    pub kind: GridKind,
}

impl GridConfig {
    /// Create a configuration. Call [`GridConfig::validate`] (or build a
    /// [`Grid`], which validates) before relying on it.
    pub fn new(lower: f64, upper: f64, level_count: usize, kind: GridKind) -> GridConfig {
        GridConfig {
            lower,
            upper,
            level_count,
            kind,
        }
    }

    /// Check every field, returning the first problem found.
    pub fn validate(&self) -> Result<(), GridError> {
        if !self.lower.is_finite() || !self.upper.is_finite() {
            return Err(GridError::NonFiniteValue);
        }
        if self.lower <= 0.0 || self.upper <= 0.0 {
            return Err(GridError::NonPositivePrice);
        }
        if self.lower >= self.upper {
            return Err(GridError::LowerNotBelowUpper);
        }
        if self.level_count < MIN_LEVELS {
            return Err(GridError::TooFewLevels);
        }
        if self.level_count > MAX_LEVELS {
            return Err(GridError::TooManyLevels);
        }
        Ok(())
    }

    /// Number of gaps between levels (`level_count - 1`).
    ///
    /// Returns `None` when `level_count` is zero.
    pub fn gap_count(&self) -> Option<usize> {
        self.level_count.checked_sub(1)
    }

    /// Absolute spacing of an arithmetic grid with this configuration.
    ///
    /// For a geometric grid this is only the average gap; use
    /// [`GridConfig::geometric_ratio`] for the true step.
    pub fn arithmetic_spacing(&self) -> Result<f64, GridError> {
        self.validate()?;
        let gaps = self.gap_count().ok_or(GridError::TooFewLevels)?;
        Ok((self.upper - self.lower) / gaps as f64)
    }

    /// Constant ratio between neighbouring levels of a geometric grid.
    ///
    /// For an arithmetic grid this is only the equivalent overall ratio.
    pub fn geometric_ratio(&self) -> Result<f64, GridError> {
        self.validate()?;
        let gaps = self.gap_count().ok_or(GridError::TooFewLevels)?;
        Ok((self.upper / self.lower).powf(1.0 / gaps as f64))
    }

    /// Percentage step between neighbouring levels of a geometric grid,
    /// e.g. `1.5` for levels 1.5% apart.
    pub fn geometric_step_percent(&self) -> Result<f64, GridError> {
        Ok((self.geometric_ratio()? - 1.0) * 100.0)
    }
}

/// One rung of a grid ladder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLevel {
    /// Zero-based position in the ladder, ascending by price.
    pub index: usize,
    /// Price of this level.
    pub price: f64,
    /// Distance to the next higher level, or `None` for the top level.
    pub spacing_to_next: Option<f64>,
}

impl GridLevel {
    /// Create a level. `spacing_to_next` is normally filled in by the
    /// generators in this module.
    pub fn new(index: usize, price: f64, spacing_to_next: Option<f64>) -> GridLevel {
        GridLevel {
            index,
            price,
            spacing_to_next,
        }
    }
}

/// Summary of the gaps between neighbouring levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacingStats {
    /// Number of gaps measured (`levels - 1`).
    pub gap_count: usize,
    /// Smallest gap.
    pub min: f64,
    /// Largest gap.
    pub max: f64,
    /// Mean gap.
    pub mean: f64,
}

/// Equal-quote allocation assigned to one level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelAllocation {
    /// Index of the level this allocation belongs to.
    pub index: usize,
    /// Price of the level.
    pub price: f64,
    /// Quote-currency amount assigned to this level.
    pub quote_amount: f64,
    /// Base quantity that `quote_amount` buys at `price`
    /// (`quote_amount / price`), before any venue lot-size rounding.
    pub base_quantity: f64,
}

/// A validated grid ladder, ascending by price.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// The levels, strictly increasing by price.
    pub levels: Vec<GridLevel>,
    /// Spacing shape the ladder was built with, when known.
    pub kind: Option<GridKind>,
}

impl Grid {
    /// Build a grid from a configuration.
    pub fn from_config(config: &GridConfig) -> Result<Grid, GridError> {
        Ok(Grid {
            levels: generate_levels(config)?,
            kind: Some(config.kind),
        })
    }

    /// Build a grid from explicit prices.
    ///
    /// Prices must be finite, positive, and strictly increasing, with at
    /// least [`MIN_LEVELS`] entries and at most [`MAX_LEVELS`].
    pub fn from_prices(prices: &[f64]) -> Result<Grid, GridError> {
        validate_prices(prices)?;
        Ok(Grid {
            levels: levels_from_prices(prices),
            kind: None,
        })
    }

    /// Number of levels in the ladder.
    pub fn len(&self) -> usize {
        self.levels.len()
    }

    /// Whether the ladder has no levels. A grid built through this module
    /// is never empty; this exists for manually constructed values.
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// Lowest level price, if any.
    pub fn lower(&self) -> Option<f64> {
        self.levels.first().map(|level| level.price)
    }

    /// Highest level price, if any.
    pub fn upper(&self) -> Option<f64> {
        self.levels.last().map(|level| level.price)
    }

    /// All level prices in ascending order.
    pub fn prices(&self) -> Vec<f64> {
        self.levels.iter().map(|level| level.price).collect()
    }

    /// Whether `price` lies within the ladder bounds (inclusive).
    pub fn contains(&self, price: f64) -> bool {
        match (self.lower(), self.upper()) {
            (Some(lower), Some(upper)) => price >= lower && price <= upper,
            _ => false,
        }
    }

    /// The level closest to `price`, or `None` for an empty ladder or a
    /// non-finite price. Ties resolve to the lower level.
    pub fn nearest_level(&self, price: f64) -> Option<GridLevel> {
        nearest_level(&self.levels, price)
    }

    /// Indices `(below, above)` of the levels bracketing `price`.
    ///
    /// Returns `Some((i, i))` when `price` matches level `i` within a
    /// small relative epsilon, and `None` when `price` is outside the
    /// ladder or non-finite.
    pub fn bracket(&self, price: f64) -> Option<(usize, usize)> {
        bracket(&self.levels, price)
    }

    /// Levels crossed by a move from `previous` to `current`, in the order
    /// the move passes them. See [`crossed_levels`] for the exact rule.
    pub fn crossed_between(&self, previous: f64, current: f64) -> Vec<GridLevel> {
        crossed_levels(&self.levels, previous, current)
    }

    /// Gap statistics, or `None` when there are fewer than two levels.
    pub fn spacing_stats(&self) -> Option<SpacingStats> {
        spacing_stats(&self.levels)
    }

    /// Split `total_quote` equally across all levels.
    pub fn allocate_equal_quote(
        &self,
        total_quote: f64,
    ) -> Result<Vec<LevelAllocation>, GridError> {
        allocate_equal_quote(&self.levels, total_quote)
    }
}

/// Validate a price list as a grid ladder.
pub fn validate_prices(prices: &[f64]) -> Result<(), GridError> {
    if prices.len() < MIN_LEVELS {
        return Err(GridError::TooFewLevels);
    }
    if prices.len() > MAX_LEVELS {
        return Err(GridError::TooManyLevels);
    }
    for price in prices {
        if !price.is_finite() {
            return Err(GridError::NonFiniteValue);
        }
        if *price <= 0.0 {
            return Err(GridError::NonPositivePrice);
        }
    }
    for pair in prices.windows(2) {
        if pair[1] <= pair[0] {
            return Err(GridError::InvalidLevels);
        }
    }
    Ok(())
}

/// Wrap sorted prices into levels with indices and spacing filled in.
///
/// Assumes `prices` is already validated (see [`validate_prices`]); the
/// generators in this module guarantee that.
pub fn levels_from_prices(prices: &[f64]) -> Vec<GridLevel> {
    prices
        .iter()
        .enumerate()
        .map(|(index, price)| GridLevel {
            index,
            price: *price,
            spacing_to_next: prices.get(index + 1).map(|next| next - price),
        })
        .collect()
}

/// Generate the ladder described by `config`.
///
/// The first level is exactly `config.lower` and the last is exactly
/// `config.upper`; interior levels follow the configured spacing shape.
pub fn generate_levels(config: &GridConfig) -> Result<Vec<GridLevel>, GridError> {
    config.validate()?;
    let prices = match config.kind {
        GridKind::Arithmetic => arithmetic_prices(config.lower, config.upper, config.level_count)?,
        GridKind::Geometric => geometric_prices(config.lower, config.upper, config.level_count)?,
    };
    Ok(levels_from_prices(&prices))
}

/// Arithmetic ladder prices: equal absolute steps from `lower` to `upper`.
pub fn arithmetic_prices(
    lower: f64,
    upper: f64,
    level_count: usize,
) -> Result<Vec<f64>, GridError> {
    let config = GridConfig::new(lower, upper, level_count, GridKind::Arithmetic);
    config.validate()?;
    let spacing = config.arithmetic_spacing()?;
    let mut prices = Vec::with_capacity(level_count);
    for index in 0..level_count {
        if index + 1 == level_count {
            prices.push(upper);
        } else {
            prices.push(lower + spacing * index as f64);
        }
    }
    Ok(prices)
}

/// Geometric ladder prices: equal ratio steps from `lower` to `upper`.
pub fn geometric_prices(lower: f64, upper: f64, level_count: usize) -> Result<Vec<f64>, GridError> {
    let config = GridConfig::new(lower, upper, level_count, GridKind::Geometric);
    config.validate()?;
    let ratio = config.geometric_ratio()?;
    let mut prices = Vec::with_capacity(level_count);
    for index in 0..level_count {
        if index == 0 {
            prices.push(lower);
        } else if index + 1 == level_count {
            prices.push(upper);
        } else {
            prices.push(lower * ratio.powi(index as i32));
        }
    }
    Ok(prices)
}

/// Ladder centred on `center`, extending `levels_per_side` levels in each
/// direction, for `2 * levels_per_side + 1` levels in total.
///
/// For [`GridKind::Arithmetic`], `step` is the absolute price distance
/// between levels. For [`GridKind::Geometric`], `step` is the percentage
/// step between levels (e.g. `2.0` means each level is 2% from its
/// neighbour). The centre level is exactly `center`.
pub fn centered_levels(
    center: f64,
    step: f64,
    levels_per_side: usize,
    kind: GridKind,
) -> Result<Vec<GridLevel>, GridError> {
    if !center.is_finite() || !step.is_finite() {
        return Err(GridError::NonFiniteValue);
    }
    if center <= 0.0 {
        return Err(GridError::NonPositivePrice);
    }
    if step <= 0.0 {
        return Err(GridError::InvalidSpacing);
    }
    if levels_per_side == 0 {
        return Err(GridError::TooFewLevels);
    }
    let total = levels_per_side
        .checked_mul(2)
        .and_then(|doubled| doubled.checked_add(1))
        .ok_or(GridError::TooManyLevels)?;
    if total > MAX_LEVELS {
        return Err(GridError::TooManyLevels);
    }
    let mut prices = Vec::with_capacity(total);
    for offset in 0..total {
        let signed = offset as i64 - levels_per_side as i64;
        let price = match kind {
            GridKind::Arithmetic => center + step * signed as f64,
            GridKind::Geometric => {
                let ratio = 1.0 + step / 100.0;
                center * ratio.powi(signed as i32)
            }
        };
        prices.push(price);
    }
    validate_prices(&prices)?;
    Ok(levels_from_prices(&prices))
}

/// Ladder built by stepping up from `lower` by a fixed percentage until
/// `upper` is reached or passed.
///
/// The first level is exactly `lower`. The final level is the first step
/// that reaches or exceeds `upper`, clamped to exactly `upper` so the
/// ladder never extends past the requested bound. Fails with
/// [`GridError::TooManyLevels`] if the step is so small that more than
/// [`MAX_LEVELS`] levels would be needed.
pub fn percent_step_levels(
    lower: f64,
    upper: f64,
    step_percent: f64,
) -> Result<Vec<GridLevel>, GridError> {
    if !lower.is_finite() || !upper.is_finite() || !step_percent.is_finite() {
        return Err(GridError::NonFiniteValue);
    }
    if lower <= 0.0 || upper <= 0.0 {
        return Err(GridError::NonPositivePrice);
    }
    if lower >= upper {
        return Err(GridError::LowerNotBelowUpper);
    }
    if step_percent <= 0.0 {
        return Err(GridError::InvalidSpacing);
    }
    let ratio = 1.0 + step_percent / 100.0;
    let mut prices = vec![lower];
    let mut current = lower;
    while current < upper {
        if prices.len() >= MAX_LEVELS {
            return Err(GridError::TooManyLevels);
        }
        current *= ratio;
        if !current.is_finite() {
            return Err(GridError::NonFiniteValue);
        }
        if current >= upper {
            prices.push(upper);
            break;
        }
        prices.push(current);
    }
    validate_prices(&prices)?;
    Ok(levels_from_prices(&prices))
}

/// The level closest to `price`, or `None` for an empty list or a
/// non-finite price. Ties resolve to the lower level. Assumes `levels`
/// is ascending by price, as produced by this module.
pub fn nearest_level(levels: &[GridLevel], price: f64) -> Option<GridLevel> {
    if !price.is_finite() {
        return None;
    }
    let mut best: Option<GridLevel> = None;
    for level in levels {
        let replace = match best {
            None => true,
            Some(current) => (level.price - price).abs() < (current.price - price).abs(),
        };
        if replace {
            best = Some(*level);
        }
    }
    best
}

/// Indices `(below, above)` of the levels bracketing `price`.
///
/// Returns `Some((i, i))` when `price` matches level `i` within a small
/// relative epsilon, `Some((i, i + 1))` when it sits strictly between
/// levels `i` and `i + 1`, and `None` when it is outside the ladder or
/// non-finite. Assumes `levels` is ascending by price.
pub fn bracket(levels: &[GridLevel], price: f64) -> Option<(usize, usize)> {
    if !price.is_finite() || levels.is_empty() {
        return None;
    }
    let first = levels.first()?;
    let last = levels.last()?;
    if price < first.price || price > last.price {
        return None;
    }
    for level in levels {
        let epsilon = level.price.abs() * 1e-12 + 1e-12;
        if (level.price - price).abs() <= epsilon {
            return Some((level.index, level.index));
        }
    }
    let above = levels.partition_point(|level| level.price < price);
    if above == 0 || above >= levels.len() {
        return None;
    }
    Some((levels[above - 1].index, levels[above].index))
}

/// Levels crossed by a move from `previous` to `current`, in traversal
/// order.
///
/// Moving up, a level counts as crossed when it lies in
/// `(previous, current]`; moving down, when it lies in
/// `[current, previous)`. The starting price itself never counts, the
/// destination does, so consecutive moves never double-count a level.
/// Returns an empty vector for a zero move or non-finite inputs.
pub fn crossed_levels(levels: &[GridLevel], previous: f64, current: f64) -> Vec<GridLevel> {
    if !previous.is_finite() || !current.is_finite() || previous == current {
        return Vec::new();
    }
    if current > previous {
        levels
            .iter()
            .filter(|level| level.price > previous && level.price <= current)
            .copied()
            .collect()
    } else {
        levels
            .iter()
            .rev()
            .filter(|level| level.price < previous && level.price >= current)
            .copied()
            .collect()
    }
}

/// Gap statistics for a ladder, or `None` with fewer than two levels.
pub fn spacing_stats(levels: &[GridLevel]) -> Option<SpacingStats> {
    if levels.len() < 2 {
        return None;
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut total = 0.0;
    let mut gap_count = 0usize;
    for pair in levels.windows(2) {
        let gap = pair[1].price - pair[0].price;
        if gap < min {
            min = gap;
        }
        if gap > max {
            max = gap;
        }
        total += gap;
        gap_count += 1;
    }
    Some(SpacingStats {
        gap_count,
        min,
        max,
        mean: total / gap_count as f64,
    })
}

/// Split `total_quote` equally across `levels`.
///
/// Each level receives `total_quote / levels.len()` of quote currency;
/// the corresponding base quantity is that amount divided by the level
/// price. No lot-size or minimum-notional rounding is applied — that is
/// venue-specific and belongs to the caller.
pub fn allocate_equal_quote(
    levels: &[GridLevel],
    total_quote: f64,
) -> Result<Vec<LevelAllocation>, GridError> {
    if !total_quote.is_finite() {
        return Err(GridError::NonFiniteValue);
    }
    if total_quote <= 0.0 {
        return Err(GridError::InvalidAmount);
    }
    if levels.is_empty() {
        return Err(GridError::InvalidLevels);
    }
    if levels.len() > MAX_LEVELS {
        return Err(GridError::TooManyLevels);
    }
    for level in levels {
        if !level.price.is_finite() {
            return Err(GridError::NonFiniteValue);
        }
        if level.price <= 0.0 {
            return Err(GridError::NonPositivePrice);
        }
    }
    let per_level = total_quote / levels.len() as f64;
    Ok(levels
        .iter()
        .map(|level| LevelAllocation {
            index: level.index,
            price: level.price,
            quote_amount: per_level,
            base_quantity: per_level / level.price,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0)
    }

    #[test]
    fn arithmetic_grid_has_equal_spacing_and_exact_bounds() {
        let config = GridConfig::new(100.0, 200.0, 11, GridKind::Arithmetic);
        let grid = Grid::from_config(&config).expect("valid config");
        assert_eq!(grid.len(), 11);
        assert!(approx(grid.lower().expect("lower"), 100.0));
        assert!(approx(grid.upper().expect("upper"), 200.0));
        for pair in grid.levels.windows(2) {
            assert!(approx(pair[1].price - pair[0].price, 10.0));
        }
        let stats = grid.spacing_stats().expect("stats");
        assert_eq!(stats.gap_count, 10);
        assert!(approx(stats.min, 10.0));
        assert!(approx(stats.max, 10.0));
        assert!(approx(stats.mean, 10.0));
        assert!(grid.levels[10].spacing_to_next.is_none());
        assert!(approx(
            grid.levels[0].spacing_to_next.expect("spacing"),
            10.0
        ));
    }

    #[test]
    fn geometric_grid_has_constant_ratio() {
        let prices = geometric_prices(100.0, 121.0, 3).expect("valid");
        assert_eq!(prices.len(), 3);
        assert!(approx(prices[0], 100.0));
        assert!(approx(prices[1], 110.0));
        assert!(approx(prices[2], 121.0));

        let config = GridConfig::new(50.0, 200.0, 9, GridKind::Geometric);
        let ratio = config.geometric_ratio().expect("ratio");
        let levels = generate_levels(&config).expect("levels");
        for pair in levels.windows(2) {
            assert!(approx(pair[1].price / pair[0].price, ratio));
        }
        let step = config.geometric_step_percent().expect("step");
        assert!(approx(step, (ratio - 1.0) * 100.0));
    }

    #[test]
    fn invalid_configs_are_rejected_without_panicking() {
        assert_eq!(
            GridConfig::new(200.0, 100.0, 5, GridKind::Arithmetic).validate(),
            Err(GridError::LowerNotBelowUpper)
        );
        assert_eq!(
            GridConfig::new(0.0, 100.0, 5, GridKind::Arithmetic).validate(),
            Err(GridError::NonPositivePrice)
        );
        assert_eq!(
            GridConfig::new(f64::NAN, 100.0, 5, GridKind::Arithmetic).validate(),
            Err(GridError::NonFiniteValue)
        );
        assert_eq!(
            GridConfig::new(100.0, 200.0, 1, GridKind::Arithmetic).validate(),
            Err(GridError::TooFewLevels)
        );
        assert_eq!(
            GridConfig::new(100.0, 200.0, MAX_LEVELS + 1, GridKind::Arithmetic).validate(),
            Err(GridError::TooManyLevels)
        );
        assert!(Grid::from_prices(&[]).is_err());
        assert!(Grid::from_prices(&[100.0]).is_err());
        assert!(Grid::from_prices(&[100.0, 100.0]).is_err());
        assert!(Grid::from_prices(&[200.0, 100.0]).is_err());
    }

    #[test]
    fn centered_and_percent_step_grids() {
        let centered = centered_levels(100.0, 5.0, 2, GridKind::Arithmetic).expect("centered");
        let prices: Vec<f64> = centered.iter().map(|level| level.price).collect();
        assert_eq!(prices.len(), 5);
        for (actual, expected) in prices.iter().zip([90.0, 95.0, 100.0, 105.0, 110.0]) {
            assert!(approx(*actual, expected));
        }

        let geo = centered_levels(100.0, 10.0, 1, GridKind::Geometric).expect("geo");
        assert!(approx(geo[0].price, 100.0 / 1.1));
        assert!(approx(geo[1].price, 100.0));
        assert!(approx(geo[2].price, 110.0));

        assert!(centered_levels(10.0, 5.0, 3, GridKind::Arithmetic).is_err());
        assert!(centered_levels(100.0, 0.0, 2, GridKind::Arithmetic).is_err());
        assert!(centered_levels(100.0, 5.0, 0, GridKind::Arithmetic).is_err());

        let stepped = percent_step_levels(100.0, 121.0, 10.0).expect("stepped");
        assert_eq!(stepped.len(), 3);
        assert!(approx(stepped[1].price, 110.0));
        assert!(approx(stepped[2].price, 121.0));
        assert!(percent_step_levels(100.0, 200.0, 0.0).is_err());
        assert!(percent_step_levels(100.0, 200.0, 1e-9).is_err());
    }

    #[test]
    fn nearest_bracket_and_crossed_queries() {
        let config = GridConfig::new(100.0, 200.0, 11, GridKind::Arithmetic);
        let grid = Grid::from_config(&config).expect("grid");

        assert_eq!(grid.nearest_level(124.0).expect("nearest").index, 2);
        assert_eq!(grid.nearest_level(125.0).expect("tie").index, 2);
        assert_eq!(grid.nearest_level(1.0).expect("below").index, 0);
        assert!(grid.nearest_level(f64::NAN).is_none());
        assert!(nearest_level(&[], 100.0).is_none());

        assert_eq!(grid.bracket(100.0), Some((0, 0)));
        assert_eq!(grid.bracket(145.0), Some((4, 5)));
        assert_eq!(grid.bracket(200.0), Some((10, 10)));
        assert_eq!(grid.bracket(99.0), None);
        assert_eq!(grid.bracket(201.0), None);
        assert!(grid.contains(150.0));
        assert!(!grid.contains(250.0));

        let up: Vec<usize> = grid
            .crossed_between(105.0, 135.0)
            .iter()
            .map(|level| level.index)
            .collect();
        assert_eq!(up, vec![1, 2, 3]);
        let down: Vec<usize> = grid
            .crossed_between(135.0, 105.0)
            .iter()
            .map(|level| level.index)
            .collect();
        assert_eq!(down, vec![3, 2, 1]);
        assert!(grid.crossed_between(150.0, 150.0).is_empty());
        assert!(grid.crossed_between(f64::INFINITY, 150.0).is_empty());
    }

    #[test]
    fn equal_quote_allocation_splits_total() {
        let config = GridConfig::new(100.0, 200.0, 5, GridKind::Arithmetic);
        let grid = Grid::from_config(&config).expect("grid");
        let allocations = grid.allocate_equal_quote(1_000.0).expect("allocations");
        assert_eq!(allocations.len(), 5);
        let total: f64 = allocations.iter().map(|alloc| alloc.quote_amount).sum();
        assert!(approx(total, 1_000.0));
        for alloc in &allocations {
            assert!(approx(alloc.quote_amount, 200.0));
            assert!(approx(alloc.base_quantity, 200.0 / alloc.price));
        }
        assert!(grid.allocate_equal_quote(0.0).is_err());
        assert!(grid.allocate_equal_quote(f64::NAN).is_err());
        assert!(allocate_equal_quote(&[], 100.0).is_err());
    }

    #[test]
    fn kind_names_round_trip() {
        assert_eq!(GridKind::Arithmetic.as_str(), "arithmetic");
        assert_eq!(GridKind::Geometric.as_str(), "geometric");
        assert_eq!(GridKind::from_name("Geometric"), Some(GridKind::Geometric));
        assert_eq!(GridKind::from_name("triangle"), None);
        assert_eq!(format!("{}", GridKind::Arithmetic), "arithmetic");
        assert_eq!(
            format!("{}", GridError::TooFewLevels),
            "grid needs at least two levels"
        );
    }
}
