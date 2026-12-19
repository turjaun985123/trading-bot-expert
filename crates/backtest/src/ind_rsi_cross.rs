//! RSI threshold-cross detection for the mean-reversion strategy.
//!
//! Two edges matter:
//!
//! * **Buy cross** — RSI crosses *below* the buy level (25, 30, or 35 in
//!   the Step 5 grid): previous closed bar `>= buy_level`, current `< buy_level`.
//! * **Exit cross** — RSI crosses *above* the exit level (50 or 60):
//!   previous closed bar `< exit_level`, current `>= exit_level`. Reaching
//!   the level counts, matching the strategy's `RSI >= exit` rule.
//!
//! Semantics for walk-forward backtesting (closed-bar signal, next-open
//! fill, long-only):
//!
//! * **No repeat while below.** After a buy cross the detector is
//!   [`RsiCrossState::AwaitingExit`] and cannot fire another buy — not
//!   while RSI stays below the buy level, and not if it bounces above the
//!   buy level but below the exit level and dips again. Only an exit cross
//!   (or [`RsiCrossDetector::rearm`] after a stop-loss / max-hold exit
//!   taken outside this module) re-arms it.
//! * **Edges, not levels.** A series starting below the buy level fires
//!   nothing; RSI must be observed at/above it, then cross below. Touching
//!   it exactly is not below it: `above -> equal -> above` is silent,
//!   `above -> equal -> below` fires at the first strictly-below bar.
//! * **Invalid values are gaps.** Non-finite RSI (`NaN` warm-up) and values
//!   outside `0..=100` clear the remembered previous value, so no cross is
//!   reported across a gap. Armed/awaiting-exit state is kept (a gap does
//!   not close a position), but the first valid bar after a gap cannot fire.
//! * Events are stamped with the bar completing the cross (closed when
//!   observed; fills at next open at earliest). No look-ahead, and no
//!   profitability claim — the out-of-sample gate after costs decides.

/// Buy levels in the Step 5 RSI grid.
pub const RSI_BUY_LEVELS: [f64; 3] = [25.0, 30.0, 35.0];
/// Exit levels in the Step 5 RSI grid.
pub const RSI_EXIT_LEVELS: [f64; 2] = [50.0, 60.0];

/// Buy/exit threshold pair, valid iff finite and
/// `0.0 < buy_level < exit_level <= 100.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiCrossConfig {
    /// RSI must cross below this level to fire a buy.
    pub buy_level: f64,
    /// RSI must cross to at or above this level to fire an exit.
    pub exit_level: f64,
}

impl RsiCrossConfig {
    /// Create a configuration, or `None` if the levels are invalid.
    pub fn new(buy_level: f64, exit_level: f64) -> Option<Self> {
        let config = Self {
            buy_level,
            exit_level,
        };
        config.is_valid().then_some(config)
    }

    /// Whether the levels are finite and `0.0 < buy < exit <= 100.0`.
    pub fn is_valid(&self) -> bool {
        self.buy_level.is_finite()
            && self.exit_level.is_finite()
            && self.buy_level > 0.0
            && self.buy_level < self.exit_level
            && self.exit_level <= 100.0
    }

    /// All Step 5 grid pairs: 3 buy x 2 exit = 6, buy-major order.
    pub fn grid() -> Vec<Self> {
        let mut configs = Vec::new();
        for buy_level in RSI_BUY_LEVELS {
            for exit_level in RSI_EXIT_LEVELS {
                if let Some(config) = Self::new(buy_level, exit_level) {
                    configs.push(config);
                }
            }
        }
        configs
    }
}

/// Which threshold cross fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsiCrossKind {
    /// RSI crossed below the buy level (long-entry signal).
    BuyCrossBelow,
    /// RSI crossed to at or above the exit level (exit signal).
    ExitCrossAbove,
}

impl RsiCrossKind {
    /// `true` for a buy cross.
    pub fn is_buy(self) -> bool {
        matches!(self, RsiCrossKind::BuyCrossBelow)
    }

    /// `true` for an exit cross.
    pub fn is_exit(self) -> bool {
        matches!(self, RsiCrossKind::ExitCrossAbove)
    }
}

/// One detected RSI threshold cross.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiCrossEvent {
    /// Index of the closed bar that completed the cross.
    pub index: usize,
    /// Which cross fired.
    pub kind: RsiCrossKind,
    /// RSI on the cross bar.
    pub rsi: f64,
    /// RSI on the previous valid bar, on the other side of the level.
    pub previous_rsi: f64,
    /// The level that was crossed.
    pub level: f64,
}

impl RsiCrossEvent {
    /// Distance past the level: `level - rsi` for a buy, `rsi - level`
    /// for an exit. Non-negative; `0.0` when an exit lands on the level.
    pub fn overshoot(&self) -> f64 {
        match self.kind {
            RsiCrossKind::BuyCrossBelow => self.level - self.rsi,
            RsiCrossKind::ExitCrossAbove => self.rsi - self.level,
        }
    }
}

/// Detector state: which cross it is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsiCrossState {
    /// No buy outstanding; waiting to cross below the buy level.
    Armed,
    /// A buy fired; buys are suppressed until an exit cross or `rearm`.
    AwaitingExit,
}

/// Stateful detector for bar-by-bar replay. Feed one closed-bar RSI at a
/// time via [`RsiCrossDetector::update`], or
/// [`RsiCrossDetector::update_at`] when the caller owns bar indexing.
#[derive(Debug, Clone)]
pub struct RsiCrossDetector {
    config: RsiCrossConfig,
    state: RsiCrossState,
    previous_rsi: Option<f64>,
    next_index: usize,
}

impl RsiCrossDetector {
    /// Fresh detector: armed, no previous value, so the first bar fed can
    /// never fire. Prefer configs from [`RsiCrossConfig::new`]/`grid`.
    pub fn new(config: RsiCrossConfig) -> Self {
        Self {
            config,
            state: RsiCrossState::Armed,
            previous_rsi: None,
            next_index: 0,
        }
    }

    /// The threshold pair in use.
    pub fn config(&self) -> RsiCrossConfig {
        self.config
    }

    /// Current state.
    pub fn state(&self) -> RsiCrossState {
        self.state
    }

    /// `true` while a buy cross can fire.
    pub fn is_armed(&self) -> bool {
        self.state == RsiCrossState::Armed
    }

    /// `true` after a buy fired and before its exit cross.
    pub fn is_awaiting_exit(&self) -> bool {
        self.state == RsiCrossState::AwaitingExit
    }

    /// Last valid RSI fed; `None` initially and after an invalid value.
    pub fn previous_rsi(&self) -> Option<f64> {
        self.previous_rsi
    }

    /// Feed the next closed bar, stamping events with an internal counter
    /// starting at 0 and counting every call, including invalid values.
    pub fn update(&mut self, rsi: f64) -> Option<RsiCrossEvent> {
        self.update_at(self.next_index, rsi)
    }

    /// Feed one closed bar with an explicit index; returns the cross it
    /// completed, if any. Invalid values return `None`, clear the previous
    /// value, and keep the armed/awaiting-exit state.
    pub fn update_at(&mut self, index: usize, rsi: f64) -> Option<RsiCrossEvent> {
        self.next_index = index.saturating_add(1);
        if !is_valid_rsi(rsi) {
            self.previous_rsi = None;
            return None;
        }
        let event = match (self.state, self.previous_rsi) {
            (RsiCrossState::Armed, Some(previous))
                if previous >= self.config.buy_level && rsi < self.config.buy_level =>
            {
                self.state = RsiCrossState::AwaitingExit;
                Some(RsiCrossEvent {
                    index,
                    kind: RsiCrossKind::BuyCrossBelow,
                    rsi,
                    previous_rsi: previous,
                    level: self.config.buy_level,
                })
            }
            (RsiCrossState::AwaitingExit, Some(previous))
                if previous < self.config.exit_level && rsi >= self.config.exit_level =>
            {
                self.state = RsiCrossState::Armed;
                Some(RsiCrossEvent {
                    index,
                    kind: RsiCrossKind::ExitCrossAbove,
                    rsi,
                    previous_rsi: previous,
                    level: self.config.exit_level,
                })
            }
            _ => None,
        };
        self.previous_rsi = Some(rsi);
        event
    }

    /// Re-arm without an exit cross: call when a position was closed by a
    /// rule outside this module (stop-loss, max-hold) or a buy signal was
    /// not taken (e.g. regime filter). Previous RSI is kept, so while RSI
    /// remains below the buy level no new buy fires until it recovers to
    /// at/above the level and crosses below again.
    pub fn rearm(&mut self) {
        self.state = RsiCrossState::Armed;
    }

    /// Fresh state: armed, no previous value, counter back to 0. Use
    /// between series/folds that must not share signal state.
    pub fn reset(&mut self) {
        self.state = RsiCrossState::Armed;
        self.previous_rsi = None;
        self.next_index = 0;
    }
}

/// Whether a value can be an RSI reading: finite and within `0..=100`.
fn is_valid_rsi(rsi: f64) -> bool {
    rsi.is_finite() && (0.0..=100.0).contains(&rsi)
}

/// Every buy/exit cross in a series, in index order. Equivalent to a fresh
/// [`RsiCrossDetector`]: events strictly alternate, starting with a buy.
pub fn detect_rsi_crosses(rsi: &[f64], config: RsiCrossConfig) -> Vec<RsiCrossEvent> {
    let mut detector = RsiCrossDetector::new(config);
    let mut events = Vec::new();
    for (index, &value) in rsi.iter().enumerate() {
        if let Some(event) = detector.update_at(index, value) {
            events.push(event);
        }
    }
    events
}

/// Cross counts as `(buys, exits)`; buys equals exits or exceeds it by one
/// (a buy still awaiting its exit at series end).
pub fn count_rsi_crosses(rsi: &[f64], config: RsiCrossConfig) -> (usize, usize) {
    let mut buys = 0;
    let mut exits = 0;
    for event in detect_rsi_crosses(rsi, config) {
        match event.kind {
            RsiCrossKind::BuyCrossBelow => buys += 1,
            RsiCrossKind::ExitCrossAbove => exits += 1,
        }
    }
    (buys, exits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> RsiCrossConfig {
        RsiCrossConfig::new(30.0, 50.0).expect("30 < 50 is valid")
    }

    fn kinds(events: &[RsiCrossEvent]) -> Vec<RsiCrossKind> {
        events.iter().map(|event| event.kind).collect()
    }

    #[test]
    fn config_validation_and_grid() {
        assert!(RsiCrossConfig::new(25.0, 60.0).is_some());
        assert!(RsiCrossConfig::new(30.0, 30.0).is_none());
        assert!(RsiCrossConfig::new(60.0, 50.0).is_none());
        assert!(RsiCrossConfig::new(0.0, 50.0).is_none());
        assert!(RsiCrossConfig::new(30.0, 100.5).is_none());
        assert!(RsiCrossConfig::new(f64::NAN, 50.0).is_none());
        assert!(RsiCrossConfig::new(30.0, f64::INFINITY).is_none());
        let grid = RsiCrossConfig::grid();
        assert_eq!(grid.len(), 6);
        assert!(grid.iter().all(|c| c.is_valid()));
        assert!((grid[0].buy_level - 25.0).abs() < 1e-12);
        assert!((grid[5].exit_level - 60.0).abs() < 1e-12);
    }

    #[test]
    fn buy_cross_below_then_exit_cross_above() {
        let rsi = [55.0, 42.0, 31.0, 28.0, 35.0, 49.0, 52.0];
        let events = detect_rsi_crosses(&rsi, config());
        assert_eq!(
            kinds(&events),
            vec![RsiCrossKind::BuyCrossBelow, RsiCrossKind::ExitCrossAbove]
        );
        assert_eq!(events[0].index, 3);
        assert!((events[0].previous_rsi - 31.0).abs() < 1e-12);
        assert!((events[0].level - 30.0).abs() < 1e-12);
        assert!((events[0].overshoot() - 2.0).abs() < 1e-12);
        assert_eq!(events[1].index, 6);
        assert!((events[1].overshoot() - 2.0).abs() < 1e-12);
        assert_eq!(count_rsi_crosses(&rsi, config()), (1, 1));
    }

    #[test]
    fn no_repeat_while_below_buy_level() {
        // Cross below at 1, then dip/bounce below the exit level: one buy.
        let rsi = [40.0, 29.0, 22.0, 27.0, 18.0, 29.5, 25.0];
        let events = detect_rsi_crosses(&rsi, config());
        assert_eq!(kinds(&events), vec![RsiCrossKind::BuyCrossBelow]);
        assert_eq!(events[0].index, 1);
        assert_eq!(count_rsi_crosses(&rsi, config()), (1, 0));
    }

    #[test]
    fn bounce_above_buy_but_below_exit_does_not_retrigger() {
        // Buy at 1, bounce to 45, dip below buy again at 4: no second
        // buy. Exit at 6 re-arms; next dip at 8 buys again.
        let rsi = [40.0, 28.0, 45.0, 33.0, 27.0, 40.0, 55.0, 38.0, 26.0];
        let events = detect_rsi_crosses(&rsi, config());
        assert_eq!(
            kinds(&events),
            vec![
                RsiCrossKind::BuyCrossBelow,
                RsiCrossKind::ExitCrossAbove,
                RsiCrossKind::BuyCrossBelow,
            ]
        );
        let indices: Vec<usize> = events.iter().map(|event| event.index).collect();
        assert_eq!(indices, vec![1, 6, 8]);
    }

    #[test]
    fn starting_below_buy_level_fires_nothing() {
        // No observed cross into the dip, and the rise through the exit
        // level is not an exit (nothing is open).
        assert!(detect_rsi_crosses(&[20.0, 18.0, 25.0, 55.0], config()).is_empty());
        assert!(detect_rsi_crosses(&[], config()).is_empty());
        assert!(detect_rsi_crosses(&[10.0], config()).is_empty());
    }

    #[test]
    fn touching_levels_exactly() {
        // Equal to buy level is not below: 40->30->40 silent, 30->29 fires
        // at first strictly-below bar. Landing on exit level is the exit.
        let rsi = [40.0, 30.0, 40.0, 30.0, 29.0, 45.0, 50.0];
        let events = detect_rsi_crosses(&rsi, config());
        assert_eq!(
            kinds(&events),
            vec![RsiCrossKind::BuyCrossBelow, RsiCrossKind::ExitCrossAbove]
        );
        assert_eq!(events[0].index, 4);
        assert_eq!(events[1].index, 6);
        assert!(events[1].overshoot().abs() < 1e-12);
    }

    #[test]
    fn invalid_values_are_gaps_not_crosses() {
        // NaN warm-up, then a dip never crossed into: silent until RSI is
        // seen above the buy level and crosses below at index 4.
        let rsi = [f64::NAN, f64::NAN, 20.0, 45.0, 28.0];
        let events = detect_rsi_crosses(&rsi, config());
        assert_eq!(kinds(&events), vec![RsiCrossKind::BuyCrossBelow]);
        assert_eq!(events[0].index, 4);

        // Infinite/out-of-range values are gaps: 28 -> gap -> 60 is not an
        // exit cross, and the detector still awaits its exit.
        let mut detector = RsiCrossDetector::new(config());
        assert!(detector.update(40.0).is_none());
        assert!(detector.update(28.0).is_some());
        assert!(detector.update(f64::INFINITY).is_none());
        assert_eq!(detector.previous_rsi(), None);
        assert!(detector.update(60.0).is_none());
        assert!(detector.is_awaiting_exit());
        assert!(detector.update(140.0).is_none());
        assert!(detector.update(45.0).is_none());
        assert!(detector.update(51.0).expect("exit").kind.is_exit());
        assert!(detector.is_armed());
    }

    #[test]
    fn rearm_after_external_exit_keeps_no_repeat_rule() {
        // Stop-loss closes externally while RSI is still below the buy
        // level: rearm must not re-buy the same dip.
        let mut detector = RsiCrossDetector::new(config());
        assert!(detector.update(40.0).is_none());
        assert!(detector.update(27.0).is_some());
        detector.rearm();
        assert!(detector.update(24.0).is_none());
        assert!(detector.update(29.0).is_none());
        assert!(detector.update(36.0).is_none());
        let buy = detector.update(28.0).expect("36 -> 28 crosses buy");
        assert!(buy.kind.is_buy());
        assert_eq!(buy.index, 5);
    }

    #[test]
    fn detector_indices_reset_and_state() {
        let mut detector = RsiCrossDetector::new(config());
        assert!(detector.is_armed());
        assert_eq!(detector.previous_rsi(), None);
        assert!(detector.update_at(100, 44.0).is_none());
        assert_eq!(detector.update_at(101, 29.0).expect("buy").index, 101);
        assert_eq!(detector.state(), RsiCrossState::AwaitingExit);
        assert!((detector.config().buy_level - 30.0).abs() < 1e-12);
        detector.reset();
        assert!(detector.is_armed());
        assert!(detector.update(20.0).is_none());
        assert!(detector.update(45.0).is_none());
        assert_eq!(detector.update(25.0).expect("buy").index, 2);
    }

    #[test]
    fn grid_levels_change_signal_timing() {
        // Buy 35 fires earlier than buy 25; exit 60 later than exit 50.
        let rsi = [60.0, 34.0, 24.0, 40.0, 55.0, 65.0];
        let eager = RsiCrossConfig::new(35.0, 50.0).expect("valid");
        let patient = RsiCrossConfig::new(25.0, 60.0).expect("valid");
        let eager_idx: Vec<usize> = detect_rsi_crosses(&rsi, eager)
            .iter()
            .map(|event| event.index)
            .collect();
        let patient_idx: Vec<usize> = detect_rsi_crosses(&rsi, patient)
            .iter()
            .map(|event| event.index)
            .collect();
        assert_eq!(eager_idx, vec![1, 4]);
        assert_eq!(patient_idx, vec![2, 5]);
        assert!(RsiCrossKind::BuyCrossBelow.is_buy());
        assert!(!RsiCrossKind::BuyCrossBelow.is_exit());
    }
}
