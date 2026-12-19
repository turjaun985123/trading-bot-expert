//! Long-only position finite state machine for walk-forward backtests.
//!
//! No-look-ahead is structural: a signal from a closed bar only enters a
//! *pending* state; the fill happens at a later bar's open via
//! [`PositionFsm::on_bar_open`], and a same-bar fill is rejected.
//! `Flat -> PendingEntry -> Long -> PendingExit -> Flat`. No shorts and no
//! pyramiding: redundant signals are ignored, not queued.
//! [`PositionFsm::force_close`] ends a fold/backtest flat, closing any open
//! position at the final price so exposure is never dropped from OOS
//! accounting; a never-filled pending entry is cancelled instead. Returns
//! are gross (fees/slippage belong to the cost model). State tracking only;
//! no profitability claim.

/// A trading signal derived from a closed bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    EnterLong,
    ExitLong,
    Hold,
}

/// The current position state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PositionState {
    Flat,
    PendingEntry {
        signal_index: usize,
    },
    Long {
        entry_price: f64,
        entry_index: usize,
    },
    PendingExit {
        entry_price: f64,
        entry_index: usize,
        signal_index: usize,
    },
}

/// An event produced by a state transition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FsmEvent {
    None,
    Ignored {
        signal: Signal,
    },
    EntryRequested {
        signal_index: usize,
    },
    Entered {
        price: f64,
        index: usize,
    },
    ExitRequested {
        signal_index: usize,
    },
    Exited {
        entry_price: f64,
        exit_price: f64,
        entry_index: usize,
        exit_index: usize,
        forced: bool,
        gross_return: f64,
    },
    EntryCancelled {
        signal_index: usize,
        index: usize,
    },
}

/// Errors returned by invalid FSM inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsmError {
    InvalidPrice,
    LookAheadFill {
        signal_index: usize,
        fill_index: usize,
    },
}

fn validate_price(price: f64) -> Result<(), FsmError> {
    if price.is_finite() && price > 0.0 {
        Ok(())
    } else {
        Err(FsmError::InvalidPrice)
    }
}

/// Long-only position FSM with force-close at end of data.
#[derive(Debug, Clone)]
pub struct PositionFsm {
    state: PositionState,
    completed_trades: usize,
    forced_closes: usize,
}

impl Default for PositionFsm {
    fn default() -> Self {
        Self::new()
    }
}

impl PositionFsm {
    pub fn new() -> Self {
        Self {
            state: PositionState::Flat,
            completed_trades: 0,
            forced_closes: 0,
        }
    }

    pub fn state(&self) -> PositionState {
        self.state
    }

    pub fn is_flat(&self) -> bool {
        matches!(self.state, PositionState::Flat)
    }

    pub fn is_long(&self) -> bool {
        matches!(
            self.state,
            PositionState::Long { .. } | PositionState::PendingExit { .. }
        )
    }

    pub fn is_pending(&self) -> bool {
        matches!(
            self.state,
            PositionState::PendingEntry { .. } | PositionState::PendingExit { .. }
        )
    }

    pub fn entry_price(&self) -> Option<f64> {
        match self.state {
            PositionState::Long { entry_price, .. }
            | PositionState::PendingExit { entry_price, .. } => Some(entry_price),
            PositionState::Flat | PositionState::PendingEntry { .. } => None,
        }
    }

    pub fn completed_trades(&self) -> usize {
        self.completed_trades
    }

    pub fn forced_closes(&self) -> usize {
        self.forced_closes
    }

    pub fn unrealized_return(&self, price: f64) -> Option<f64> {
        validate_price(price).ok()?;
        self.entry_price().map(|entry| price / entry - 1.0)
    }

    pub fn on_signal(&mut self, signal: Signal, bar_index: usize) -> FsmEvent {
        match (self.state, signal) {
            (PositionState::Flat, Signal::EnterLong) => {
                self.state = PositionState::PendingEntry {
                    signal_index: bar_index,
                };
                FsmEvent::EntryRequested {
                    signal_index: bar_index,
                }
            }
            (
                PositionState::Long {
                    entry_price,
                    entry_index,
                },
                Signal::ExitLong,
            ) => {
                self.state = PositionState::PendingExit {
                    entry_price,
                    entry_index,
                    signal_index: bar_index,
                };
                FsmEvent::ExitRequested {
                    signal_index: bar_index,
                }
            }
            (_, Signal::Hold) => FsmEvent::None,
            _ => FsmEvent::Ignored { signal },
        }
    }

    pub fn on_bar_open(&mut self, price: f64, bar_index: usize) -> Result<FsmEvent, FsmError> {
        let signal_index = match self.state {
            PositionState::Flat | PositionState::Long { .. } => return Ok(FsmEvent::None),
            PositionState::PendingEntry { signal_index }
            | PositionState::PendingExit { signal_index, .. } => signal_index,
        };
        validate_price(price)?;
        if bar_index <= signal_index {
            return Err(FsmError::LookAheadFill {
                signal_index,
                fill_index: bar_index,
            });
        }
        match self.state {
            PositionState::PendingEntry { .. } => {
                self.state = PositionState::Long {
                    entry_price: price,
                    entry_index: bar_index,
                };
                Ok(FsmEvent::Entered {
                    price,
                    index: bar_index,
                })
            }
            PositionState::PendingExit {
                entry_price,
                entry_index,
                ..
            } => Ok(self.close(entry_price, entry_index, price, bar_index, false)),
            PositionState::Flat | PositionState::Long { .. } => Ok(FsmEvent::None),
        }
    }

    pub fn force_close(&mut self, price: f64, bar_index: usize) -> Result<FsmEvent, FsmError> {
        match self.state {
            PositionState::Flat => Ok(FsmEvent::None),
            PositionState::PendingEntry { signal_index } => {
                self.state = PositionState::Flat;
                Ok(FsmEvent::EntryCancelled {
                    signal_index,
                    index: bar_index,
                })
            }
            PositionState::Long {
                entry_price,
                entry_index,
            }
            | PositionState::PendingExit {
                entry_price,
                entry_index,
                ..
            } => {
                validate_price(price)?;
                Ok(self.close(entry_price, entry_index, price, bar_index, true))
            }
        }
    }

    pub fn reset(&mut self) {
        self.state = PositionState::Flat;
        self.completed_trades = 0;
        self.forced_closes = 0;
    }

    fn close(
        &mut self,
        entry_price: f64,
        entry_index: usize,
        exit_price: f64,
        exit_index: usize,
        forced: bool,
    ) -> FsmEvent {
        self.state = PositionState::Flat;
        self.completed_trades += 1;
        if forced {
            self.forced_closes += 1;
        }
        FsmEvent::Exited {
            entry_price,
            exit_price,
            entry_index,
            exit_index,
            forced,
            gross_return: exit_price / entry_price - 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-12;

    fn entered() -> PositionFsm {
        let mut fsm = PositionFsm::new();
        fsm.on_signal(Signal::EnterLong, 10);
        fsm.on_bar_open(100.0, 11).expect("valid fill");
        fsm
    }

    fn exited(event: FsmEvent) -> (bool, f64, usize, usize) {
        match event {
            FsmEvent::Exited {
                forced,
                gross_return,
                entry_index,
                exit_index,
                ..
            } => (forced, gross_return, entry_index, exit_index),
            other => panic!("expected Exited, got {other:?}"),
        }
    }

    #[test]
    fn entry_fills_at_next_open_not_signal_bar() {
        let mut fsm = PositionFsm::new();
        let req = fsm.on_signal(Signal::EnterLong, 10);
        assert_eq!(req, FsmEvent::EntryRequested { signal_index: 10 });
        assert!(fsm.is_pending() && !fsm.is_long());
        let err = FsmError::LookAheadFill {
            signal_index: 10,
            fill_index: 10,
        };
        assert_eq!(fsm.on_bar_open(100.0, 10), Err(err));
        assert!(fsm.is_pending(), "rejected fill leaves state unchanged");
        let fill = fsm.on_bar_open(101.0, 11).expect("next open fills");
        assert_eq!(
            fill,
            FsmEvent::Entered {
                price: 101.0,
                index: 11
            }
        );
        assert!(fsm.is_long());
        assert_eq!(fsm.entry_price(), Some(101.0));
    }

    #[test]
    fn full_round_trip_reports_gross_return() {
        let mut fsm = entered();
        let req = fsm.on_signal(Signal::ExitLong, 15);
        assert_eq!(req, FsmEvent::ExitRequested { signal_index: 15 });
        assert!(fsm.is_long() && fsm.is_pending());
        let (forced, ret, entry_idx, exit_idx) = exited(fsm.on_bar_open(110.0, 16).expect("fills"));
        assert!(!forced && (ret - 0.10).abs() < EPS);
        assert_eq!((entry_idx, exit_idx), (11, 16));
        assert!(fsm.is_flat());
        assert_eq!((fsm.completed_trades(), fsm.forced_closes()), (1, 0));
    }

    #[test]
    fn redundant_signals_ignored_no_pyramiding_no_short() {
        let mut fsm = PositionFsm::new();
        let exit = FsmEvent::Ignored {
            signal: Signal::ExitLong,
        };
        assert_eq!(fsm.on_signal(Signal::ExitLong, 0), exit);
        assert!(fsm.is_flat(), "exit while flat opens no short");
        fsm.on_signal(Signal::EnterLong, 1);
        let enter = FsmEvent::Ignored {
            signal: Signal::EnterLong,
        };
        assert_eq!(fsm.on_signal(Signal::EnterLong, 2), enter);
        fsm.on_bar_open(50.0, 2).expect("fills after first signal");
        fsm.on_signal(Signal::EnterLong, 3);
        assert_eq!(fsm.entry_price(), Some(50.0), "no pyramiding");
        assert_eq!(fsm.on_signal(Signal::Hold, 4), FsmEvent::None);
        assert_eq!(
            fsm.on_bar_open(51.0, 5),
            Ok(FsmEvent::None),
            "no pending, no-op"
        );
    }

    #[test]
    fn force_close_closes_open_position_and_counts_it() {
        let mut fsm = entered();
        let (forced, ret, _, exit_idx) = exited(fsm.force_close(90.0, 99).expect("close"));
        assert!(forced && exit_idx == 99 && (ret + 0.10).abs() < EPS);
        assert!(fsm.is_flat());
        assert_eq!((fsm.completed_trades(), fsm.forced_closes()), (1, 1));
        assert_eq!(fsm.force_close(90.0, 100), Ok(FsmEvent::None));
        assert_eq!(fsm.completed_trades(), 1);
        assert_eq!(fsm.state(), PositionState::Flat);
    }

    #[test]
    fn force_close_cancels_pending_entry_and_forces_pending_exit() {
        let mut fsm = PositionFsm::new();
        fsm.on_signal(Signal::EnterLong, 42);
        let cancelled = FsmEvent::EntryCancelled {
            signal_index: 42,
            index: 42,
        };
        assert_eq!(fsm.force_close(123.0, 42), Ok(cancelled));
        assert!(fsm.is_flat());
        assert_eq!((fsm.completed_trades(), fsm.forced_closes()), (0, 0));
        let mut fsm = entered();
        fsm.on_signal(Signal::ExitLong, 20);
        let (forced, ret, _, _) = exited(fsm.force_close(105.0, 20).expect("close"));
        assert!(forced && (ret - 0.05).abs() < EPS);
        assert_eq!(fsm.forced_closes(), 1);
    }

    #[test]
    fn invalid_prices_rejected_without_state_change() {
        let mut fsm = PositionFsm::new();
        fsm.on_signal(Signal::EnterLong, 0);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(fsm.on_bar_open(bad, 1), Err(FsmError::InvalidPrice));
            assert!(fsm.is_pending());
        }
        fsm.on_bar_open(100.0, 1).expect("valid fill");
        assert_eq!(fsm.force_close(f64::NAN, 5), Err(FsmError::InvalidPrice));
        assert!(fsm.is_long());
        assert_eq!(PositionFsm::default().entry_price(), None);
    }
}
