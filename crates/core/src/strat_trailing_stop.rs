//! Trailing stop price tracker.
//!
//! A market-agnostic, standalone tracker for a single open position. As the
//! price moves in the position's favour, the stop ratchets along behind the
//! best price seen so far (the peak for a long, the trough for a short); it
//! never moves against the position. When the price retraces to the stop,
//! the tracker reports a trigger and latches in that state until reset.
//!
//! The trail distance can be a percentage of the extreme price, an absolute
//! price distance, or a multiple of a caller-supplied ATR value. An optional
//! activation price keeps the stop dormant until the market first reaches a
//! chosen level, which is useful for letting a position breathe before the
//! trail engages.
//!
//! This module only tracks prices and reports state. It places no orders,
//! makes no network calls, and makes no claim about profitability; acting on
//! a trigger (for example against a testnet account) is the caller's job.

use std::fmt;

/// Direction of the position being protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionSide {
    /// Long position: profits when price rises, stop sits below the peak.
    Long,
    /// Short position: profits when price falls, stop sits above the trough.
    Short,
}

impl PositionSide {
    /// Returns the opposite side.
    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Self::Long => Self::Short,
            Self::Short => Self::Long,
        }
    }

    /// Returns `true` for a long position.
    #[must_use]
    pub fn is_long(self) -> bool {
        matches!(self, Self::Long)
    }
}

/// How far behind the extreme price the stop trails.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrailMode {
    /// Trail by a percentage of the extreme price, e.g. `2.0` means 2%.
    /// Must be in the range `(0, 100)`.
    Percent(f64),
    /// Trail by a fixed absolute price distance. Must be positive.
    Absolute(f64),
    /// Trail by `multiple * atr`, where `atr` is a caller-computed average
    /// true range. Both values must be positive.
    AtrMultiple {
        /// Average true range supplied by the caller.
        atr: f64,
        /// How many ATRs behind the extreme the stop sits.
        multiple: f64,
    },
}

impl TrailMode {
    /// Validates the parameters of this mode.
    ///
    /// # Errors
    ///
    /// Returns [`TrailingStopError::InvalidTrail`] if any parameter is not
    /// finite and positive, or if a percentage is at least 100.
    pub fn validate(self) -> Result<(), TrailingStopError> {
        match self {
            Self::Percent(percent) => {
                if percent.is_finite() && percent > 0.0 && percent < 100.0 {
                    Ok(())
                } else {
                    Err(TrailingStopError::InvalidTrail)
                }
            }
            Self::Absolute(distance) => {
                if distance.is_finite() && distance > 0.0 {
                    Ok(())
                } else {
                    Err(TrailingStopError::InvalidTrail)
                }
            }
            Self::AtrMultiple { atr, multiple } => {
                if atr.is_finite() && atr > 0.0 && multiple.is_finite() && multiple > 0.0 {
                    Ok(())
                } else {
                    Err(TrailingStopError::InvalidTrail)
                }
            }
        }
    }

    /// Returns the trail distance behind `extreme_price`.
    ///
    /// # Errors
    ///
    /// Returns an error if the mode or the extreme price is invalid, or if
    /// the computed distance is not finite and positive.
    pub fn distance_behind(self, extreme_price: f64) -> Result<f64, TrailingStopError> {
        self.validate()?;
        validate_price(extreme_price)?;
        let distance = match self {
            Self::Percent(percent) => extreme_price * percent / 100.0,
            Self::Absolute(distance) => distance,
            Self::AtrMultiple { atr, multiple } => atr * multiple,
        };
        if distance.is_finite() && distance > 0.0 {
            Ok(distance)
        } else {
            Err(TrailingStopError::InvalidTrail)
        }
    }
}

/// Errors returned by the trailing stop tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrailingStopError {
    /// A price was not finite and strictly positive.
    InvalidPrice,
    /// The trail distance parameters were invalid, or the distance would
    /// place a long stop at or below zero.
    InvalidTrail,
    /// The activation price was invalid for the position side, for example
    /// below the entry price of a long position.
    InvalidActivation,
    /// A computed stop price was not finite.
    NonFiniteStop,
}

impl fmt::Display for TrailingStopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidPrice => "price must be finite and positive",
            Self::InvalidTrail => "trail distance must be finite and positive",
            Self::InvalidActivation => "activation price is invalid for the position side",
            Self::NonFiniteStop => "computed stop price is not finite",
        };
        f.write_str(message)
    }
}

impl std::error::Error for TrailingStopError {}

/// Validates that `price` is finite and strictly positive.
///
/// # Errors
///
/// Returns [`TrailingStopError::InvalidPrice`] otherwise.
pub fn validate_price(price: f64) -> Result<f64, TrailingStopError> {
    if price.is_finite() && price > 0.0 {
        Ok(price)
    } else {
        Err(TrailingStopError::InvalidPrice)
    }
}

/// Computes the candidate stop price for `side` trailing `extreme_price`.
///
/// # Errors
///
/// Returns an error if the inputs are invalid or the result is not finite.
/// For a long position the result must also be positive.
pub fn candidate_stop_price(
    side: PositionSide,
    extreme_price: f64,
    mode: TrailMode,
) -> Result<f64, TrailingStopError> {
    let distance = mode.distance_behind(extreme_price)?;
    let stop = match side {
        PositionSide::Long => extreme_price - distance,
        PositionSide::Short => extreme_price + distance,
    };
    if !stop.is_finite() {
        return Err(TrailingStopError::NonFiniteStop);
    }
    if side.is_long() && stop <= 0.0 {
        return Err(TrailingStopError::InvalidTrail);
    }
    Ok(stop)
}

/// Outcome of feeding one price into a [`TrailingStopTracker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UpdateOutcome {
    /// The price that was just processed.
    pub price: f64,
    /// Best price seen since activation (peak for long, trough for short).
    pub extreme_price: f64,
    /// Current stop price, or `None` while waiting for activation.
    pub stop_price: Option<f64>,
    /// Whether the trailing stop is active after this update.
    pub active: bool,
    /// Whether this update moved the stop in the position's favour.
    pub stop_moved: bool,
    /// Whether the stop has triggered (latched once true).
    pub triggered: bool,
    /// Signed distance from `price` to the stop, in price units. Positive
    /// while the price is on the safe side of the stop; `None` if inactive.
    pub distance_to_stop: Option<f64>,
}

/// Tracks a trailing stop for one position.
///
/// Feed prices with [`TrailingStopTracker::update`] in chronological order.
/// The stop only ever ratchets in the position's favour. Once triggered, the
/// state latches: further updates keep reporting `triggered` until
/// [`TrailingStopTracker::reset`] starts a fresh position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailingStopTracker {
    /// Direction of the protected position.
    pub side: PositionSide,
    /// Price at which the position was opened.
    pub entry_price: f64,
    /// How far behind the extreme price the stop trails.
    pub mode: TrailMode,
    /// Optional price that must be reached before the trail engages.
    pub activation_price: Option<f64>,
    /// Best price seen since activation.
    pub extreme_price: f64,
    /// Current stop price, or `None` while waiting for activation.
    pub stop_price: Option<f64>,
    /// Whether the stop has triggered.
    pub triggered: bool,
    /// Number of prices processed for the current position.
    pub updates_seen: u64,
}

impl TrailingStopTracker {
    /// Creates a tracker whose stop is active immediately.
    ///
    /// # Errors
    ///
    /// Returns an error if the entry price or trail mode is invalid, or if
    /// the initial stop would be at or below zero for a long position.
    pub fn new(
        side: PositionSide,
        entry_price: f64,
        mode: TrailMode,
    ) -> Result<Self, TrailingStopError> {
        Self::with_activation(side, entry_price, mode, None)
    }

    /// Creates a tracker that stays dormant until `activation_price` is
    /// reached, if one is given.
    ///
    /// For a long position the activation price must be at or above the
    /// entry price; for a short it must be at or below the entry price.
    /// Prices seen before activation do not move the extreme, so the trail
    /// is measured from the activation point onward.
    ///
    /// # Errors
    ///
    /// Returns an error if any input is invalid.
    pub fn with_activation(
        side: PositionSide,
        entry_price: f64,
        mode: TrailMode,
        activation_price: Option<f64>,
    ) -> Result<Self, TrailingStopError> {
        validate_price(entry_price)?;
        mode.validate()?;
        if let Some(activation) = activation_price {
            validate_price(activation).map_err(|_| TrailingStopError::InvalidActivation)?;
            let reachable = match side {
                PositionSide::Long => activation >= entry_price,
                PositionSide::Short => activation <= entry_price,
            };
            if !reachable {
                return Err(TrailingStopError::InvalidActivation);
            }
        }
        // Reject configurations whose initial stop is unusable, even when
        // activation is deferred, so misconfiguration fails fast.
        candidate_stop_price(side, entry_price, mode)?;
        let stop_price = if activation_price.is_none() {
            Some(candidate_stop_price(side, entry_price, mode)?)
        } else {
            None
        };
        Ok(Self {
            side,
            entry_price,
            mode,
            activation_price,
            extreme_price: entry_price,
            stop_price,
            triggered: false,
            updates_seen: 0,
        })
    }

    /// Returns `true` once the activation price has been reached (or
    /// immediately, when no activation price was configured).
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.stop_price.is_some()
    }

    /// Returns `true` if the stop has triggered.
    #[must_use]
    pub fn is_triggered(&self) -> bool {
        self.triggered
    }

    /// Signed distance from `price` to the current stop. Positive while the
    /// price is on the safe side; `None` while inactive or if `price` is
    /// invalid.
    #[must_use]
    pub fn distance_to_stop(&self, price: f64) -> Option<f64> {
        if validate_price(price).is_err() {
            return None;
        }
        self.stop_price.map(|stop| match self.side {
            PositionSide::Long => price - stop,
            PositionSide::Short => stop - price,
        })
    }

    /// Favourable move from entry to the extreme price, as a percentage of
    /// the entry price. Zero before any favourable move.
    #[must_use]
    pub fn peak_gain_percent(&self) -> f64 {
        if validate_price(self.entry_price).is_err() {
            return 0.0;
        }
        let gain = match self.side {
            PositionSide::Long => self.extreme_price - self.entry_price,
            PositionSide::Short => self.entry_price - self.extreme_price,
        };
        if gain.is_finite() && gain > 0.0 {
            gain / self.entry_price * 100.0
        } else {
            0.0
        }
    }

    /// Feeds the next market price into the tracker.
    ///
    /// Updates the extreme price, ratchets the stop if the candidate stop is
    /// more favourable than the current one, and checks for a trigger.
    /// After a trigger the state latches and the stop no longer moves.
    ///
    /// # Errors
    ///
    /// Returns [`TrailingStopError::InvalidPrice`] if `price` is not finite
    /// and positive; the tracker state is left unchanged in that case.
    pub fn update(&mut self, price: f64) -> Result<UpdateOutcome, TrailingStopError> {
        validate_price(price)?;
        // The mode is a public field, so re-validate it on every update.
        self.mode.validate()?;
        self.updates_seen = self.updates_seen.saturating_add(1);

        if self.triggered {
            return Ok(self.outcome(price, false));
        }

        if !self.is_active() {
            let activation = self.activation_price.unwrap_or(self.entry_price);
            let reached = match self.side {
                PositionSide::Long => price >= activation,
                PositionSide::Short => price <= activation,
            };
            if !reached {
                return Ok(self.outcome(price, false));
            }
            // The trail starts measuring from the activation crossing.
            let stop = candidate_stop_price(self.side, price, self.mode)?;
            self.extreme_price = price;
            self.stop_price = Some(stop);
            return Ok(self.outcome(price, true));
        }

        let previous_stop = self.stop_price;
        let new_extreme = match self.side {
            PositionSide::Long => self.extreme_price.max(price),
            PositionSide::Short => self.extreme_price.min(price),
        };
        let candidate = candidate_stop_price(self.side, new_extreme, self.mode)?;
        self.extreme_price = new_extreme;
        if let Some(current) = self.stop_price {
            let more_favourable = match self.side {
                PositionSide::Long => candidate > current,
                PositionSide::Short => candidate < current,
            };
            if more_favourable {
                self.stop_price = Some(candidate);
            }
        }

        if let Some(stop) = self.stop_price {
            let hit = match self.side {
                PositionSide::Long => price <= stop,
                PositionSide::Short => price >= stop,
            };
            if hit {
                self.triggered = true;
            }
        }

        Ok(self.outcome(price, self.stop_price != previous_stop))
    }

    /// Feeds a slice of prices in order, returning one outcome per price.
    /// An empty slice returns an empty vector and leaves the state unchanged.
    ///
    /// # Errors
    ///
    /// Returns on the first invalid price; outcomes for earlier prices have
    /// already been applied to the tracker.
    pub fn evaluate_series(
        &mut self,
        prices: &[f64],
    ) -> Result<Vec<UpdateOutcome>, TrailingStopError> {
        let mut outcomes = Vec::with_capacity(prices.len());
        for &price in prices {
            outcomes.push(self.update(price)?);
        }
        Ok(outcomes)
    }

    /// Starts tracking a fresh position with the same side, mode, and
    /// activation offset relative to the new entry price.
    ///
    /// The activation price, if any, is shifted by the same absolute amount
    /// as the entry price so its distance from entry is preserved.
    ///
    /// # Errors
    ///
    /// Returns an error if the new entry price is invalid or the shifted
    /// activation price would be invalid; state is unchanged on error.
    pub fn reset(&mut self, new_entry_price: f64) -> Result<(), TrailingStopError> {
        validate_price(new_entry_price)?;
        let shifted_activation = match self.activation_price {
            Some(activation) => {
                let shifted = activation + (new_entry_price - self.entry_price);
                validate_price(shifted).map_err(|_| TrailingStopError::InvalidActivation)?;
                Some(shifted)
            }
            None => None,
        };
        *self = Self::with_activation(self.side, new_entry_price, self.mode, shifted_activation)?;
        Ok(())
    }

    /// Builds the outcome snapshot for `price` without changing any state.
    #[must_use]
    pub fn outcome(&self, price: f64, stop_moved: bool) -> UpdateOutcome {
        UpdateOutcome {
            price,
            extreme_price: self.extreme_price,
            stop_price: self.stop_price,
            active: self.is_active(),
            stop_moved,
            triggered: self.triggered,
            distance_to_stop: self.distance_to_stop(price),
        }
    }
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
    fn long_percent_stop_ratchets_up_and_triggers() {
        let mut tracker =
            TrailingStopTracker::new(PositionSide::Long, 100.0, TrailMode::Percent(10.0))
                .expect("valid tracker");
        assert_close(tracker.stop_price.expect("active"), 90.0);

        // Price rises: peak 120, stop trails 10% behind at 108.
        let outcome = tracker.update(120.0).expect("valid price");
        assert!(outcome.stop_moved);
        assert!(!outcome.triggered);
        assert_close(outcome.extreme_price, 120.0);
        assert_close(outcome.stop_price.expect("active"), 108.0);
        assert_close(outcome.distance_to_stop.expect("active"), 12.0);

        // A dip that stays above the stop must not lower the stop.
        let outcome = tracker.update(115.0).expect("valid price");
        assert!(!outcome.stop_moved);
        assert!(!outcome.triggered);
        assert_close(outcome.stop_price.expect("active"), 108.0);

        // Retracing to the stop triggers and latches.
        let outcome = tracker.update(108.0).expect("valid price");
        assert!(outcome.triggered);
        let outcome = tracker.update(150.0).expect("valid price");
        assert!(outcome.triggered);
        assert_close(outcome.stop_price.expect("active"), 108.0);
        assert_close(tracker.peak_gain_percent(), 20.0);
    }

    #[test]
    fn short_absolute_stop_ratchets_down_and_triggers() {
        let mut tracker =
            TrailingStopTracker::new(PositionSide::Short, 50.0, TrailMode::Absolute(5.0))
                .expect("valid tracker");
        assert_close(tracker.stop_price.expect("active"), 55.0);

        let outcome = tracker.update(40.0).expect("valid price");
        assert!(outcome.stop_moved);
        assert_close(outcome.extreme_price, 40.0);
        assert_close(outcome.stop_price.expect("active"), 45.0);

        // Bounce below the stop: no trigger, stop unchanged.
        let outcome = tracker.update(44.0).expect("valid price");
        assert!(!outcome.triggered);
        assert_close(outcome.stop_price.expect("active"), 45.0);

        let outcome = tracker.update(45.5).expect("valid price");
        assert!(outcome.triggered);
        assert!(tracker.is_triggered());
    }

    #[test]
    fn activation_price_keeps_stop_dormant_until_reached() {
        let mut tracker = TrailingStopTracker::with_activation(
            PositionSide::Long,
            100.0,
            TrailMode::Percent(5.0),
            Some(110.0),
        )
        .expect("valid tracker");
        assert!(!tracker.is_active());

        // Below activation: no stop, extreme does not move, no trigger even
        // on a sharp fall.
        let outcome = tracker.update(105.0).expect("valid price");
        assert!(!outcome.active);
        assert_eq!(outcome.stop_price, None);
        let outcome = tracker.update(80.0).expect("valid price");
        assert!(!outcome.triggered);

        // Crossing activation engages the trail from that price.
        let outcome = tracker.update(112.0).expect("valid price");
        assert!(outcome.active);
        assert_close(outcome.extreme_price, 112.0);
        assert_close(outcome.stop_price.expect("active"), 106.4);

        let outcome = tracker.update(106.0).expect("valid price");
        assert!(outcome.triggered);
    }

    #[test]
    fn atr_mode_and_series_evaluation() {
        let mode = TrailMode::AtrMultiple {
            atr: 2.0,
            multiple: 3.0,
        };
        let mut tracker =
            TrailingStopTracker::new(PositionSide::Long, 100.0, mode).expect("valid tracker");
        assert_close(tracker.stop_price.expect("active"), 94.0);

        // Empty input is a no-op, not a panic.
        let outcomes = tracker.evaluate_series(&[]).expect("empty series");
        assert!(outcomes.is_empty());
        assert_eq!(tracker.updates_seen, 0);

        let outcomes = tracker
            .evaluate_series(&[104.0, 110.0, 105.0, 103.0])
            .expect("valid series");
        assert_eq!(outcomes.len(), 4);
        assert_close(outcomes[1].stop_price.expect("active"), 104.0);
        assert!(!outcomes[2].triggered);
        assert!(outcomes[3].triggered);
        assert_eq!(tracker.updates_seen, 4);
    }

    #[test]
    fn invalid_inputs_are_rejected_without_panicking() {
        assert_eq!(
            TrailingStopTracker::new(PositionSide::Long, 0.0, TrailMode::Percent(5.0)),
            Err(TrailingStopError::InvalidPrice)
        );
        assert_eq!(
            TrailingStopTracker::new(PositionSide::Long, f64::NAN, TrailMode::Percent(5.0)),
            Err(TrailingStopError::InvalidPrice)
        );
        assert_eq!(
            TrailingStopTracker::new(PositionSide::Long, 100.0, TrailMode::Percent(100.0)),
            Err(TrailingStopError::InvalidTrail)
        );
        assert_eq!(
            TrailingStopTracker::new(PositionSide::Long, 100.0, TrailMode::Absolute(-1.0)),
            Err(TrailingStopError::InvalidTrail)
        );
        // An absolute trail wider than the entry price would put a long
        // stop below zero.
        assert_eq!(
            TrailingStopTracker::new(PositionSide::Long, 100.0, TrailMode::Absolute(150.0)),
            Err(TrailingStopError::InvalidTrail)
        );
        // Activation on the wrong side of entry is rejected.
        assert_eq!(
            TrailingStopTracker::with_activation(
                PositionSide::Long,
                100.0,
                TrailMode::Percent(5.0),
                Some(90.0),
            ),
            Err(TrailingStopError::InvalidActivation)
        );

        let mut tracker =
            TrailingStopTracker::new(PositionSide::Long, 100.0, TrailMode::Percent(5.0))
                .expect("valid tracker");
        assert_eq!(tracker.update(-3.0), Err(TrailingStopError::InvalidPrice));
        assert_eq!(
            tracker.update(f64::INFINITY),
            Err(TrailingStopError::InvalidPrice)
        );
        assert_eq!(tracker.updates_seen, 0);
        assert_close(tracker.stop_price.expect("active"), 95.0);
    }

    #[test]
    fn reset_starts_a_fresh_position() {
        let mut tracker = TrailingStopTracker::with_activation(
            PositionSide::Short,
            100.0,
            TrailMode::Absolute(4.0),
            Some(95.0),
        )
        .expect("valid tracker");
        let outcome = tracker.update(90.0).expect("valid price");
        assert!(outcome.active);
        let outcome = tracker.update(95.0).expect("valid price");
        assert!(outcome.triggered);

        tracker.reset(200.0).expect("valid reset");
        assert!(!tracker.is_triggered());
        assert!(!tracker.is_active());
        assert_eq!(tracker.updates_seen, 0);
        // Activation keeps its 5-unit offset below the new entry.
        assert_close(tracker.activation_price.expect("activation"), 195.0);
        let outcome = tracker.update(194.0).expect("valid price");
        assert!(outcome.active);
        assert_close(outcome.stop_price.expect("active"), 198.0);
    }
}
