//! Risk rules: every order must pass risk before execution.

use tbe_core::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiskLimits {
    pub max_position: Decimal,
    pub max_daily_loss: Decimal,
    pub kill_switch: bool,
}

impl RiskLimits {
    pub fn allows_position(&self, size: Decimal) -> bool {
        !self.kill_switch && size.is_positive() && size <= self.max_position
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_switch_blocks() {
        let limits = RiskLimits {
            max_position: Decimal::from_int(10),
            max_daily_loss: Decimal::from_int(5),
            kill_switch: true,
        };
        assert!(!limits.allows_position(Decimal::from_int(1)));
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod prop_risk;
pub mod risk_cooldown;
pub mod risk_daily_loss;
pub mod risk_drawdown_guard;
pub mod risk_exposure;
pub mod risk_kill_switch_state;
pub mod risk_leverage_cap;
pub mod risk_margin_check;
pub mod risk_position_size;
pub mod risk_risk_reward;
pub mod risk_stop_loss;

// Step 3 modules (100-agent wave, BTCUSDT 15m MA crossover).
pub mod prop_gate;
pub mod risk_audit_decision;
pub mod risk_cooldown_bars;
pub mod risk_equity_floor;
pub mod risk_fee_budget;
pub mod risk_loss_streak;
pub mod risk_max_trades_day;
pub mod risk_position_cap;
pub mod risk_replay_limits;
pub mod risk_signal_gate;
pub mod risk_slippage_guard;
