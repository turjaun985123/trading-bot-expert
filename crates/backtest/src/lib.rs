//! Backtest metrics and cost modelling helpers.

/// Net return after a proportional fee, as a fraction (0.01 = 1%).
pub fn net_return(gross: f64, fee_rate: f64) -> f64 {
    gross - fee_rate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_reduces_return() {
        assert!((net_return(0.02, 0.001) - 0.019).abs() < 1e-12);
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod bt_equity_curve;
pub mod bt_expectancy;
pub mod bt_fees;
pub mod bt_max_drawdown;
pub mod bt_profit_factor;
pub mod bt_sharpe;
pub mod bt_slippage;
pub mod bt_trade_stats;
pub mod bt_walk_forward;
pub mod bt_win_rate;
pub mod prop_metrics;
